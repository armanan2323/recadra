//! Moving streams to another container without re-encoding.

use core::ffi::c_int;
use std::path::Path;
use std::ptr;
use std::sync::Arc;

use recadra_core::{Error, ErrorKind, Result};

use crate::encoder::cstring;
use crate::error::check;
use crate::ffi::types::*;
use crate::input::{Input, as_c_int};
use crate::muxer::{Interrupt, Muxer};

/// Progress of a remux, from 0 to 1. `None` when the length is unknown.
pub type RemuxProgress = Option<f32>;

/// Copies all audio and video streams of `source` into `target`.
///
/// The target must not exist. On failure or cancellation the incomplete target is
/// removed, and the source is never modified.
pub fn remux(
    source: &Path,
    target: &Path,
    format: &str,
    interrupt: Arc<Interrupt>,
    mut on_progress: impl FnMut(RemuxProgress),
) -> Result<()> {
    if target.exists() {
        return Err(Error::new(
            ErrorKind::AlreadyExists,
            "The target file already exists.",
        ));
    }
    let mut created = false;
    let result = run(
        source,
        target,
        format,
        interrupt,
        &mut created,
        &mut on_progress,
    );
    if result.is_err() && created {
        // This function created the file, so removing it cannot lose user data.
        let _ = std::fs::remove_file(target);
    }
    result
}

fn run(
    source: &Path,
    target: &Path,
    format: &str,
    interrupt: Arc<Interrupt>,
    created: &mut bool,
    on_progress: &mut dyn FnMut(RemuxProgress),
) -> Result<()> {
    let mut input = Input::open(source, interrupt.clone())?;
    let ff = input.ff;
    let duration = input.duration_ns();
    let start = input.start_ns();
    let mut muxer = Muxer::to_file(target, format)?;

    let c_format = cstring(format)?;
    let mut mapping: Vec<Option<usize>> = Vec::new();
    for index in 0..input.streams().len() {
        let params = input.params(index);
        let wanted = matches!(
            params.codec_type,
            AVMediaType::AVMEDIA_TYPE_VIDEO | AVMediaType::AVMEDIA_TYPE_AUDIO
        );
        if !wanted {
            mapping.push(None);
            continue;
        }
        // SAFETY: the format name is terminated, and the result is null-checked.
        let supported = unsafe {
            let fmt = ff
                .format
                .av_guess_format(c_format.as_ptr(), ptr::null(), ptr::null());
            !fmt.is_null()
                && ff.format.avformat_query_codec(
                    fmt,
                    params.codec_id,
                    as_c_int(FF_COMPLIANCE_NORMAL),
                ) != 0
        };
        if !supported {
            // SAFETY: returns a static string for every codec id.
            let codec = crate::muxer::c_text(unsafe { ff.codec.avcodec_get_name(params.codec_id) });
            return Err(Error::unsupported(format!(
                "{} files cannot contain {codec} streams. Keep the original file, or record \
                 with a different codec.",
                format.to_uppercase()
            )));
        }
        mapping.push(Some(muxer.copy_stream(&input, index)?));
    }
    if mapping.iter().all(Option::is_none) {
        return Err(Error::unsupported("The file contains no audio or video."));
    }

    let options = if matches!(format, "mp4" | "mov") {
        vec![("movflags".to_owned(), "+faststart".to_owned())]
    } else {
        Vec::new()
    };
    *created = true;
    muxer.write_header(&[], &options)?;

    let mut last_percent = -1i32;
    while let Some(packet) = input.read()? {
        if interrupt.is_cancelled() {
            return Err(Error::new(
                ErrorKind::Cancelled,
                "The conversion was cancelled.",
            ));
        }
        let index = packet.stream_index() as usize;
        let Some(Some(out)) = mapping.get(index).copied() else {
            continue;
        };
        if let (Some(total), Some(now)) = (duration, packet.dts_ns()) {
            let fraction = ((now - start) as f64 / total as f64).clamp(0.0, 1.0) as f32;
            let percent = (fraction * 100.0) as i32;
            if percent != last_percent {
                last_percent = percent;
                on_progress(Some(fraction));
            }
        }
        muxer.write(packet, out)?;
    }
    muxer.finish()?;
    on_progress(Some(1.0));
    Ok(())
}

impl Muxer {
    /// Adds a stream with the same codec parameters and labels as an input stream.
    fn copy_stream(&mut self, input: &Input, index: usize) -> Result<usize> {
        let ff = input.ff;
        let source = input.stream(index);
        let info = &input.info().streams[index];
        let params =
            crate::encoder::CodecParams::copy_of(ff, input.params(index), input.time_base(index))?;
        let labels = crate::muxer::MuxerStream {
            title: (!info.title.is_empty()).then(|| info.title.clone()),
            is_default: source.disposition & AV_DISPOSITION_DEFAULT as c_int != 0,
        };
        let out = self.add_stream(&params, &labels)?;
        self.set_stream_rate(out, source.avg_frame_rate);
        Ok(out)
    }
}

impl crate::encoder::CodecParams {
    fn copy_of(
        ff: &'static crate::loader::Ffmpeg,
        source: &AVCodecParameters,
        time_base: crate::TimeBase,
    ) -> Result<Self> {
        let params = Self::blank(ff, time_base)?;
        // SAFETY: both parameter sets are valid.
        let ret = unsafe {
            ff.codec
                .avcodec_parameters_copy(params.as_mut_ptr(), source)
        };
        check(ff, ret, "Could not copy the stream settings.")?;
        Ok(params)
    }
}
