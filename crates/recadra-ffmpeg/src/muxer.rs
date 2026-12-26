//! Container writers for files and network streams.

use core::ffi::{c_int, c_void};
use std::ffi::CStr;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

use recadra_core::{Error, ErrorKind, Result, clock};

use crate::TimeBase;
use crate::encoder::{CodecParams, Dict, cstring};
use crate::error::{check, make, out_of_memory};
use crate::ffi::types::*;
use crate::loader::{self, Ffmpeg};
use crate::packet::Packet;

/// Lets another thread, or a deadline, abort blocking FFmpeg I/O.
#[derive(Default)]
pub struct Interrupt {
    cancelled: AtomicBool,
    /// Media clock time in nanoseconds, or zero for no deadline.
    deadline: AtomicI64,
}

impl Interrupt {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Aborts the I/O operations that follow unless `disarm` is called in time.
    pub fn arm(&self, timeout: Duration) {
        self.deadline
            .store((clock::now() + timeout).as_ns(), Ordering::Release);
    }

    pub fn disarm(&self) {
        self.deadline.store(0, Ordering::Release);
    }

    fn expired(&self) -> bool {
        let deadline = self.deadline.load(Ordering::Acquire);
        deadline != 0 && clock::now().as_ns() > deadline
    }

    pub(crate) fn callback(self: &Arc<Self>) -> AVIOInterruptCB {
        AVIOInterruptCB {
            callback: Some(interrupt_callback),
            opaque: Arc::as_ptr(self).cast_mut().cast(),
        }
    }

    /// Replaces the generic "exit requested" error with the actual reason.
    fn explain(&self, err: Error) -> Error {
        if err.kind != ErrorKind::Cancelled || self.is_cancelled() {
            return err;
        }
        if self.expired() {
            return Error {
                kind: ErrorKind::Timeout,
                ..err
            };
        }
        err
    }
}

unsafe extern "C" fn interrupt_callback(opaque: *mut c_void) -> c_int {
    // SAFETY: `opaque` points to the `Interrupt` inside an `Arc` that the owner of
    // the format context keeps alive until after the context is freed.
    let state = unsafe { &*opaque.cast::<Interrupt>() };
    c_int::from(state.is_cancelled() || state.expired())
}

/// Converts a path to a URL that FFmpeg cannot mistake for another protocol.
pub(crate) fn file_url(path: &Path) -> Result<String> {
    let text = path.to_str().ok_or_else(|| {
        Error::invalid("The file path contains characters that cannot be used here.")
    })?;
    Ok(format!("file:{text}"))
}

/// Labels for one stream inside the container.
#[derive(Debug, Clone, Default)]
pub struct MuxerStream {
    pub title: Option<String>,
    pub is_default: bool,
}

#[derive(PartialEq, Eq)]
enum State {
    Created,
    Writing,
    Finished,
}

/// Writes encoded packets into a container.
pub struct Muxer {
    ctx: NonNull<AVFormatContext>,
    ff: &'static Ffmpeg,
    interrupt: Arc<Interrupt>,
    source_time_bases: Vec<TimeBase>,
    url: String,
    format: String,
    state: State,
}

// SAFETY: a format context has no thread affinity. `Muxer` owns it exclusively and
// the interrupt state it points to is thread-safe.
unsafe impl Send for Muxer {}

impl Muxer {
    /// Prepares a container on disk. Nothing is created until `write_header`.
    pub fn to_file(path: &Path, format: &str) -> Result<Self> {
        Self::create(file_url(path)?, format, Interrupt::new())
    }

    /// Prepares a network output such as an RTMP URL.
    pub fn to_url(url: &str, format: &str, interrupt: Arc<Interrupt>) -> Result<Self> {
        Self::create(url.to_owned(), format, interrupt)
    }

    fn create(url: String, format: &str, interrupt: Arc<Interrupt>) -> Result<Self> {
        let ff = loader::require()?;
        let c_url = cstring(&url)?;
        let c_format = cstring(format)?;
        let mut raw = ptr::null_mut();
        // SAFETY: all strings are terminated, and `raw` receives a new context.
        let ret = unsafe {
            ff.format.avformat_alloc_output_context2(
                &mut raw,
                ptr::null(),
                c_format.as_ptr(),
                c_url.as_ptr(),
            )
        };
        check(
            ff,
            ret,
            &format!("The container format \"{format}\" is not available."),
        )?;
        let ctx = NonNull::new(raw).ok_or_else(|| out_of_memory("an output file"))?;
        let mut muxer = Self {
            ctx,
            ff,
            interrupt,
            source_time_bases: Vec::new(),
            url,
            format: format.to_owned(),
            state: State::Created,
        };
        let callback = muxer.interrupt.callback();
        muxer.raw_mut().interrupt_callback = callback;
        Ok(muxer)
    }

