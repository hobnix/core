//! What a browser sends to the POST routes, read as `_read`, `_same_origin` and `_json_body` of scripts/web-serve.py read it.

use super::super::text::{header_text, python_strip};
use http_body_util::{BodyExt, Limited};
use hyper::HeaderMap;
use hyper::body::Bytes;
use hyper::header::{CONTENT_LENGTH, CONTENT_TYPE, HOST, ORIGIN};
use serde_json::{Map, Value};

/// The body, `_read`: the `Content-Length` bytes. None when the length is no number, is negative or is over `limit` (the connection
/// ends then). No `Content-Length` is no body: Python reads none and takes `{}`.
pub(in crate::web) async fn read_body<B>(
    headers: &HeaderMap,
    body: B,
    limit: usize,
) -> Option<Bytes>
where
    B: hyper::body::Body + Unpin,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let length = if headers.contains_key(CONTENT_LENGTH) {
        python_int(&header_text(headers, CONTENT_LENGTH))?
    } else {
        0
    };
    let length = usize::try_from(length).ok().filter(|n| *n <= limit)?;
    if length == 0 {
        return Some(Bytes::new());
    }
    let collected = Limited::new(body, length).collect().await.ok()?;
    Some(collected.to_bytes())
}

/// `int(text)` for what a length can be: optional sign, digits and underscores between digits, white space around.
fn python_int(text: &str) -> Option<i64> {
    let text = python_strip(text);
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let well_formed = digits
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_digit())
        && digits
            .chars()
            .all(|character| character.is_ascii_digit() || character == '_')
        && !digits.ends_with('_')
        && !digits.contains("__");
    if !well_formed {
        return None;
    }
    let number: i64 = digits.replace('_', "").parse().ok()?;
    Some(if text.starts_with('-') {
        -number
    } else {
        number
    })
}

/// `urllib.parse.urlsplit(origin).netloc`.
fn netloc(origin: &str) -> &str {
    let after_scheme = match origin.split_once("://") {
        Some((scheme, rest)) if is_scheme(scheme) => rest,
        _ => match origin.strip_prefix("//") {
            Some(rest) => rest,
            None => return "",
        },
    };
    after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
}

/// A scheme as `urlsplit` takes it: a letter, then letters, digits, `+`, `-` and `.`.
fn is_scheme(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|character| character.is_ascii_alphabetic())
        && text.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
}

/// `_same_origin`: an `Origin` and a `Host` that name the same place. A bearer token needs none; it is not in this group.
pub(in crate::web) fn same_origin(headers: &HeaderMap) -> bool {
    let origin = header_text(headers, ORIGIN);
    let host = header_text(headers, HOST);
    !origin.is_empty() && !host.is_empty() && netloc(&origin) == host
}

/// What `_json_body` made of the body.
#[derive(Debug, PartialEq)]
pub(in crate::web) enum Parsed {
    /// A JSON object.
    Object(Map<String, Value>),
    /// No body, the wrong type, no JSON or no object: `need a JSON body`.
    Missing,
}

/// `_json_body`: `Content-Type: application/json` and an object (an empty body is `{}`).
pub(in crate::web) fn json_body(headers: &HeaderMap, raw: Option<&[u8]>) -> Parsed {
    let kind = header_text(headers, CONTENT_TYPE);
    let is_json = python_strip(kind.split(';').next().unwrap_or_default()) == "application/json";
    let Some(raw) = raw.filter(|_| is_json) else {
        return Parsed::Missing;
    };
    if raw.is_empty() {
        return Parsed::Object(Map::new());
    }
    match serde_json::from_slice(raw) {
        Ok(Value::Object(map)) => Parsed::Object(map),
        _ => Parsed::Missing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_reads_a_length_like_this() {
        assert_eq!(python_int(" 12 "), Some(12));
        assert_eq!(python_int("+1_0"), Some(10));
        assert_eq!(python_int("-5"), Some(-5));
        for bad in ["", "x", "1__0", "_1", "1_", "1.5", "0x10", "--1"] {
            assert_eq!(python_int(bad), None, "{bad:?}");
        }
        assert_eq!(python_int("99999999999999999999"), None);
    }

    #[test]
    fn the_netloc_of_an_origin() {
        assert_eq!(netloc("http://homebox:8480"), "homebox:8480");
        assert_eq!(netloc("https://a.b/x?y"), "a.b");
        assert_eq!(netloc("//a.b/x"), "a.b");
        assert_eq!(netloc("null"), "");
        assert_eq!(netloc("1http://a"), "");
    }
}
