//! Connections to Quick Sync, the encoders of Intel graphics cards.
//!
//! Finding and loading the driver takes more than a second. FFmpeg does that whenever an
//! encoder opens, so every recording would start late. A connection that was made in advance
//! avoids the delay.
//!
//! Each connection belongs to one encoder and is closed together with it. Sharing one between
//! encoders is not safe: the driver ended the whole program when the eleventh encoder for
//! H.265 was opened.

use std::mem::ManuallyDrop;
use std::ptr::{self, NonNull};
use std::time::Instant;

use parking_lot::Mutex;
use recadra_core::Result;

use crate::error::{check, out_of_memory};
use crate::ffi::types::{AVBufferRef, AVHWDeviceType};
use crate::loader::{self, Ffmpeg};

/// For the next encoder. Locked while a connection is made, so that an encoder waits for it
/// instead of making another one.
static NEXT: Mutex<Option<Connection>> = Mutex::new(None);

pub(crate) struct Connection {
    raw: NonNull<AVBufferRef>,
    ff: &'static Ffmpeg,
}

// SAFETY: the reference is owned, and FFmpeg allows devices to be used and freed on every
// thread.
unsafe impl Send for Connection {}

impl Connection {
    fn open(ff: &'static Ffmpeg, kind: AVHWDeviceType) -> Result<Self> {
        let mut raw = ptr::null_mut();
        // SAFETY: `raw` receives a reference that belongs to the caller. Without a name and
        // options, FFmpeg takes the first graphics card of Intel.
        let ret = unsafe {
            ff.util
                .av_hwdevice_ctx_create(&mut raw, kind, ptr::null(), ptr::null_mut(), 0)
        };
        check(ff, ret, "Quick Sync cannot be reached.")?;
        let raw = NonNull::new(raw).ok_or_else(|| out_of_memory("Quick Sync"))?;
        Ok(Self { raw, ff })
    }

    /// Gives the reference to an object of FFmpeg that frees it.
    pub fn into_raw(self) -> *mut AVBufferRef {
        ManuallyDrop::new(self).raw.as_ptr()
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let mut raw = self.raw.as_ptr();
        // SAFETY: the reference belongs to this value, which is not used any more.
        unsafe { self.ff.util.av_buffer_unref(&mut raw) };
    }
}

/// Makes a connection for the next encoder, unless there is one. `wanted` is asked right
/// before, when nothing else can make or close one.
pub fn prepare(wanted: impl FnOnce() -> bool) -> Result<()> {
    let ff = loader::require()?;
    let mut next = NEXT.lock();
    if next.is_none() && wanted() {
        let start = Instant::now();
        *next = Some(Connection::open(ff, AVHWDeviceType::AV_HWDEVICE_TYPE_QSV)?);
        tracing::info!(
            ms = start.elapsed().as_millis() as u64,
            "Quick Sync is prepared"
        );
    }
    Ok(())
}

/// Closes the connection that no encoder has used.
pub fn release() {
    let unused = NEXT.lock().take();
    drop(unused);
}

/// The prepared connection, if this encoder can use one.
pub(crate) fn take(encoder: &str) -> Option<Connection> {
    if encoder.ends_with("_qsv") {
        NEXT.lock().take()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use recadra_core::{FrameRate, Size};

    use super::*;
    use crate::{ColorInfo, PixelFormat, SearchPaths, VideoEncoder, VideoEncoderParams};
    use crate::{VideoFrame, load};

    const SIZE: Size = Size::new(1280, 720);

    /// The tests change the same connection.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    fn open(codec: &str) -> (VideoEncoder, Duration) {
        let params = VideoEncoderParams {
            codec: codec.into(),
            size: SIZE,
            fps: FrameRate::whole(60),
            pixel_format: PixelFormat::Nv12,
            color: ColorInfo::default(),
            bit_rate: Some(4_000_000),
            max_rate: None,
            buffer_size: None,
            gop: 60,
            b_frames: Some(0),
            global_quality: None,
            options: Vec::new(),
            global_header: true,
        };
        let start = Instant::now();
        let encoder = VideoEncoder::open(&params).unwrap();
        (encoder, start.elapsed())
    }

    fn encodes(mut encoder: VideoEncoder) {
        let mut packets = 0;
        for n in 0..30 {
            let mut frame = VideoFrame::new(PixelFormat::Nv12, SIZE).unwrap();
            frame.plane_mut(0).unwrap().fill(40 + n as u8);
            frame.plane_mut(1).unwrap().fill(128);
            frame.set_pts(n);
            encoder.send(&frame).unwrap();
            while encoder.receive().unwrap().is_some() {
                packets += 1;
            }
        }
        encoder.finish().unwrap();
        while encoder.receive().unwrap().is_some() {
            packets += 1;
        }
        assert_eq!(packets, 30);
    }

    #[test]
    #[ignore = "hardware: Intel graphics"]
    fn a_prepared_encoder_opens_at_once() {
        let _one = ONE_AT_A_TIME.lock();
        load(&SearchPaths::default()).unwrap();
        prepare(|| false).unwrap();
        assert!(NEXT.lock().is_none());
        prepare(|| true).unwrap();
        prepare(|| panic!("there is one")).unwrap();
        let (first, time) = open("h264_qsv");
        println!("opened in {time:?}");
        assert!(time < Duration::from_millis(400), "{time:?}");

        // The next one gets a connection of its own, also while the first is in use.
        assert!(NEXT.lock().is_none());
        let (second, time) = open("h264_qsv");
        println!("without preparation in {time:?}");
        std::thread::scope(|s| {
            s.spawn(|| encodes(first));
            s.spawn(|| encodes(second));
        });
    }

    #[test]
    #[ignore = "hardware: Intel graphics"]
    fn an_encoder_opens_without_a_working_connection() {
        let _one = ONE_AT_A_TIME.lock();
        load(&SearchPaths::default()).unwrap();
        let ff = loader::require().unwrap();
        let useless = Connection::open(ff, AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA);
        *NEXT.lock() = Some(useless.unwrap());
        encodes(open("h264_qsv").0);
        assert!(NEXT.lock().is_none());
    }

    /// With one connection for all, the driver ended the program at the eleventh encoder.
    #[test]
    #[ignore = "hardware: Intel graphics with H.265"]
    fn the_driver_survives_many_recordings() {
        let _one = ONE_AT_A_TIME.lock();
        load(&SearchPaths::default()).unwrap();
        for _ in 0..14 {
            prepare(|| true).unwrap();
            encodes(open("hevc_qsv").0);
        }
        prepare(|| true).unwrap();
        release();
        assert!(NEXT.lock().is_none());
    }
}