    fn raw_mut(&mut self) -> &mut AVFormatContext {
        // SAFETY: `ctx` is valid and access is exclusive.
        unsafe { self.ctx.as_mut() }
    }

    /// Adds a stream. Streams are numbered in the order they are added.
    pub fn add_stream(&mut self, params: &CodecParams, labels: &MuxerStream) -> Result<usize> {
        if self.state != State::Created {
            return Err(Error::state(
                "Streams cannot be added after writing has started.",
            ));
        }
        let ff = self.ff;
        // SAFETY: the context is valid. A null codec is allowed.
        let stream = unsafe {
            ff.format
                .avformat_new_stream(self.ctx.as_ptr(), ptr::null())
        };
        if stream.is_null() {
            return Err(out_of_memory("an output stream"));
        }
        let mut tags = Vec::new();
        if let Some(title) = &labels.title {
            tags.push(("title".to_owned(), title.clone()));
            // MP4 and MOV show the handler name instead of the title.
            tags.push(("handler_name".to_owned(), title.clone()));
        }
        let mut metadata = Dict::new(ff, &tags)?;
        // SAFETY: `stream` and its `codecpar` were just created by FFmpeg.
        unsafe {
            let ret = ff
                .codec
                .avcodec_parameters_copy((*stream).codecpar, params.as_ptr());
            check(ff, ret, "Could not set up an output stream.")?;
            (*(*stream).codecpar).codec_tag = 0;
            // Apple players only accept HEVC in MP4 and MOV under the hvc1 tag.
            if (*(*stream).codecpar).codec_id == AVCodecID::AV_CODEC_ID_HEVC
                && matches!(self.format.as_str(), "mp4" | "mov")
            {
                (*(*stream).codecpar).codec_tag = u32::from_le_bytes(*b"hvc1");
            }
            (*stream).time_base = params.time_base.raw();
            if let Some(fps) = params.frame_rate {
                let rate = AVRational {
                    num: fps.num as c_int,
                    den: fps.den as c_int,
                };
                (*stream).avg_frame_rate = rate;
                (*stream).r_frame_rate = rate;
            }
            if labels.is_default {
                (*stream).disposition |= AV_DISPOSITION_DEFAULT as c_int;
            }
            // Ownership of the dictionary moves to the stream.
            (*stream).metadata = metadata.raw;
            metadata.raw = ptr::null_mut();
        }
        self.source_time_bases.push(params.time_base);
        Ok(self.source_time_bases.len() - 1)
    }

    /// Copies a frame rate hint, used when remuxing.
    pub(crate) fn set_stream_rate(&mut self, stream: usize, rate: AVRational) {
        // SAFETY: the index was returned by `add_stream`, so the stream exists.
        unsafe { (**self.ctx.as_ref().streams.add(stream)).avg_frame_rate = rate };
    }

    /// Sets a container-level tag such as "encoder".
    pub fn set_metadata(&mut self, key: &str, value: &str) -> Result<()> {
        let (k, v) = (cstring(key)?, cstring(value)?);
        let ff = self.ff;
        let raw = self.raw_mut();
        // SAFETY: the dictionary belongs to the context, and strings are copied.
        let ret = unsafe {
            ff.util
                .av_dict_set(&mut raw.metadata, k.as_ptr(), v.as_ptr(), 0)
        };
        check(ff, ret, "Could not set container metadata.").map(|_| ())
    }

