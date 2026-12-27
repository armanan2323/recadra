//! Clips of recordings, and what the window shows while the user chooses one.

use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, ImageEncoder};
use parking_lot::{Condvar, Mutex};
use recadra_core::{Error, RecordingId, Result};
use recadra_encoding::{ClipPicture, ClipSettings, ClipSource, clip_source, still_picture};
use recadra_project::profile::VideoCodec;
use recadra_project::{RecordingEntry, RecordingState, RecordingVideo};
use time::OffsetDateTime;

use crate::shell;
use crate::studio::Studio;

/// Good enough for looking for a moment, and quick to send to the window.
const JPEG_QUALITY: u8 = 82;

/// How many pictures are decoded at the same time.
const DECODERS: usize = 3;

/// The window asks for a whole strip of pictures at once. Every one of them needs a decoder,
/// and with large recordings that is a lot of memory, so they take turns.
#[derive(Default)]
pub(crate) struct Turns {
    taken: Mutex<usize>,
    ended: Condvar,
}

struct Turn<'a>(&'a Turns);

impl Turns {
    fn wait(&self) -> Turn<'_> {
        let mut taken = self.taken.lock();
        self.ended.wait_while(&mut taken, |n| *n >= DECODERS);
        *taken += 1;
        Turn(self)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.taken.lock() -= 1;
        self.0.ended.notify_one();
    }
}

impl Studio {
    /// What the user can choose from when cutting a clip.
    pub fn clip_source(&self, recording: RecordingId) -> Result<ClipSource> {
        recadra_ffmpeg::require()?;
        clip_source(Path::new(&self.finished_recording(&recording)?.path))
    }

    /// File of a finished recording, for the player in the window.
    pub fn recording_file(&self, recording: &RecordingId) -> Result<PathBuf> {
        Ok(self.finished_recording(recording)?.path.into())
    }

    /// A picture of a recording as a JPEG file. Without `exact` it can be up to two seconds
    /// older.
    pub fn recording_picture(
        &self,
        recording: &RecordingId,
        at_ms: u64,
        height: u32,
        exact: bool,
    ) -> Result<Vec<u8>> {
        recadra_ffmpeg::require()?;
        let path = self.recording_file(recording)?;
        let _turn = self.pictures.wait();
        let still = still_picture(&path, at_ms, height, exact)?;
        let pixels: Vec<u8> = still
            .pixels
            .chunks_exact(4)
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect();
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
            .write_image(
                &pixels,
                still.size.width,
                still.size.height,
                ExtendedColorType::Rgb8,
            )
            .map_err(|e| {
                Error::internal("The picture could not be prepared.").with_detail(e.to_string())
            })?;
        Ok(jpeg)
    }

    /// An entry of the list whose file is complete and still there.
    pub(crate) fn finished_recording(&self, id: &RecordingId) -> Result<RecordingEntry> {
        let entry = self.state.lock().library.get(id).cloned()?;
        if entry.state == RecordingState::Recording {
            return Err(Error::state("The recording is still running."));
        }
        if !Path::new(&entry.path).exists() {
            return Err(Error::not_found("The file was moved or deleted."));
        }
        Ok(entry)
    }
}

/// The entry for a new clip.
pub(crate) fn entry(
    original: &RecordingEntry,
    clip: &ClipSettings,
    path: &Path,
) -> Result<RecordingEntry> {
    let facts = clip_source(path)?;
    let video = if clip.picture == ClipPicture::Copy {
        original.video.clone()
    } else {
        RecordingVideo {
            codec: VideoCodec::H264.label().into(),
            // Any encoder that worked. The log names it.
            encoder: String::new(),
            size: facts.size,
            fps: facts.fps,
        }
    };
    let name = shell::file_name(Path::new(&original.path));
    Ok(RecordingEntry {
        id: RecordingId::new(),
        path: path.display().to_string(),
        started_at: OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc()),
        duration_ms: facts.duration_ms,
        size_bytes: std::fs::metadata(path)?.len(),
        video,
        state: RecordingState::Complete,
        note: Some(format!("Part of {name}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_some_pictures_are_decoded_at_the_same_time() {
        let (turns, most) = (Turns::default(), Mutex::new(0));
        // Nobody ends a turn before all of them are taken, however busy the computer is.
        let full = std::sync::Barrier::new(DECODERS);
        std::thread::scope(|scope| {
            for _ in 0..4 * DECODERS {
                scope.spawn(|| {
                    let _turn = turns.wait();
                    let now = *turns.taken.lock();
                    let mut most = most.lock();
                    *most = now.max(*most);
                    drop(most);
                    full.wait();
                    std::thread::sleep(std::time::Duration::from_millis(5));
                });
            }
        });
        assert_eq!((*most.lock(), *turns.taken.lock()), (DECODERS, 0));
    }
}
