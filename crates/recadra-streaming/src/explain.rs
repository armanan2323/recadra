//! Turns network errors into messages that tell the user what to do.

use recadra_core::{Error, ErrorKind};
use recadra_diagnostics::redact;

/// Windows error codes for certificates, with an explanation.
const CERTIFICATE: &[(&str, &str)] = &[
    ("80090325", "It was not issued by a trusted authority."),
    (
        "80090328",
        "It has expired. Also check the date and time of this computer.",
    ),
    ("80090322", "It belongs to a different server name."),
    ("80090327", "It is not valid."),
    (
        "80092013",
        "Windows could not check whether it was revoked.",
    ),
];

/// Explains why no connection could be established. `log` contains the messages of FFmpeg.
pub fn connecting(error: Error, log: &[String]) -> Error {
    if error.kind == ErrorKind::Cancelled {
        return Error {
            message: "Connecting was cancelled.".into(),
            ..error
        };
    }
    let text = redact(&log.join(" | "));
    let lower = text.to_lowercase();
    let contains = |part: &str| lower.contains(part);
    let certificate = CERTIFICATE.iter().find(|(code, _)| lower.contains(code));
    let (kind, message) = if let Some(reason) = server_message(&text) {
        (
            ErrorKind::Network,
            format!(
                "The server rejected the stream. Check the stream key and whether your account \
                 can go live. The server says: {reason}"
            ),
        )
    } else if let Some((_, reason)) = certificate {
        (
            ErrorKind::Network,
            format!(
                "The certificate of the server could not be verified, so nothing was sent. \
                 {reason}"
            ),
        )
    } else if contains("security context") || contains("tls") {
        let message = "No encrypted connection could be established. Check the server address, or \
                       whether a security program blocks the connection.";
        (ErrorKind::Network, message.into())
    } else if contains("resolve hostname") {
        let message = "The server was not found. Check the server address and your internet \
                       connection.";
        (ErrorKind::Network, message.into())
    } else if error.kind == ErrorKind::Timeout || contains("number -138") {
        let message = "The server did not answer in time. Check the server address and your \
                       internet connection.";
        (ErrorKind::Timeout, message.into())
    } else if contains("number -107") || contains("refused") {
        let message = "The server does not accept connections at this address. Check the server \
                       address and its port.";
        (ErrorKind::Network, message.into())
    } else {
        let message = "The connection to the server failed. Check the server address, the stream \
                       key and your internet connection.";
        (ErrorKind::Network, message.into())
    };
    let detail = [error.detail.unwrap_or(error.message), text].join(" | ");
    Error::new(kind, message).with_detail(detail)
}

/// Reason from a message like `[rtmp @ 0x1] Server error: Stream key not found`.
fn server_message(log: &str) -> Option<String> {
    let start = log.find("Server error: ")? + "Server error: ".len();
    let reason = log[start..]
        .split(" | ")
        .next()?
        .trim()
        .trim_end_matches('.');
    // Some servers send long technical texts.
    let short: String = reason
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    (!short.is_empty()).then(|| format!("{short}."))
}

/// Explains the end of an existing connection.
pub fn lost(error: Error, log: &[String]) -> Error {
    if error.kind == ErrorKind::Cancelled {
        return error;
    }
    let (kind, message) = match error.kind {
        ErrorKind::Timeout => (ErrorKind::Network, "The server stopped receiving data."),
        // The data was refused before it was sent, so the network is not to blame.
        ErrorKind::InvalidInput | ErrorKind::Internal | ErrorKind::Decoder => (
            ErrorKind::Internal,
            "Recadra could not send a part of the stream because of an internal error.",
        ),
        _ => (ErrorKind::Network, "The connection to the server was lost."),
    };
    let detail = [
        error.detail.unwrap_or(error.message),
        redact(&log.join(" | ")),
    ]
    .join(" | ");
    Error::new(kind, message).with_detail(detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn explain(kind: ErrorKind, log: &str) -> Error {
        connecting(
            Error::new(kind, "The output could not be opened."),
            &[log.to_owned()],
        )
    }

    #[test]
    fn typical_problems_are_recognized() {
        for (kind, log, expected) in [
            (
                ErrorKind::Backend,
                "[rtmp @ 0x1] Server error: Stream key is not valid.",
                "The server says: Stream key is not valid.",
            ),
            (
                ErrorKind::Network,
                "[tcp @ 0x1] Failed to resolve hostname live.example.com: No such host",
                "was not found",
            ),
            (
                ErrorKind::Network,
                "[tcp @ 0x1] Connection to tcp://127.0.0.1:1 failed: Error number -107 occurred",
                "does not accept connections",
            ),
            (
                ErrorKind::Backend,
                "[tls @ 0x1] Creating security context failed (0x80090325)",
                "not issued by a trusted authority",
            ),
            (ErrorKind::Timeout, "", "did not answer in time"),
            (ErrorKind::Io, "", "connection to the server failed"),
        ] {
            let error = explain(kind, log);
            assert!(error.message.contains(expected), "{}", error.message);
        }
        assert_eq!(explain(ErrorKind::Cancelled, "").kind, ErrorKind::Cancelled);
    }

    #[test]
    fn internal_errors_are_not_blamed_on_the_network() {
        for (kind, expected) in [
            (ErrorKind::Network, "connection to the server was lost"),
            (ErrorKind::Io, "connection to the server was lost"),
            (ErrorKind::Backend, "connection to the server was lost"),
            (ErrorKind::Timeout, "stopped receiving"),
            (ErrorKind::InvalidInput, "internal error"),
        ] {
            let error = lost(Error::new(kind, "The packet could not be written."), &[]);
            assert!(
                error.message.contains(expected),
                "{kind:?}: {}",
                error.message
            );
        }
    }

    #[test]
    fn secrets_from_the_server_are_not_repeated() {
        recadra_diagnostics::register_secret("sk_live_zzz111");
        let error = explain(ErrorKind::Backend, "Server error: bad name sk_live_zzz111");
        assert!(!error.log_line().contains("zzz111"), "{}", error.log_line());
        let error = lost(
            Error::new(ErrorKind::Io, "x"),
            &["key sk_live_zzz111".into()],
        );
        assert!(!error.log_line().contains("zzz111"), "{}", error.log_line());
    }
}
