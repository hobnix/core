//! The answer of the server, from the bytes of the whole connection.

use super::{HttpError, MAX_BODY, Response};

fn bad(why: &str) -> HttpError {
    HttpError::BadResponse(why.into())
}

/// Status line, headers (names lower-cased) and body.
pub(super) fn parse_response(raw: &[u8]) -> Result<Response, HttpError> {
    let end = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| bad("no end of headers"))?;
    // `end` is where the four bytes were found: both parts exist
    let (Some(head), Some(rest)) = (raw.get(..end), raw.get(end + 4..)) else {
        return Err(bad("no end of headers"));
    };
    let Ok(head) = std::str::from_utf8(head) else {
        return Err(bad("headers are not text"));
    };
    let mut lines = head.split("\r\n");
    let status = parse_status_line(lines.next().unwrap_or(""))?;
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
        .collect();
    let body = read_body(&headers, rest)?;
    Ok(Response {
        status,
        headers,
        body,
    })
}

/// The status code of `HTTP/1.x <code> <reason>`.
fn parse_status_line(line: &str) -> Result<u16, HttpError> {
    let mut parts = line.splitn(3, ' ');
    if !parts.next().is_some_and(|word| word.starts_with("HTTP/1.")) {
        return Err(bad("not HTTP/1.x"));
    }
    parts
        .next()
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| bad("no status code"))
}

/// The body from `rest`, the bytes after the headers: `chunked`, as long as `Content-Length` says, or all of them. At most
/// [`MAX_BODY`] bytes.
fn read_body(headers: &[(String, String)], rest: &[u8]) -> Result<Vec<u8>, HttpError> {
    let find = |wanted: &str| {
        headers
            .iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, value)| value.as_str())
    };
    let chunked = find("transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"));
    let body = if chunked {
        dechunk(rest)?
    } else if let Some(length) = find("content-length") {
        let Ok(n) = length.parse::<usize>() else {
            return Err(bad("bad content-length"));
        };
        if n > MAX_BODY {
            return Err(bad("body too large"));
        }
        rest.get(..n).ok_or_else(|| bad("body cut off"))?.to_vec()
    } else {
        rest.to_vec()
    };
    if body.len() > MAX_BODY {
        return Err(bad("body too large"));
    }
    Ok(body)
}

/// The number of a chunk's size line (hex, maybe followed by `;extensions`); `None` when the line does not start with one.
fn chunk_size(line: &[u8]) -> Option<usize> {
    let text = std::str::from_utf8(line).ok()?;
    let digits = text.split(';').next().unwrap_or("").trim();
    usize::from_str_radix(digits, 16).ok()
}

fn dechunk(mut bytes: &[u8]) -> Result<Vec<u8>, HttpError> {
    let mut out = Vec::new();
    loop {
        let position = bytes
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(|| bad("chunk size missing"))?;
        let (line, tail) = (bytes.get(..position), bytes.get(position + 2..));
        let n = chunk_size(line.unwrap_or_default()).ok_or_else(|| bad("chunk size"))?;
        bytes = tail.unwrap_or_default();
        if n == 0 {
            return Ok(out);
        }
        // the size comes from the peer: refuse it before any arithmetic with it
        if n > MAX_BODY || out.len().saturating_add(n) > MAX_BODY {
            return Err(bad("body too large"));
        }
        let end = n.checked_add(2).ok_or_else(|| bad("chunk size"))?;
        let (Some(chunk), Some(next)) = (bytes.get(..n), bytes.get(end..)) else {
            return Err(bad("chunk cut off"));
        };
        out.extend_from_slice(chunk);
        bytes = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked_and_length() {
        let chunked = parse_response(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n4\r\n\":1}\r\n0\r\n\r\n",
        )
        .unwrap();
        assert_eq!(chunked.json().unwrap()["a"], 1);
        let by_length =
            parse_response(b"HTTP/1.1 404 No\r\nContent-Length: 2\r\n\r\nxyEXTRA").unwrap();
        assert_eq!(by_length.body, b"xy");
        assert!(matches!(by_length.ok(), Err(HttpError::Status(404, _))));
        assert!(parse_response(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nab").is_err());
        assert!(parse_response(b"garbage").is_err());
    }

    #[test]
    fn unreadable_bytes_and_numbers_are_named() {
        let chunked = |body: &[u8]| {
            let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            raw.extend_from_slice(body);
            raw
        };
        for (raw, want) in [
            (
                b"HTTP/1.1 200 OK\r\nX: \xff\r\n\r\n".to_vec(),
                "bad response: headers are not text",
            ),
            (
                b"HTTP/1.1 200 OK\r\nContent-Length: two\r\n\r\nab".to_vec(),
                "bad response: bad content-length",
            ),
            (chunked(b"zz\r\nab\r\n"), "bad response: chunk size"),
            (chunked(b"\xff\r\nab\r\n"), "bad response: chunk size"),
        ] {
            assert_eq!(parse_response(&raw).unwrap_err().to_string(), want);
        }
        let with_extension = parse_response(&chunked(b"2;a=b\r\nab\r\n0\r\n\r\n")).unwrap();
        assert_eq!(with_extension.body, b"ab");
    }

    #[test]
    fn absurd_chunk_sizes_are_errors_not_panics() {
        for size in [
            "ffffffffffffffff",
            "fffffffffffffffe",
            "10000000000000000",
            "1000001",
        ] {
            let raw = format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{size}\r\nab\r\n0\r\n\r\n"
            );
            assert!(
                matches!(
                    parse_response(raw.as_bytes()),
                    Err(HttpError::BadResponse(_))
                ),
                "chunk size {size}"
            );
        }
        // a chunk that claims more than it carries, and one without its line end
        assert!(dechunk(b"5\r\nab\r\n0\r\n\r\n").is_err());
        assert!(dechunk(b"2\r\nab").is_err());
        assert_eq!(dechunk(b"2\r\nab\r\n0\r\n\r\n").unwrap(), b"ab");
    }
}
