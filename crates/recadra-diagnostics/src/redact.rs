//! Removal of secrets and personal paths from text.

use std::sync::OnceLock;

use parking_lot::RwLock;

const HIDDEN: &str = "[hidden]";

/// Secrets shorter than this would match ordinary words.
const MIN_SECRET: usize = 4;

fn secrets() -> &'static RwLock<Vec<String>> {
    static SECRETS: OnceLock<RwLock<Vec<String>>> = OnceLock::new();
    SECRETS.get_or_init(Default::default)
}

/// Hides `secret` in all text that passes through [`redact`] from now on.
pub fn register_secret(secret: &str) {
    let secret = secret.trim();
    if secret.len() < MIN_SECRET {
        return;
    }
    let mut list = secrets().write();
    if !list.iter().any(|s| s == secret) {
        list.push(secret.to_owned());
        // A key that contains another one must be replaced first.
        list.sort_by_key(|s| std::cmp::Reverse(s.len()));
    }
}

/// Replaces registered secrets, credentials in addresses and the name of the
/// user's profile folder.
pub fn redact(text: &str) -> String {
    let mut out = text.to_owned();
    for secret in secrets().read().iter() {
        if out.contains(secret.as_str()) {
            out = out.replace(secret.as_str(), HIDDEN);
        }
    }
    hide_user_folder(&hide_url_credentials(&out))
}

/// Hides everything that can carry a key in a streaming address: user and
/// password, the query, and the last part of an RTMP path.
fn hide_url_credentials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("://") {
        let start = rest[..pos]
            .rfind(|c: char| !c.is_ascii_alphanumeric())
            .map_or(0, |i| {
                i + rest[i..].chars().next().map_or(1, char::len_utf8)
            });
        let scheme = rest[start..pos].to_ascii_lowercase();
        let after = &rest[pos + 3..];
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
            .unwrap_or(after.len());
        out.push_str(&rest[..pos + 3]);
        out.push_str(&clean_address(&scheme, &after[..end]));
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn clean_address(scheme: &str, address: &str) -> String {
    let (address, query) = match address.split_once('?') {
        Some((a, _)) => (a, true),
        None => (address, false),
    };
    let (host, path) = match address.split_once('/') {
        Some((h, p)) => (h, Some(p)),
        None => (address, None),
    };
    let host = match host.rsplit_once('@') {
        Some((_, h)) => format!("{HIDDEN}@{h}"),
        None => host.to_owned(),
    };
    let mut out = host;
    if let Some(path) = path {
        out.push('/');
        match path.split_once('/') {
            // rtmp://host/app/key: everything after the application name.
            Some((app, key)) if scheme.starts_with("rtmp") && !key.is_empty() => {
                out.push_str(app);
                out.push('/');
                out.push_str(HIDDEN);
            }
            _ => out.push_str(path),
        }
    }
    if query {
        out.push('?');
        out.push_str(HIDDEN);
    }
    out
}

/// Replaces `C:\Users\Name` by `%USERPROFILE%`.
fn hide_user_folder(text: &str) -> String {
    static HOME: OnceLock<Option<String>> = OnceLock::new();
    let home = HOME.get_or_init(|| std::env::var("USERPROFILE").ok().filter(|h| h.len() > 3));
    match home {
        Some(home) => replace_ignore_case(
            &replace_ignore_case(text, home, "%USERPROFILE%"),
            &home.replace('\\', "/"),
            "%USERPROFILE%",
        ),
        None => text.to_owned(),
    }
}

fn replace_ignore_case(text: &str, needle: &str, with: &str) -> String {
    // ASCII case folding keeps byte positions identical, which slicing relies on.
    let (hay, find) = (text.to_ascii_lowercase(), needle.to_ascii_lowercase());
    let (mut out, mut last) = (String::with_capacity(text.len()), 0);
    for (pos, _) in hay.match_indices(&find) {
        out.push_str(&text[last..pos]);
        out.push_str(with);
        last = pos + find.len();
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_secrets_disappear_everywhere() {
        register_secret("live_4711_abcdef");
        register_secret("live_4711_abcdef_long");
        let out = redact("key=live_4711_abcdef_long; again live_4711_abcdef.");
        assert_eq!(out, "key=[hidden]; again [hidden].");
    }

    #[test]
    fn short_values_do_not_garble_the_log() {
        register_secret("a");
        assert_eq!(redact("a cat"), "a cat");
    }

    #[test]
    fn keys_in_addresses_are_hidden_without_registration() {
        for (input, expected) in [
            (
                "open rtmp://live.example.com/app/sk_1 failed",
                "open rtmp://live.example.com/app/[hidden] failed",
            ),
            (
                "RTMPS://u:p@h:443/app/key?x=1",
                "RTMPS://[hidden]@h:443/app/[hidden]?[hidden]",
            ),
            ("rtmp://h/app", "rtmp://h/app"),
            (
                "https://example.com/a/b?token=1 ok",
                "https://example.com/a/b?[hidden] ok",
            ),
            ("\u{e9}rtmp://h/a/k", "\u{e9}rtmp://h/a/[hidden]"),
            ("no address here", "no address here"),
        ] {
            assert_eq!(redact(input), expected);
        }
    }

    #[test]
    fn the_user_folder_is_hidden() {
        let Ok(home) = std::env::var("USERPROFILE") else {
            return;
        };
        let out = redact(&format!(r"saved {}\Videos\a.mkv", home.to_uppercase()));
        assert_eq!(out, r"saved %USERPROFILE%\Videos\a.mkv");
    }
}
