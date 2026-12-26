//! Translation of FFmpeg error codes.

use core::ffi::{c_char, c_int};

use recadra_core::{Error, ErrorKind, Result};

use crate::loader::Ffmpeg;

const fn fferrtag(a: u8, b: u8, c: u8, d: u8) -> c_int {
    -((a as c_int) | ((b as c_int) << 8) | ((c as c_int) << 16) | ((d as c_int) << 24))
}

pub(crate) const AVERROR_EOF: c_int = fferrtag(b'E', b'O', b'F', b' ');
pub(crate) const AVERROR_EXIT: c_int = fferrtag(b'E', b'X', b'I', b'T');
const AVERROR_INVALIDDATA: c_int = fferrtag(b'I', b'N', b'D', b'A');
const AVERROR_ENCODER_NOT_FOUND: c_int = fferrtag(0xF8, b'E', b'N', b'C');
const AVERROR_DECODER_NOT_FOUND: c_int = fferrtag(0xF8, b'D', b'E', b'C');
const AVERROR_PROTOCOL_NOT_FOUND: c_int = fferrtag(0xF8, b'P', b'R', b'O');

// errno values of the C runtime FFmpeg is built against (UCRT and mingw agree).
pub(crate) const EAGAIN: c_int = 11;
const ENOENT: c_int = 2;
const EIO: c_int = 5;
const ENOMEM: c_int = 12;
const EACCES: c_int = 13;
const EINVAL: c_int = 22;
const ENOSPC: c_int = 28;
const EPIPE: c_int = 32;

pub(crate) const AVERROR_EAGAIN: c_int = -EAGAIN;

fn kind_for(code: c_int) -> ErrorKind {
    match code {
        AVERROR_EXIT => ErrorKind::Cancelled,
        AVERROR_INVALIDDATA => ErrorKind::Decoder,
        AVERROR_ENCODER_NOT_FOUND | AVERROR_DECODER_NOT_FOUND | AVERROR_PROTOCOL_NOT_FOUND => {
            ErrorKind::Unsupported
        }
        c if c == -ENOENT => ErrorKind::NotFound,
        c if c == -EACCES => ErrorKind::PermissionDenied,
        c if c == -ENOSPC => ErrorKind::DiskFull,
        c if c == -EINVAL => ErrorKind::InvalidInput,
        c if c == -ENOMEM => ErrorKind::Internal,
        c if c == -EPIPE => ErrorKind::Network,
        c if c == -EIO => ErrorKind::Io,
        // CRT network errno values (100..=140) and Winsock codes (10000..=11999).
        -140..=-100 | -11999..=-10000 => ErrorKind::Network,
        _ => ErrorKind::Backend,
    }
}

/// Human-readable text for an FFmpeg error code.
pub(crate) fn describe(ff: &Ffmpeg, code: c_int) -> String {
    let mut buf = [0 as c_char; 256];
    // SAFETY: the buffer is writable and its length is passed correctly.
    // `av_strerror` always writes a terminated string, even for unknown codes.
    let text = unsafe {
        ff.util.av_strerror(code, buf.as_mut_ptr(), buf.len());
        std::ffi::CStr::from_ptr(buf.as_ptr())
    };
    text.to_string_lossy().into_owned()
}

pub(crate) fn make(ff: &Ffmpeg, code: c_int, what: &str) -> Error {
    Error::new(kind_for(code), what.to_string())
        .with_detail(format!("{} (FFmpeg error {code})", describe(ff, code)))
}

/// Turns a negative return code into an error with the message `what`.
pub(crate) fn check(ff: &Ffmpeg, code: c_int, what: &str) -> Result<c_int> {
    if code >= 0 {
        Ok(code)
    } else {
        Err(make(ff, code, what))
    }
}

pub(crate) fn out_of_memory(what: &str) -> Error {
    Error::internal(format!("Not enough memory for {what}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eof_matches_the_value_ffmpeg_uses() {
        // AVERROR_EOF is documented as FFERRTAG('E','O','F',' ').
        assert_eq!(AVERROR_EOF, -541478725);
    }

    #[test]
    fn network_and_disk_errors_are_recognised() {
        assert_eq!(kind_for(-ENOSPC), ErrorKind::DiskFull);
        assert_eq!(kind_for(-138), ErrorKind::Network);
        assert_eq!(kind_for(-10061), ErrorKind::Network);
        assert_eq!(kind_for(AVERROR_EXIT), ErrorKind::Cancelled);
    }
}
