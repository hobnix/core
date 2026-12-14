//! Header text as `web-serve.py` sees it, so the ported checks give the same answers: Python's `http.server` decodes a header as
//! Latin-1, `headers.get` gives the first of several, and `str.strip` takes more than ASCII white space.

use hyper::HeaderMap;
use hyper::header::{AUTHORIZATION, AsHeaderName};

/// The first value of `name` as Latin-1 text (each byte one character), or empty when there is none.
pub(crate) fn header_text(headers: &HeaderMap, name: impl AsHeaderName) -> String {
    headers
        .get(name)
        .map(|value| value.as_bytes().iter().copied().map(char::from).collect())
        .unwrap_or_default()
}

/// True for the characters that Python's `str.isspace` takes, as far as Latin-1 reaches (a header holds no other).
fn is_python_space(character: char) -> bool {
    matches!(
        character,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | '\u{1c}'..='\u{1f}' | ' ' | '\u{85}' | '\u{a0}'
    ) || (!character.is_ascii() && character.is_whitespace())
}

/// True when the request carries `Authorization: Bearer ...`: the first seven characters, in any case, as web-serve.py compares them.
pub(crate) fn is_bearer(headers: &HeaderMap) -> bool {
    header_text(headers, AUTHORIZATION)
        .get(..7)
        .is_some_and(|start| start.eq_ignore_ascii_case("bearer "))
}

/// `text.strip()` of Python.
pub(crate) fn python_strip(text: &str) -> &str {
    text.trim_matches(is_python_space)
}

/// `text.lower()` of Python.
pub(crate) fn python_lower(text: &str) -> String {
    text.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::header::{HOST, HeaderValue};

    #[test]
    fn the_first_header_is_read_as_latin_1() {
        let mut headers = HeaderMap::new();
        assert_eq!(header_text(&headers, HOST), "");
        headers.append(HOST, HeaderValue::from_bytes(b"caf\xe9").unwrap());
        headers.append(HOST, HeaderValue::from_static("second"));
        assert_eq!(header_text(&headers, HOST), "caf\u{e9}");
    }

    #[test]
    fn strip_takes_what_python_takes() {
        assert_eq!(python_strip("\u{1c}\u{a0} a b\t\u{85}"), "a b");
        assert_eq!(python_strip("\u{1b}a"), "\u{1b}a");
        assert_eq!(python_lower("HOMEBOX.Local"), "homebox.local");
    }
}
