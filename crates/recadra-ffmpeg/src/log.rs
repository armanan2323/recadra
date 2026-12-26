//! Routes FFmpeg's log output into `tracing`.
//!
//! FFmpeg can print URLs, and an RTMP URL contains the stream key. Every line is
//! therefore scrubbed before it is logged.

use core::ffi::{c_char, c_int, c_void};
use std::cell::RefCell;
use std::sync::OnceLock;

use crate::ffi::types::{self, va_list};
use crate::loader::{self, Ffmpeg};

type Redactor = Box<dyn Fn(&str) -> String + Send + Sync>;
static REDACTOR: OnceLock<Redactor> = OnceLock::new();

/// Installs an extra scrubbing step, used to remove known secrets such as the
/// current stream key. Only the first call has an effect.
pub fn set_log_redactor(redactor: impl Fn(&str) -> String + Send + Sync + 'static) {
    let _ = REDACTOR.set(Box::new(redactor));
}

thread_local! {
    static COLLECTED: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// Runs `action` and returns the error messages that FFmpeg logged on this thread in the
/// meantime. They often contain the reason that the error code lacks.
pub fn collect_errors<T>(action: impl FnOnce() -> T) -> (T, Vec<String>) {
    COLLECTED.with_borrow_mut(|c| *c = Some(Vec::new()));
    let result = action();
    (result, COLLECTED.take().unwrap_or_default())
}

/// Replaces everything after the host in RTMP URLs.
fn scrub_urls(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find("rtmp") {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let end = tail.find([' ', '\'', '"', '\n', ',']).unwrap_or(tail.len());
        let url = &tail[..end];
        match url.find("://") {
            Some(scheme) => {
                let host_start = scheme + 3;
                let host_len = url[host_start..]
                    .find('/')
                    .unwrap_or(url.len() - host_start);
                // Drop user info, which can also carry credentials.
                let host = &url[host_start..host_start + host_len];
                let host = host.rsplit('@').next().unwrap_or(host);
                out.push_str(&url[..host_start]);
                out.push_str(host);
                if host_start + host_len < url.len() {
                    out.push_str("/[redacted]");
                }
            }
            None => out.push_str(url),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

unsafe extern "C" fn callback(avcl: *mut c_void, level: c_int, fmt: *const c_char, args: va_list) {
    if level > types::AV_LOG_WARNING as c_int {
        return;
    }
    let Some(ff) = loader::loaded() else { return };
    let mut buf = [0 as c_char; 1024];
    let mut prefix: c_int = 1;
    // SAFETY: FFmpeg guarantees `avcl`, `fmt` and `args` are valid for this call.
    // The buffer length is passed, and the output is always terminated.
    let line = unsafe {
        ff.util.av_log_format_line2(
            avcl,
            level,
            fmt,
            args,
            buf.as_mut_ptr(),
            buf.len() as c_int,
            &mut prefix,
        );
        std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy()
    };
    let line = line.trim();
    if line.is_empty() {
        return;
    }
    let mut line = scrub_urls(line);
    if let Some(redact) = REDACTOR.get() {
        line = redact(&line);
    }
    if level <= types::AV_LOG_ERROR as c_int {
        // Not available while the thread is ending, and nobody is waiting then.
        let _ = COLLECTED.try_with(|c| {
            if let Ok(mut c) = c.try_borrow_mut()
                && let Some(lines) = c.as_mut()
            {
                lines.push(line.clone());
            }
        });
        tracing::warn!(target: "ffmpeg", "{line}");
    } else {
        tracing::debug!(target: "ffmpeg", "{line}");
    }
}

pub(crate) fn install(ff: &'static Ffmpeg) {
    // SAFETY: the callback is a static function and is valid for the lifetime of
    // the process, as is the library itself.
    unsafe {
        ff.util.av_log_set_level(types::AV_LOG_WARNING as c_int);
        ff.util.av_log_set_callback(Some(callback));
    }
}

#[cfg(test)]
mod tests {
    use super::scrub_urls;

    #[test]
    fn stream_keys_are_removed_from_urls() {
        let line = "Cannot open connection rtmps://live.example.com:443/app/live_123_SECRET now";
        assert_eq!(
            scrub_urls(line),
            "Cannot open connection rtmps://live.example.com:443/[redacted] now"
        );
    }

    #[test]
    fn user_info_is_removed() {
        assert_eq!(
            scrub_urls("rtmp://user:pw@host/app/k"),
            "rtmp://host/[redacted]"
        );
    }

    #[test]
    fn other_text_is_untouched() {
        assert_eq!(scrub_urls("rtmp handshake failed"), "rtmp handshake failed");
        assert_eq!(scrub_urls("nothing here"), "nothing here");
    }
}
