//! `/api/hello` and the `hs-hello` meta of index.html: `_hello_static` (+ `facts` for the route) of scripts/web-serve.py from the
//! daemon's `page` and `facts`, written as `json.dumps` writes them (ASCII only, `", "` and `": "`, Python's key order). Without the
//! daemon the route answers 503 `daemon.away` (ADR 0037 rule 11).

use hobnix_core::api::socket::{DAEMON_AWAY, DAEMON_PROTOCOL, Fact, PageValues};
use std::fmt::Write as _;

/// The sentence of `daemon.away` (scripts/lib/error-codes.tsv, column text).
const AWAY_TEXT: &str =
    "The server's core service is not running. Wait a moment and reload the page.";

/// The sentence of `daemon.protocol` (scripts/lib/error-codes.tsv, column text).
const PROTOCOL_TEXT: &str =
    "The server is in the middle of an update. Reload the page in a minute.";

/// A JSON string as `json.dumps` writes it: every character past ASCII as `\uXXXX` (two for one outside the basic plane).
pub(super) fn string(out: &mut String, text: &str) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(character),
            _ => {
                let mut units = [0_u16; 2];
                for unit in character.encode_utf16(&mut units) {
                    // writing to a String cannot fail
                    let _written = write!(out, "\\u{unit:04x}");
                }
            }
        }
    }
    out.push('"');
}

fn flag(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

/// The members of `_hello_static`, without the closing brace.
fn hello_members(out: &mut String, page: &PageValues) {
    out.push_str("{\"locked\": ");
    out.push_str(flag(page.locked));
    out.push_str(", \"domain\": ");
    match &page.domain {
        None => out.push_str("null"),
        Some(domain) => {
            out.push_str("{\"available\": ");
            out.push_str(flag(domain.available));
            out.push_str(", \"workgroup\": ");
            string(out, &domain.workgroup);
            out.push_str(", \"realm\": ");
            string(out, &domain.realm);
            out.push('}');
        }
    }
    out.push_str(", \"local_user\": ");
    string(out, &page.local_user);
    out.push_str(", \"setup\": {\"open\": ");
    out.push_str(flag(page.setup_open));
    out.push('}');
}

/// `json.dumps(_hello_static())`.
pub(crate) fn hello_static(page: &PageValues) -> String {
    let mut out = String::new();
    hello_members(&mut out, page);
    out.push('}');
    out
}

/// The body of `/api/hello`: `_hello_static()` with `facts`.
pub(crate) fn hello(page: &PageValues, facts: &[Fact]) -> String {
    let mut out = String::new();
    hello_members(&mut out, page);
    out.push_str(", \"facts\": [");
    for (at, fact) in facts.iter().enumerate() {
        if at > 0 {
            out.push_str(", ");
        }
        out.push_str("{\"dot\": ");
        string(&mut out, &fact.dot);
        out.push_str(", \"text\": ");
        string(&mut out, &fact.text);
        out.push('}');
    }
    out.push_str("]}");
    out
}

/// The 503 body when the daemon is away (`is_protocol` false) or speaks another protocol.
pub(crate) fn refusal(is_protocol: bool) -> String {
    let (code, text) = if is_protocol {
        (DAEMON_PROTOCOL, PROTOCOL_TEXT)
    } else {
        (DAEMON_AWAY, AWAY_TEXT)
    };
    let mut out = String::from("{\"code\": ");
    string(&mut out, code);
    out.push_str(", \"error\": ");
    string(&mut out, text);
    out.push('}');
    out
}

/// `html.escape(text, quote=True)`.
fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(character),
        }
    }
    out
}

/// The tag `_static` puts in place of the empty `hs-hello` meta.
pub(crate) fn meta_tag(page: &PageValues) -> String {
    format!(
        "<meta name=\"hs-hello\" content=\"{}\">",
        html_escape(&hello_static(page))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use hobnix_core::api::socket::Domain;

    fn page() -> PageValues {
        PageValues {
            accent: "#9184d9".to_string(),
            terminal: false,
            locked: false,
            domain: Some(Domain {
                available: true,
                workgroup: "HOME".to_string(),
                realm: "ad.home.lan".to_string(),
            }),
            local_user: "admin\u{e9}\"'<&".to_string(),
            setup_open: false,
        }
    }

    #[test]
    fn hello_has_the_bytes_of_json_dumps() {
        assert_eq!(
            hello_static(&page()),
            r#"{"locked": false, "domain": {"available": true, "workgroup": "HOME", "realm": "ad.home.lan"}, "local_user": "admin\u00e9\"'<&", "setup": {"open": false}}"#
        );
        let none = PageValues {
            domain: None,
            locked: true,
            ..page()
        };
        let facts = [Fact {
            dot: "ok".to_string(),
            text: "Pool \u{1f600}".to_string(),
        }];
        assert_eq!(
            hello(&none, &facts),
            r#"{"locked": true, "domain": null, "local_user": "admin\u00e9\"'<&", "setup": {"open": false}, "facts": [{"dot": "ok", "text": "Pool \ud83d\ude00"}]}"#
        );
        assert!(hello(&none, &[]).ends_with(r#""facts": []}"#));
    }

    #[test]
    fn the_meta_is_escaped_as_html_escape_does() {
        let tag = meta_tag(&page());
        assert!(tag.starts_with("<meta name=\"hs-hello\" content=\"{&quot;locked&quot;: false,"));
        assert!(tag.contains(r"admin\u00e9\&quot;&#x27;&lt;&amp;"));
        assert!(tag.ends_with("}\">"));
    }

    #[test]
    fn the_refusals_name_their_code() {
        let away: serde_json::Value = serde_json::from_str(&refusal(false)).unwrap();
        assert_eq!(away["code"], DAEMON_AWAY);
        assert!(
            refusal(true).starts_with(r#"{"code": "daemon.protocol", "error": "The server is"#)
        );
    }
}
