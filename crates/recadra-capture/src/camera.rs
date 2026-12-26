//! Cameras through Media Foundation.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use recadra_core::{Error, ErrorKind, Result, Size};
use recadra_devices::camera::{camera_error, media_type_format, open_camera};
use recadra_devices::init_com;
use recadra_scenes::CameraFormat;
use recadra_scenes::source::CameraSettings;
use recadra_video::{FramePixels, FrameUploader, Gpu, Picture, Renderer, YuvFormat, YuvSpace};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::Interface;

use crate::{InputStatus, VideoInput};

const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// A frame in NV12 with rows directly after each other.
#[derive(Default)]
struct Frame {
    data: Vec<u8>,
    stride: usize,
    size: Size,
    format: YuvFormat,
}

#[derive(Default)]
struct Shared {
    /// The newest frame that was not shown yet.
    ready: Mutex<Option<Frame>>,
    /// An empty buffer to be filled next, so that memory is reused.
    spare: Mutex<Option<Frame>>,
    failed: Mutex<Option<Error>>,
    stop: AtomicBool,
}

/// Receives frames on a thread of its own. The camera is released when this value
/// is dropped.
pub struct CameraInput {
    shared: Arc<Shared>,
    uploader: FrameUploader,
    picture: Option<Picture>,
}

impl CameraInput {
    pub fn open(settings: &CameraSettings) -> Self {
        let shared = Arc::new(Shared::default());
        let worker = shared.clone();
        let settings = settings.clone();
        let spawned = std::thread::Builder::new()
            .name("camera".into())
            .spawn(move || {
                if let Err(e) = run(&settings, &worker) {
                    tracing::warn!(error = %e.log_line(), "camera stopped");
                    *worker.failed.lock() = Some(e);
                }
            });
        if let Err(e) = spawned {
            *shared.failed.lock() = Some(e.into());
        }
        Self {
            shared,
            uploader: FrameUploader::default(),
            picture: None,
        }
    }
}

impl VideoInput for CameraInput {
    fn poll(&mut self, gpu: &Gpu, renderer: &Renderer) -> Result<Option<Picture>> {
        if let Some(e) = self.shared.failed.lock().take() {
            return Err(e);
        }
        let ready = self.shared.ready.lock().take();
        if let Some(frame) = ready {
            let (luma, chroma) = frame
                .data
                .split_at(frame.stride * frame.size.height as usize);
            let pixels = FramePixels::Nv12 {
                luma,
                luma_stride: frame.stride,
                chroma,
                chroma_stride: frame.stride,
                format: frame.format,
            };
            self.picture = Some(self.uploader.upload(gpu, renderer, frame.size, &pixels)?);
            *self.shared.spare.lock() = Some(frame);
        }
        Ok(self.picture.clone())
    }

    fn status(&self) -> InputStatus {
        if self.picture.is_some() {
            InputStatus::Live
        } else {
            InputStatus::Starting
        }
    }
}

impl Drop for CameraInput {
    fn drop(&mut self) {
        // The thread ends after the current frame and then releases the camera.
        self.shared.stop.store(true, Ordering::Release);
    }
}

/// Prefers the requested format, otherwise something close to 1080p at 30 FPS or
/// more. Higher resolutions rarely reach full frame rates over USB.
fn rank(format: &CameraFormat, wanted: Option<&CameraFormat>) -> (bool, bool, u32, u32) {
    let CameraFormat { size, fps } = format;
    let distance = size.width.abs_diff(1920) + size.height.abs_diff(1080);
    let fps = fps.as_f64();
    let excess = (fps - 60.0).abs().round() as u32;
    (
        wanted.is_some_and(|w| w != format),
        fps < 24.0,
        distance,
        excess,
    )
}

/// Shuts the media source down when the thread ends.
struct SourceGuard(IMFMediaSource);

impl Drop for SourceGuard {
    fn drop(&mut self) {
        // SAFETY: valid interface. Required so that other programs can use the camera.
        let _ = unsafe { self.0.Shutdown() };
    }
}

fn run(settings: &CameraSettings, shared: &Shared) -> Result<()> {
    init_com();
    let source = SourceGuard(open_camera(&settings.device_id)?);
    // SAFETY: valid interfaces throughout. Buffers are unlocked after use.
    unsafe {
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.ok_or_else(|| Error::internal("No attribute store."))?;
        // Lets Media Foundation decode MJPEG and convert to NV12.
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        let reader =
            MFCreateSourceReaderFromMediaSource(&source.0, &attributes).map_err(camera_error)?;

        let mut best: Option<(IMFMediaType, CameraFormat)> = None;
        for index in 0.. {
            let Ok(native) = reader.GetNativeMediaType(STREAM, index) else {
                break;
            };
            let Some(format) = media_type_format(&native) else {
                continue;
            };
            let wanted = settings.format.as_ref();
            if best
                .as_ref()
                .is_none_or(|(_, b)| rank(&format, wanted) < rank(b, wanted))
            {
                best = Some((native, format));
            }
        }
        let (native, format) =
            best.ok_or_else(|| Error::unsupported("The camera offers no usable video format."))?;
        reader
            .SetCurrentMediaType(STREAM, None, &native)
            .map_err(camera_error)?;
        let output = MFCreateMediaType()?;
        output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        reader
            .SetCurrentMediaType(STREAM, None, &output)
            .map_err(camera_error)?;
        tracing::info!(size = %format.size, fps = %format.fps, "camera started");

        let mut layout = output_layout(&reader)?;
        while !shared.stop.load(Ordering::Acquire) {
            let (mut flags, mut sample) = (0u32, None);
            reader
                .ReadSample(STREAM, 0, None, Some(&mut flags), None, Some(&mut sample))
                .map_err(camera_error)?;
            if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
                return Err(Error::new(
                    ErrorKind::DeviceLost,
                    "The camera was disconnected.",
                ));
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                layout = output_layout(&reader)?;
            }
            // Cameras may report a gap without a picture.
            let Some(sample) = sample else { continue };
            let mut frame = shared.spare.lock().take().unwrap_or_default();
            if copy_sample(&sample, &layout, &mut frame)? {
                let skipped = shared.ready.lock().replace(frame);
                if skipped.is_some() {
                    *shared.spare.lock() = skipped;
                }
            }
        }
    }
    Ok(())
}

