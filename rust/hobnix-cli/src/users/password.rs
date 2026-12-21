//! The password of `hobnix users start <name> password` on standard input: one line, as `IFS= read -r` of scripts/user-change.sh reads it.

use hobnix_core::Secret;
use std::io::Read;

/// The longest password, as long as a job may hold (`runner::credentials`).
const LIMIT: usize = 4096;

/// Why there is no password; the words of the refusal.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Missing {
    /// No line, or an empty one: the script's own refusal.
    Empty,
    /// A line longer than a job can hold.
    TooLong,
    /// Bytes that are not text.
    NotText,
}

impl Missing {
    pub(super) fn reason(&self) -> &'static str {
        match self {
            Missing::Empty => "no password on standard input",
            Missing::TooLong => "the password on standard input is too long",
            Missing::NotText => "the password on standard input is not text",
        }
    }
}

/// The first line of `input`. A line the end of the input cuts off counts as none, as `IFS= read -r pass || pass=""` has it.
pub(super) fn read_line(input: impl Read) -> Result<Secret, Missing> {
    let mut bytes = Vec::new();
    // one more than the limit tells a line that is too long from one that fits
    let mut limited = input.take(u64::try_from(LIMIT).unwrap_or(0).saturating_add(2));
    let read = limited.read_to_end(&mut bytes);
    let Some(end) = bytes.iter().position(|byte| *byte == b'\n') else {
        // no line end: nothing was read, the input failed, or the line is cut off or too long
        return Err(if read.is_ok() && bytes.len() > LIMIT {
            Missing::TooLong
        } else {
            Missing::Empty
        });
    };
    let line = bytes.get(..end).unwrap_or_default();
    if line.is_empty() {
        return Err(Missing::Empty);
    }
    if line.len() > LIMIT {
        return Err(Missing::TooLong);
    }
    let text = std::str::from_utf8(line).map_err(|_error| Missing::NotText)?;
    Ok(Secret::new(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &[u8]) -> Result<String, Missing> {
        read_line(text).map(|secret| secret.expose().to_string())
    }

    #[test]
    fn the_first_line_is_the_password_and_the_rest_is_not_read() {
        assert_eq!(read(b"pw one\nmore\n"), Ok("pw one".to_string()));
        assert_eq!(read(b"  \\x  \n"), Ok("  \\x  ".to_string()));
    }

    #[test]
    fn no_line_end_empty_line_or_no_input_is_no_password() {
        assert_eq!(read(b"pw"), Err(Missing::Empty));
        assert_eq!(read(b"\npw\n"), Err(Missing::Empty));
        assert_eq!(read(b""), Err(Missing::Empty));
    }

    #[test]
    fn an_absurd_line_and_bytes_that_are_not_text_are_refused_not_kept() {
        let long = vec![b'a'; 1 << 20];
        assert_eq!(read(&long), Err(Missing::TooLong));
        let mut at_limit = vec![b'a'; LIMIT];
        at_limit.push(b'\n');
        assert!(read(&at_limit).is_ok());
        let mut over = vec![b'a'; LIMIT + 1];
        over.push(b'\n');
        assert_eq!(read(&over), Err(Missing::TooLong));
        assert_eq!(read(b"\xff\xfe\n"), Err(Missing::NotText));
    }
}
