//! Recordings for the player and the pictures in the window.
//!
//! The page asks for `http://recording.localhost/<id>`. Only files in the list of recordings
//! can be reached, and only by the id of their entry, never by a path.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use recadra_app::Studio;
use recadra_core::{Context, Error, RecordingId, Result};
use tauri::http::header::{ACCEPT_RANGES, CACHE_CONTROL, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use tauri::http::response::Builder;
use tauri::http::{Request, Response, StatusCode};

pub const SCHEME: &str = "recording";

/// Longest piece of a file in one answer. The player asks for the next one by itself.
const PIECE: u64 = 4 << 20;

pub fn answer(studio: &Studio, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let recording = RecordingId::from(request.uri().path().trim_start_matches('/'));
    let result = match request.uri().query() {
        Some(query) => picture(studio, &recording, query),
        None => studio.recording_file(&recording).and_then(|path| {
            let range = request.headers().get(RANGE).and_then(|r| r.to_str().ok());
            piece(&path, range.unwrap_or("bytes=0-"))
        }),
    };
    result.unwrap_or_else(|e| {
        tracing::debug!(error = %e.log_line(), "a recording cannot be shown");
        let mut nothing = Response::new(Vec::new());
        *nothing.status_mut() = StatusCode::NOT_FOUND;
        nothing
    })
}

/// Nothing of a recording may stay in the storage of the browser.
fn builder() -> Builder {
    Response::builder().header(CACHE_CONTROL, "no-store")
}

fn complete(builder: Builder, body: Vec<u8>) -> Result<Response<Vec<u8>>> {
    builder
        .body(body)
        .map_err(|e| Error::internal("The answer is not valid.").with_detail(e.to_string()))
}

fn picture(studio: &Studio, recording: &RecordingId, query: &str) -> Result<Response<Vec<u8>>> {
    let number = |name: &str| {
        query
            .split('&')
            .filter_map(|part| part.split_once('='))
            .find(|(key, _)| *key == name)
            .and_then(|(_, value)| value.parse::<u32>().ok())
    };
    let (Some(at), Some(height)) = (number("at"), number("height")) else {
        return Err(Error::invalid(
            "The time or the size of the picture is missing.",
        ));
    };
    let exact = number("exact") == Some(1);
    let jpeg = studio.recording_picture(recording, at.into(), height, exact)?;
    complete(builder().header(CONTENT_TYPE, "image/jpeg"), jpeg)
}

/// The bytes that a player wants, or the first ones of them.
fn wanted(range: &str, length: u64) -> Option<Range<u64>> {
    let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
    let start: u64 = start.trim().parse().ok()?;
    let last = match end.trim() {
        "" => length,
        end => end.parse::<u64>().ok()?.saturating_add(1).min(length),
    };
    (start < last).then(|| start..last.min(start + PIECE))
}

fn piece(path: &Path, range: &str) -> Result<Response<Vec<u8>>> {
    let mut file = File::open(path).context("The recording cannot be read.")?;
    let length = file.metadata()?.len();
    let Some(Range { start, end }) = wanted(range, length) else {
        let builder = builder()
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(CONTENT_RANGE, format!("bytes */{length}"));
        return complete(builder, Vec::new());
    };
    let mut bytes = Vec::with_capacity((end - start) as usize);
    file.seek(SeekFrom::Start(start))?;
    file.take(end - start).read_to_end(&mut bytes)?;
    let kind = match path.extension().and_then(|e| e.to_str()) {
        Some(e) if e.eq_ignore_ascii_case("mp4") => "video/mp4",
        Some(e) if e.eq_ignore_ascii_case("mov") => "video/quicktime",
        _ => "video/x-matroska",
    };
    let builder = builder()
        .status(StatusCode::PARTIAL_CONTENT)
        .header(CONTENT_TYPE, kind)
        .header(ACCEPT_RANGES, "bytes")
        .header(
            CONTENT_RANGE,
            format!("bytes {start}-{}/{length}", start + bytes.len() as u64 - 1),
        );
    complete(builder, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_gets_the_piece_that_it_asks_for() {
        assert_eq!(wanted("bytes=0-", 10), Some(0..10));
        assert_eq!(wanted("bytes=3-5", 10), Some(3..6));
        assert_eq!(wanted("bytes=3-500", 10), Some(3..10));
        assert_eq!(wanted("bytes=0-", 3 * PIECE), Some(0..PIECE));
        assert_eq!(wanted("bytes=9-", 10), Some(9..10));
        for nonsense in [
            "bytes=10-",
            "bytes=5-3",
            "bytes=-5",
            "bytes=a-b",
            "",
            "items=0-1",
        ] {
            assert_eq!(wanted(nonsense, 10), None, "{nonsense}");
        }
    }

    #[test]
    fn files_are_read_in_pieces() {
        let path = std::env::temp_dir().join(format!("piece {}.mp4", std::process::id()));
        std::fs::write(&path, b"0123456789").unwrap();
        let answer = piece(&path, "bytes=2-4").unwrap();
        assert_eq!(answer.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(answer.body(), b"234");
        let header = |name| answer.headers()[name].to_str().unwrap();
        assert_eq!(header(CONTENT_RANGE), "bytes 2-4/10");
        assert_eq!(header(CONTENT_TYPE), "video/mp4");
        assert_eq!(header(CACHE_CONTROL), "no-store");
        let beyond = piece(&path, "bytes=20-").unwrap();
        assert_eq!(beyond.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(beyond.headers()[CONTENT_RANGE], "bytes */10");
        std::fs::remove_file(&path).unwrap();
    }
}
