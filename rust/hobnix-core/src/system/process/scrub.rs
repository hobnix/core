//! The error output of a program that was given secrets, reduced to what is safe to show (ADR 0036 SA6, the "secret on the input and a
//! kept error output" mode). First every secret of the call is taken out of the text, in every shape a program is likely to print it, then
//! the text is reduced like `chan_scrub_reason` of scripts/lib/channels.sh does: the first line, addresses and long tokens hidden, 100
//! characters at most. What is left is a hint for a person (`Could not resolve host`), never a value.

use crate::Secret;
use regex::Regex;
use std::collections::BTreeSet;

/// Values shorter than this are not masked: they cannot be a secret, and masking `no` or `25` would make every message unreadable.
const SHORTEST_MASKED: usize = 4;
/// What takes the place of a masked value.
const MASK: &str = "<masked>";
/// How many characters of the first line are kept.
const LINE_LIMIT: usize = 100;
/// What is shown when there is nothing to show.
const NOTHING: &str = "-";

/// The reason a person may see for the error output `raw` of a program that was given `secrets`.
pub(super) fn reason(raw: &[u8], secrets: &[Secret]) -> String {
    let text = String::from_utf8_lossy(raw);
    let shapes = shapes_of(secrets);
    let masked = mask(&text, &shapes);
    if hides_a_secret_across_lines(&masked, &shapes) {
        return NOTHING.to_string();
    }
    reduced(&masked)
}

/// Every text that stands for a secret: the value, its percent-encoded form, its base64 forms and the parts of an address.
fn shapes_of(secrets: &[Secret]) -> Vec<String> {
    let mut shapes = BTreeSet::new();
    for secret in secrets {
        let value = secret.expose();
        if value.chars().count() < SHORTEST_MASKED {
            continue;
        }
        shapes.insert(value.to_string());
        for piece in address_pieces(value) {
            shapes.insert(piece);
        }
    }
    let mut with_forms = BTreeSet::new();
    for shape in &shapes {
        with_forms.insert(percent_encoded(shape));
        with_forms.extend(base64_forms(shape.as_bytes()));
    }
    shapes.extend(with_forms);
    let mut shapes: Vec<String> = shapes
        .into_iter()
        .filter(|shape| shape.chars().count() >= SHORTEST_MASKED)
        .collect();
    // the longest first: a part of a value must not hide the rest of it from the whole
    shapes.sort_by_key(|shape| std::cmp::Reverse(shape.len()));
    shapes
}

/// The parts of `scheme://user:password@host:port/path?query`: the user information, the host, every segment of the path and every value of
/// the query. Nothing for a text that is no address.
fn address_pieces(value: &str) -> Vec<String> {
    let Some((_, rest)) = value.split_once("://") else {
        return Vec::new();
    };
    let (authority, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let (info, host) = authority.rsplit_once('@').unwrap_or(("", authority));
    let mut pieces: Vec<String> = Vec::new();
    pieces.extend(info.split(':').map(str::to_string));
    pieces.push(host.split(':').next().unwrap_or_default().to_string());
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    pieces.extend(path.split('/').map(str::to_string));
    pieces.extend(query.split(['&', ';']).map(|pair| {
        pair.split_once('=')
            .map_or(pair, |(_, found)| found)
            .to_string()
    }));
    pieces.retain(|piece| !piece.is_empty());
    pieces
}

/// `%XX` for every byte that is not an unreserved character (RFC 3986), in capitals.
fn percent_encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.extend(['%', hex_digit(byte >> 4), hex_digit(byte & 0x0f)]);
        }
    }
    out
}

/// One hexadecimal digit in capitals.
fn hex_digit(value: u8) -> char {
    char::from_digit(u32::from(value), 16).map_or('0', |digit| digit.to_ascii_uppercase())
}

/// The base64 text of `bytes` as it can show inside a longer base64 text: at the three alignments, the standard and the URL alphabet,
/// without the characters that depend on what is before or after.
fn base64_forms(bytes: &[u8]) -> Vec<String> {
    let mut forms = Vec::new();
    for lead in 0..3usize {
        let mut padded = vec![0u8; lead];
        padded.extend_from_slice(bytes);
        let encoded = base64(&padded);
        // the characters that hold the lead bytes: 2 for one byte, 3 for two
        let skip = match lead {
            0 => 0,
            1 => 2,
            _ => 3,
        };
        let characters: Vec<char> = encoded.chars().collect();
        // the last group may be partial: drop its characters so that only whole groups of the value stay
        let end = characters
            .len()
            .saturating_sub(match (lead + bytes.len()) % 3 {
                0 => 0,
                1 => 2,
                _ => 1,
            });
        let middle: String = characters
            .get(skip..end.max(skip))
            .unwrap_or_default()
            .iter()
            .collect();
        forms.push(middle.clone());
        forms.push(middle.replace('+', "-").replace('/', "_"));
    }
    forms
}

/// Standard base64 without padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let [first, second, third] = [
            chunk.first().copied().unwrap_or(0),
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let group = (u32::from(first) << 16) | (u32::from(second) << 8) | u32::from(third);
        let characters = chunk.len() + 1;
        for index in 0..characters {
            let sixbits = usize::try_from((group >> (18 - 6 * index)) & 0x3f).unwrap_or(0);
            out.push(char::from(ALPHABET.get(sixbits).copied().unwrap_or(b'=')));
        }
    }
    out
}

/// `text` with every shape replaced by [`MASK`].
fn mask(text: &str, shapes: &[String]) -> String {
    let mut masked = text.to_string();
    for shape in shapes {
        masked = masked.replace(shape.as_str(), MASK);
    }
    masked
}

/// Whether a secret is still in the text when its line breaks and blanks are taken out: a program that prints a value in two lines.
fn hides_a_secret_across_lines(masked: &str, shapes: &[String]) -> bool {
    let squeezed: String = masked
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    shapes.iter().any(|shape| {
        let squeezed_shape: String = shape
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        !squeezed_shape.is_empty() && squeezed.contains(&squeezed_shape)
    })
}

/// `chan_scrub_reason`: one short line without an address or a long token.
pub(crate) fn reduced(masked: &str) -> String {
    let first = masked.lines().next().unwrap_or_default();
    let line: String = first
        .chars()
        .map(|character| {
            if matches!(character, '\t' | '\r') {
                ' '
            } else {
                character
            }
        })
        .collect();
    let address = Regex::new("[^ ]*://[^ ]*");
    let token = Regex::new("[A-Za-z0-9_./=+-]{24,}");
    let line = address.map_or_else(
        |_| line.clone(),
        |pattern| pattern.replace_all(&line, "<address>").into_owned(),
    );
    let line = token.map_or_else(
        |_| line.clone(),
        |pattern| pattern.replace_all(&line, "...").into_owned(),
    );
    let line: String = line.chars().take(LINE_LIMIT).collect();
    if line.is_empty() {
        NOTHING.to_string()
    } else {
        line
    }
}

#[cfg(test)]
mod tests;
