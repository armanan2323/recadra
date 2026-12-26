//! Moving streams to another container without re-encoding.

use core::ffi::c_int;
use std::ops::Range;
use std::path::Path;
use std::ptr;
use std::sync::Arc;

use recadra_core::{Error, ErrorKind, Result};

use crate::encoder::cstring;
use crate::error::check;
use crate::ffi::types::*;
use crate::input::{Input, as_c_int};
use crate::muxer::{Interrupt, Muxer};
use crate::packet::Packet;

/// Progress of a remux, from 0 to 1. `None` when the length is unknown.
pub type RemuxProgress = Option<f32>;

/// Copies all audio and video streams of `source` into `target`.
///
/// The target must not exist, except as an empty file that keeps its name reserved. On
/// failure or cancellation the incomplete target is removed, and the source is never
/// modified.
pub fn remux(
    source: &Path,
    target: &Path,
    format: &str,
    interrupt: Arc<Interrupt>,
    on_progress: impl FnMut(RemuxProgress),
) -> Result<()> {
    copy(source, target, format, None, interrupt, on_progress)
}

/// Like [`remux`], but only for a part. Times are in nanoseconds from the start of the file.
///
/// The copy begins at the keyframe at or before the start of the part, because a picture
/// cannot be shown without the ones it depends on.
pub fn remux_part(
    source: &Path,
    target: &Path,
    format: &str,
    part: Range<i64>,
    interrupt: Arc<Interrupt>,
    on_progress: impl FnMut(RemuxProgress),
) -> Result<()> {
    copy(source, target, format, Some(part), interrupt, on_progress)
}

fn copy(
    source: &Path,
    target: &Path,
    format: &str,
    part: Option<Range<i64>>,
    interrupt: Arc<Interrupt>,
    mut on_progress: impl FnMut(RemuxProgress),
) -> Result<()> {
    // An empty file is a name that the caller has reserved.
    if std::fs::metadata(target).is_ok_and(|file| file.len() > 0) {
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
        part,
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

/// How much later than pictures the sound of the same time can be stored in a file.
const PATIENCE_NS: i64 = 3_000_000_000;

/// Chooses the packets of a part and moves them to the start of the new file.
struct Cut {
    end_ns: i64,
    /// The stream whose first keyframe is the start, normally the pictures.
    guide: usize,
    base_ns: Option<i64>,
    /// Streams that have nothing more for this part.
    finished: Vec<bool>,
}

impl Cut {
    /// Returns whether the packet belongs to the part.
    fn place(&mut self, packet: &mut Packet, stream: usize) -> bool {
        let Some(time) = packet.pts_ns().or(packet.dts_ns()) else {
            return false;
        };
        // In the order of decoding, because pictures of the part can depend on a later one.
        if packet.dts_ns().unwrap_or(time) >= self.end_ns {
            self.finished[stream] = true;
        }
        if self.finished[stream] {
            return false;
        }
        let base = match self.base_ns {
            Some(base) => base,
            None if stream == self.guide && packet.is_key() => *self.base_ns.insert(time),
            None => return false,
        };
        if time < base {
            return false;
        }
        packet.shift(-packet.time_base().from_ns(base));
        true
    }

    /// Whether nothing more follows. A track can end before the others, so nobody waits for
    /// it when the pictures are long past the end.
    fn is_finished(&self, latest: usize, time_ns: i64) -> bool {
        let long_past = latest == self.guide && time_ns >= self.end_ns + PATIENCE_NS;
        long_past || self.finished.iter().all(|f| *f)
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "only called by the function above"
)]
fn run(
    source: &Path,
    target: &Path,
    format: &str,
    part: Option<Range<i64>>,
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

    let mut cut = None;
    if let Some(part) = &part {
        let used = |kind| {
            let is_used = |i: &usize| mapping[*i].is_some() && input.params(*i).codec_type == kind;
            (0..mapping.len()).find(is_used)
        };
        cut = Some(Cut {
            end_ns: start + part.end,
            guide: used(AVMediaType::AVMEDIA_TYPE_VIDEO)
                .or(used(AVMediaType::AVMEDIA_TYPE_AUDIO))
                .unwrap_or(0),
            base_ns: None,
            finished: mapping.iter().map(Option::is_none).collect(),
        });
        input.seek(part.start)?;
    }
    let (begin, total) = match &part {
        Some(part) => (start + part.start, Some(part.end - part.start)),
        None => (start, duration),
    };
    let mut last_percent = -1i32;
    while let Some(mut packet) = input.read()? {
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
        if let (Some(total), Some(now)) = (total, packet.dts_ns()) {
            let fraction = ((now - begin) as f64 / total as f64).clamp(0.0, 1.0) as f32;
            let percent = (fraction * 100.0) as i32;
            if percent != last_percent {
                last_percent = percent;
                on_progress(Some(fraction));
            }
        }
        if let Some(cut) = &mut cut
            && !cut.place(&mut packet, index)
        {
            if cut.is_finished(index, packet.dts_ns().unwrap_or(0)) {
                break;
            }
            continue;
        }
        muxer.write(packet, out)?;
    }
    if cut.is_some_and(|cut| cut.base_ns.is_none()) {
        return Err(Error::invalid("The recording has no picture in this part."));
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
