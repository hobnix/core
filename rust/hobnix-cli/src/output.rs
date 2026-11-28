//! Writing to the terminal: a command's answer, and the lines that are not an answer (the version, the probe word, usage lines,
//! errors and the debug line).
//!
//! Rust ignores SIGPIPE, so a closed pipe is a write error. A line (not an answer) that cannot be written ends the program with the
//! exit code of a panic, which is what `println!` and `eprintln!` did here: a caller that lost the line must not see a success or a
//! refusal.

use hobnix_core::{Error, Result};
use std::fmt::Display;
use std::io::{self, Write};

/// The exit code of a panicking Rust program.
pub(crate) const EXIT_OUTPUT_LOST: u8 = 101;

/// Writes one line to standard error.
pub(crate) fn error_line(line: impl Display) -> io::Result<()> {
    writeln!(io::stderr().lock(), "{line}")
}

/// Writes one line to standard output. When that fails, a line on standard error says why; when that line is lost too, its error is
/// the one returned.
pub(crate) fn line(line: impl Display) -> io::Result<()> {
    writeln!(io::stdout().lock(), "{line}").or_else(|reason| {
        error_line(format_args!("failed printing to stdout: {reason}"))?;
        Err(reason)
    })
}

/// Writes the whole answer of a command to standard output.
pub(crate) fn answer(text: &str) -> Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        // the line a caller reads is fixed, and hobnix_core::Error holds only text: the system's reason has no place to go
        .map_err(|_no_place_for_the_cause| Error::Failed("cannot write the answer".into()))
}

/// The exit code of a command that ends with this write: `code` when the line was written.
pub(crate) fn exit_with(written: io::Result<()>, code: u8) -> u8 {
    written.map_or(EXIT_OUTPUT_LOST, |()| code)
}
