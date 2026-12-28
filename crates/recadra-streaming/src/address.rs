//! Server addresses and stream keys.

use std::fmt;

use recadra_core::{Error, Result};
use recadra_diagnostics::register_secret;
use serde::Deserialize;
use ts_rs::TS;
use url::Url;

/// Longest accepted address or key. Keys of large services have less than 200 characters.
const MAX_LEN: usize = 1024;

/// Twitch lists its servers with this at the end, where the stream key would go.
const PLACEHOLDER: &str = "/{stream_key}";

/// A service whose page with the stream key Recadra can open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum StreamService {
    Youtube,
    Twitch,
}

impl StreamService {
    /// Where the user finds the stream key after signing in.
    pub fn key_page(self) -> &'static str {
        match self {
            Self::Youtube => "https://www.youtube.com/live_dashboard",
            Self::Twitch => "https://dashboard.twitch.tv/settings/stream",
        }
    }
}

/// A checked address without any secret, so it can be shown and logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerAddress {
    /// `rtmp://host:port/app`
    url: String,
    app: String,
    secure: bool,
}

impl ServerAddress {
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        let text = text.strip_suffix(PLACEHOLDER).unwrap_or(text);
        if text.is_empty() {
            return Err(Error::invalid(
                "Enter the server address of your streaming service, such as \
                 rtmps://live.example.com/app.",
            ));
        }
        if text.len() > MAX_LEN || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(Error::invalid(
                "The server address must not contain spaces.",
            ));
        }
        // The parser's own message could repeat parts of the address, which may be secret.
        let url = Url::parse(text).map_err(|_| {
            Error::invalid(
                "The server address is not valid. It starts with rtmp:// or rtmps://, for \
                 example rtmps://live.example.com/app.",
            )
        })?;
        let secure = match url.scheme() {
            "rtmp" => false,
            "rtmps" => true,
            _ => {
                return Err(Error::invalid(
                    "The server address must start with rtmp:// or rtmps://.",
                ));
            }
        };
        if !url.username().is_empty() || url.password().is_some() {
            return Err(Error::invalid(
                "The server address must not contain a user name or password, because it is \
                 saved in the profile file.",
            ));
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(Error::invalid(
                "The server address must end before the question mark. Add everything after it to \
                 the stream key, which is stored securely.",
            ));
        }
        let host = url.host_str().filter(|h| !h.is_empty()).ok_or_else(|| {
            Error::invalid("The server address has no host name, such as live.example.com.")
        })?;
        let app = url.path().trim_matches('/').to_owned();
        if app.is_empty() {
            return Err(Error::invalid(
                "The server address needs the name of an application after the host, such as \
                 /app or /live2.",
            ));
        }
        let port = url.port().unwrap_or(if secure { 443 } else { 1935 });
        Ok(Self {
            url: format!("{}://{host}:{port}/{app}", url.scheme()),
            app,
            secure,
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub(crate) fn app(&self) -> &str {
        &self.app
    }

    /// The connection is encrypted.
    pub fn is_secure(&self) -> bool {
        self.secure
    }
}

impl fmt::Display for ServerAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.url)
    }
}

/// The secret part of a stream. It never appears in logs or error messages.
#[derive(Clone, PartialEq, Eq)]
pub struct StreamKey(String);

impl StreamKey {
    pub fn new(text: &str) -> Result<Self> {
        let key = text.trim();
        if key.is_empty() {
            return Err(Error::invalid(
                "Enter the stream key. Your streaming service shows it in its live settings.",
            ));
        }
        if key.len() > MAX_LEN || key.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(Error::invalid(
                "The stream key must not contain spaces or line breaks. Copy it again from your \
                 streaming service.",
            ));
        }
        register_secret(key);
        Ok(Self(key.to_owned()))
    }

    /// The key itself, for storing it or sending it to the server.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for StreamKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StreamKey([hidden])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_normalized() {
        for (input, url, app, secure) in [
            (
                "rtmp://a.example.com/live2",
                "rtmp://a.example.com:1935/live2",
                "live2",
                false,
            ),
            (
                " rtmps://a.example.com/app/ ",
                "rtmps://a.example.com:443/app",
                "app",
                true,
            ),
            (
                "RTMP://127.0.0.1:19350/a/b",
                "rtmp://127.0.0.1:19350/a/b",
                "a/b",
                false,
            ),
            ("rtmp://[::1]/live", "rtmp://[::1]:1935/live", "live", false),
        ] {
            let address = ServerAddress::parse(input).unwrap();
            assert_eq!((address.url(), address.app()), (url, app));
            assert_eq!(address.is_secure(), secure);
        }
    }

    #[test]
    fn the_place_of_the_key_is_left_out_of_an_address() {
        let address = ServerAddress::parse("rtmps://live.example.com/app/{stream_key}").unwrap();
        assert_eq!(address.url(), "rtmps://live.example.com:443/app");
        assert_eq!(address.app(), "app");
        // It does not count as the application, which is still missing here.
        let error = ServerAddress::parse("rtmps://live.example.com/{stream_key}").unwrap_err();
        assert!(
            error.message.contains("name of an application"),
            "{}",
            error.message
        );
    }

    #[test]
    fn unusable_addresses_are_explained_without_repeating_them() {
        for (input, hint) in [
            ("", "Enter the server address"),
            ("live.example.com/app", "not valid"),
            ("https://live.example.com/app", "rtmp:// or rtmps://"),
            ("file:///C:/secret", "rtmp:// or rtmps://"),
            ("rtmp://user:hunter2@host/app", "user name or password"),
            ("rtmp://host/app?token=hunter2", "question mark"),
            ("rtmp://host", "name of an application"),
            ("rtmp:///app", "host name"),
            ("rtmp://host/app key", "spaces"),
            ("rtmp://host:99999/hunter2", "not valid"),
        ] {
            let error = ServerAddress::parse(input).unwrap_err();
            assert!(error.message.contains(hint), "{input}: {}", error.message);
            assert!(
                !error.log_line().contains("hunter2"),
                "{}",
                error.log_line()
            );
        }
    }

    #[test]
    fn services_show_the_key_on_pages_of_their_own() {
        let pages = [StreamService::Youtube, StreamService::Twitch].map(StreamService::key_page);
        assert_eq!(
            pages,
            [
                "https://www.youtube.com/live_dashboard",
                "https://dashboard.twitch.tv/settings/stream",
            ]
        );
    }

    #[test]
    fn keys_are_checked_and_never_printed() {
        let key = StreamKey::new("  live_123_abcDEF?bandwidth=1 \r\n").unwrap();
        assert_eq!(key.reveal(), "live_123_abcDEF?bandwidth=1");
        assert!(!format!("{key:?}").contains("abc"));
        assert!(!recadra_diagnostics::redact("x live_123_abcDEF?bandwidth=1").contains("abcDEF"));
        for bad in ["", "  ", "a b", "a\nb"] {
            assert!(StreamKey::new(bad).is_err(), "{bad:?}");
        }
    }
}
