//! What pages are allowed to do, and what the program says when they fail.

use std::time::Duration;

use webview2_com::Microsoft::Web::WebView2::Win32::*;

/// A page that failed is loaded again after these pauses. The last one repeats.
const PAUSES: [u64; 4] = [2, 5, 15, 30];

/// Pause before the next attempt after this many failures in a row.
pub fn pause(failures: usize) -> Duration {
    Duration::from_secs(PAUSES[failures.saturating_sub(1).min(PAUSES.len() - 1)])
}

/// Only web pages. Everything else, for example files or the settings of the browser, could
/// show or read things that do not come from the web.
pub fn is_web_address(address: &str) -> bool {
    let scheme = address.split("://").next().unwrap_or_default();
    scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
}

/// The server of an address, for the log. The rest can contain keys.
pub fn host(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit('@').next().unwrap_or_default()
}

/// Why a page was not loaded, or `None` if it was. `http` is 0 without an answer.
pub fn problem(success: bool, http: i32, error: COREWEBVIEW2_WEB_ERROR_STATUS) -> Option<String> {
    match http {
        401 | 403 => {
            return Some(format!(
                "The server does not allow access to this page (error {http})."
            ));
        }
        404 | 410 => {
            return Some(format!(
                "The server does not have this page (error {http})."
            ));
        }
        400..=499 => {
            return Some(format!(
                "The server refused to send this page (error {http})."
            ));
        }
        500.. => {
            return Some(format!(
                "The server of the page has a problem (error {http})."
            ));
        }
        _ if success => return None,
        _ => {}
    }
    let text = match error {
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => {
            "The address was not found. Check the spelling and the network connection."
        }
        COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE
        | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET => {
            "The server of the page cannot be reached."
        }
        COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => "There is no network connection.",
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => "The server of the page did not answer in time.",
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => {
            "The certificate of the server is not valid, so the page was not opened."
        }
        // Among others, this is all that WebView2 says when nothing listens at the address.
        _ => "The page could not be loaded. Check the address and whether its server is running.",
    };
    Some(text.into())
}

/// A text for JavaScript or JSON with this content.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            // Line ends, other control characters, and "</script>" to be safe.
            c if c.is_control() || matches!(c, '<' | '\u{2028}' | '\u{2029}') => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Parameters for `Runtime.evaluate` that give the page the styles of the user. They replace
/// those of an earlier request.
pub fn styles_request(css: &str) -> String {
    let script = format!(
        "(() => {{
            const key = Symbol.for('recadra styles');
            let sheet = document.adoptedStyleSheets.find((s) => s[key]);
            if (!sheet) {{
                sheet = new CSSStyleSheet();
                sheet[key] = true;
                document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
            }}
            sheet.replaceSync({});
        }})()",
        quoted(css)
    );
    // The rules for texts in JavaScript and JSON are the same for everything that is left.
    format!(r#"{{"expression":{}}}"#, quoted(&script))
}

/// Parameters for `Page.captureScreenshot` that cause as little work as possible.
pub const SMALL_PICTURE: &str = r#"{"format":"jpeg","quality":1,"optimizeForSpeed":true}"#;

/// Script that takes away printing and signing in with Windows, which would open windows.
/// WebView2 has events for everything else of this kind, but none for these. It runs in all
/// frames before the page.
pub const NO_WINDOWS: &str = "(() => {
    const nothing = () => {};
    Object.defineProperty(window, 'print', { value: nothing });
    delete Navigator.prototype.credentials;
    const run = Document.prototype.execCommand;
    Object.defineProperty(Document.prototype, 'execCommand', {
        value(command, ...rest) {
            const name = String(command);
            return name.toLowerCase() === 'print' ? false : run.call(this, name, ...rest);
        },
    });
})()";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_pages_are_allowed() {
        for good in [
            "https://example.com/a?b=c",
            "http://127.0.0.1:80",
            "HTTPS://A.B",
        ] {
            assert!(is_web_address(good), "{good}");
        }
        for bad in [
            "",
            "about:blank",
            "file:///C:/Windows/win.ini",
            "edge://settings",
            "javascript:alert('https://')",
            "data:text/html,https://example.com",
            "ms-settings:privacy",
            "example.com",
        ] {
            assert!(!is_web_address(bad), "{bad}");
        }
    }

    #[test]
    fn logs_get_only_the_server() {
        assert_eq!(host("https://a.example/overlay?key=1"), "a.example");
        assert_eq!(host("http://name:word@b.example:81/x"), "b.example:81");
        assert_eq!(host("https://c.example#key"), "c.example");
        assert_eq!(host("https://d.example?key=a@b"), "d.example");
    }

    #[test]
    fn failures_are_explained() {
        let none = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
        assert_eq!(problem(true, 200, none), None);
        // Pages from the cache or a worker have no status.
        assert_eq!(problem(true, 0, none), None);
        for (http, word) in [(403, "allow"), (404, "404"), (429, "429"), (503, "503")] {
            for success in [true, false] {
                assert!(
                    problem(success, http, none).unwrap().contains(word),
                    "{http}"
                );
            }
        }
        let refused = COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT;
        assert!(problem(false, 0, refused).unwrap().contains("reached"));
        assert!(problem(false, 0, none).unwrap().contains("could not"));
    }

    #[test]
    fn pauses_grow_and_end() {
        let seconds: Vec<_> = (0..7).map(|n| pause(n).as_secs()).collect();
        assert_eq!(seconds, [2, 2, 5, 15, 30, 30, 30]);
    }

    #[test]
    fn styles_stay_inside_their_text() {
        assert_eq!(quoted("a"), "\"a\"");
        assert_eq!(quoted("\"\\\n"), r#""\"\\\u000a""#);
        assert_eq!(quoted("</script>\u{2028}"), r#""\u003c/script>\u2028""#);
        let request = styles_request("p::after { content: \"\\n\" }");
        assert!(
            request.starts_with(r#"{"expression":"(() => {"#),
            "{request}"
        );
        assert!(request.contains(r#"replaceSync(\"p::after { content: \\\"\\\\n\\\" }\")"#));
        assert!(request.ends_with(r#")()"}"#), "{request}");
    }
}
