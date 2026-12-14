//! Bounded lines: one JSON value and a newline. A reader never holds more than [`MAX_LINE`] + 1 bytes of one line.

use std::fmt;
use std::io::{BufRead, Read};

use serde::Serialize;

use super::MAX_LINE;

/// Why a line could not be read.
#[derive(Debug)]
pub enum LineError {
    /// The line is longer than the limit of the reader (without its newline). The rest of it is not read: the connection is to be closed.
    TooLong,
    /// The connection failed.
    Io(std::io::Error),
}

impl fmt::Display for LineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LineError::TooLong => f.write_str("a line is longer than the protocol allows"),
            LineError::Io(error) => write!(f, "the connection failed: {error}"),
        }
    }
}

impl std::error::Error for LineError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LineError::TooLong => None,
            LineError::Io(error) => Some(error),
        }
    }
}

/// The next line without its newline, at most [`MAX_LINE`] bytes; `None` at the end of the input. A last line without a newline
/// counts as a line.
///
/// # Errors
/// [`LineError::TooLong`] when the line has more than [`MAX_LINE`] bytes, [`LineError::Io`] when reading fails.
pub fn read_line(reader: &mut impl BufRead) -> Result<Option<Vec<u8>>, LineError> {
    read_line_within(reader, MAX_LINE)
}

/// [`read_line`] with the limit `max` (the request line of the web socket is longer than the others).
///
/// # Errors
/// [`LineError::TooLong`] when the line has more than `max` bytes (at most `max` + 1 of them were read), [`LineError::Io`] when
/// reading fails.
pub fn read_line_within(
    reader: &mut impl BufRead,
    max: usize,
) -> Result<Option<Vec<u8>>, LineError> {
    let mut line = Vec::new();
    let limit = u64::try_from(max).map_or(u64::MAX, |max| max.saturating_add(1));
    let read = reader
        .by_ref()
        .take(limit)
        .read_until(b'\n', &mut line)
        .map_err(LineError::Io)?;
    if read == 0 {
        return Ok(None);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
    } else if line.len() > max {
        return Err(LineError::TooLong);
    }
    Ok(Some(line))
}

/// `value` as one line: its JSON and a newline.
///
/// # Errors
/// When `value` cannot be written as JSON (the types of this module always can).
pub fn write_line(value: &impl Serialize) -> Result<Vec<u8>, serde_json::Error> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    Ok(line)
}