    /// Opens the destination and writes the container header.
    ///
    /// `io_options` configure the protocol, `mux_options` the container. Unknown
    /// container options are an error. Protocols may ignore options.
    pub fn write_header(
        &mut self,
        io_options: &[(String, String)],
        mux_options: &[(String, String)],
    ) -> Result<()> {
        if self.state != State::Created {
            return Err(Error::state("The output has already been started."));
        }
        let ff = self.ff;
        let url = cstring(&self.url)?;
        let mut io = Dict::new(ff, io_options)?;
        let callback = self.interrupt.callback();
        // SAFETY: `pb` receives a new I/O context. The callback state outlives it.
        let ret = unsafe {
            let raw = self.ctx.as_mut();
            ff.format.avio_open2(
                &mut raw.pb,
                url.as_ptr(),
                AVIO_FLAG_WRITE as c_int,
                &callback,
                &mut io.raw,
            )
        };
        if ret < 0 {
            return Err(self
                .interrupt
                .explain(make(ff, ret, "The output could not be opened.")));
        }
        let mut mux = Dict::new(ff, mux_options)?;
        // SAFETY: streams are configured and `pb` is open.
        let ret = unsafe {
            ff.format
                .avformat_write_header(self.ctx.as_ptr(), &mut mux.raw)
        };
        if ret < 0 {
            return Err(self.interrupt.explain(make(
                ff,
                ret,
                "The output header could not be written.",
            )));
        }
        self.state = State::Writing;
        let unknown = mux.leftover_keys();
        if !unknown.is_empty() {
            return Err(Error::internal(format!(
                "The container does not support these options: {}.",
                unknown.join(", ")
            )));
        }
        Ok(())
    }

    /// Writes one packet, interleaving it with the other streams.
    pub fn write(&mut self, packet: Packet, stream: usize) -> Result<()> {
        if self.state != State::Writing {
            return Err(Error::state("The output is not open."));
        }
        let source = packet.time_base();
        if stream >= self.source_time_bases.len() {
            return Err(Error::internal("Packet for an unknown stream."));
        }
        let ff = self.ff;
        // SAFETY: the stream index was checked and the packet is owned here. The
        // muxer takes over the packet's data reference and leaves it blank.
        let ret = unsafe {
            let target = (**self.ctx.as_ref().streams.add(stream)).time_base;
            let raw = packet.as_ptr();
            ff.codec.av_packet_rescale_ts(raw, source.raw(), target);
            (*raw).stream_index = stream as c_int;
            (*raw).pos = -1;
            ff.format.av_interleaved_write_frame(self.ctx.as_ptr(), raw)
        };
        if ret < 0 {
            return Err(self
                .interrupt
                .explain(make(ff, ret, "Writing the output failed.")));
        }
        Ok(())
    }

    /// Writes the trailer and closes the output. Errors that only show up when
    /// buffers are flushed, such as a full disk, are reported here.
    pub fn finish(mut self) -> Result<()> {
        if self.state != State::Writing {
            return Err(Error::state("The output was never started."));
        }
        self.state = State::Finished;
        let ff = self.ff;
        // SAFETY: the header was written, so the trailer may be written once.
        let trailer = unsafe { ff.format.av_write_trailer(self.ctx.as_ptr()) };
        let close = self.close_io();
        let failed = if trailer < 0 { trailer } else { close };
        if failed < 0 {
            return Err(self.interrupt.explain(make(
                ff,
                failed,
                "The output could not be finalized.",
            )));
        }
        Ok(())
    }

    fn close_io(&mut self) -> c_int {
        let ff = self.ff;
        // SAFETY: `avio_closep` accepts null and clears the pointer.
        unsafe { ff.format.avio_closep(&mut self.ctx.as_mut().pb) }
    }
}

impl Drop for Muxer {
    fn drop(&mut self) {
        self.close_io();
        // SAFETY: the context is owned and freed exactly once. The interrupt state
        // is dropped after this point.
        unsafe { self.ff.format.avformat_free_context(self.ctx.as_ptr()) };
    }
}

/// True when `container` can hold streams of `codec` (FFmpeg encoder name).
pub fn container_supports(container: &str, encoder: &str) -> bool {
    let (Some(ff), Ok(container), Ok(encoder)) =
        (loader::loaded(), cstring(container), cstring(encoder))
    else {
        return false;
    };
    // SAFETY: strings are terminated. Results are null-checked before use.
    unsafe {
        let format = ff
            .format
            .av_guess_format(container.as_ptr(), ptr::null(), ptr::null());
        let codec = ff.codec.avcodec_find_encoder_by_name(encoder.as_ptr());
        !format.is_null()
            && !codec.is_null()
            && ff
                .format
                .avformat_query_codec(format, (*codec).id, FF_COMPLIANCE_NORMAL as c_int)
                == 1
    }
}

/// Reads a C string owned by FFmpeg.
pub(crate) fn c_text(ptr: *const core::ffi::c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: callers pass strings owned by FFmpeg, which are always terminated.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}