struct Layout {
    size: Size,
    stride: i32,
    format: YuvFormat,
}

/// Describes the frames that the reader delivers.
fn output_layout(reader: &IMFSourceReader) -> Result<Layout> {
    // SAFETY: valid interface.
    unsafe {
        let media_type = reader.GetCurrentMediaType(STREAM)?;
        let size = media_type.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let size = Size::new((size >> 32) as u32, size as u32);
        let stride = media_type
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .unwrap_or(size.width) as i32;
        // Without information, large pictures are HD and small ones SD.
        let matrix = media_type.GetUINT32(&MF_MT_YUV_MATRIX).unwrap_or(0) as i32;
        let matrix = MFVideoTransferMatrix(matrix);
        let hd = matrix == MFVideoTransferMatrix_BT709
            || (matrix != MFVideoTransferMatrix_BT601 && size.height >= 720);
        let space = if hd { YuvSpace::Bt709 } else { YuvSpace::Bt601 };
        let range = media_type
            .GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE)
            .unwrap_or(0) as i32;
        let full_range = MFNominalRange(range) == MFNominalRange_0_255;
        if size.is_empty() || !size.width.is_multiple_of(2) || !size.height.is_multiple_of(2) {
            return Err(Error::unsupported(
                "The camera uses an unusual picture size.",
            ));
        }
        Ok(Layout {
            size,
            stride,
            format: YuvFormat { space, full_range },
        })
    }
}

/// Copies an NV12 sample. Returns false when it does not hold a complete picture.
fn copy_sample(sample: &IMFSample, layout: &Layout, frame: &mut Frame) -> Result<bool> {
    let width = layout.size.width as usize;
    let rows = layout.size.height as usize * 3 / 2;
    let mut copy = |base: &[u8], stride: usize| {
        if stride < width || base.len() < stride * (rows - 1) + width {
            return false;
        }
        frame.data.resize(width * rows, 0);
        for (from, to) in base.chunks(stride).zip(frame.data.chunks_exact_mut(width)) {
            to.copy_from_slice(&from[..width]);
        }
        (frame.stride, frame.size, frame.format) = (width, layout.size, layout.format);
        true
    };
    // SAFETY: the locked memory has the reported length and is only used while the
    // buffer is locked.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        if let Ok(image) = buffer.cast::<IMF2DBuffer2>() {
            let (mut scan, mut start) = (std::ptr::null_mut(), std::ptr::null_mut());
            let (mut pitch, mut len) = (0i32, 0u32);
            image.Lock2DSize(
                MF2DBuffer_LockFlags_Read,
                &mut scan,
                &mut pitch,
                &mut start,
                &mut len,
            )?;
            let offset = (scan as usize).wrapping_sub(start as usize);
            let ok = pitch > 0 && offset <= len as usize && {
                copy(
                    std::slice::from_raw_parts(scan, len as usize - offset),
                    pitch as usize,
                )
            };
            image.Unlock2D()?;
            return Ok(ok);
        }
        let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
        buffer.Lock(&mut data, None, Some(&mut len))?;
        let ok = !data.is_null()
            && copy(
                std::slice::from_raw_parts(data, len as usize),
                layout.stride.max(0) as usize,
            );
        buffer.Unlock()?;
        Ok(ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recadra_core::FrameRate;

    fn best(formats: &[(u32, u32, u32)], wanted: Option<(u32, u32, u32)>) -> (u32, u32, u32) {
        let make = |(w, h, f): (u32, u32, u32)| CameraFormat {
            size: Size::new(w, h),
            fps: FrameRate::whole(f),
        };
        let wanted = wanted.map(make);
        let all: Vec<_> = formats.iter().copied().map(make).collect();
        let b = all.iter().min_by_key(|f| rank(f, wanted.as_ref())).unwrap();
        (b.size.width, b.size.height, b.fps.num)
    }

    #[test]
    fn a_sensible_format_is_chosen() {
        let usb = [
            (640, 480, 30),
            (1280, 720, 30),
            (1920, 1080, 5),
            (1280, 720, 10),
        ];
        assert_eq!(
            best(&usb, None),
            (1280, 720, 30),
            "a smooth picture beats a large one"
        );
        let good = [(3840, 2160, 30), (1920, 1080, 30), (1920, 1080, 60)];
        assert_eq!(best(&good, None), (1920, 1080, 60));
        assert_eq!(best(&usb, Some((640, 480, 30))), (640, 480, 30));
        assert_eq!(
            best(&usb, Some((999, 999, 30))),
            (1280, 720, 30),
            "fallback"
        );
    }

    #[test]
    fn a_missing_camera_reports_an_error() {
        let settings = CameraSettings {
            device_id: "missing".into(),
            ..Default::default()
        };
        let camera = CameraInput::open(&settings);
        for _ in 0..200 {
            if let Some(e) = camera.shared.failed.lock().as_ref() {
                assert_eq!(e.kind, ErrorKind::NotFound);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("no error was reported");
    }
}
