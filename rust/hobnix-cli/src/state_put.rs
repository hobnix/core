//! `hobnix state-put` (hidden, not an `hs` command): restore one file into the state folder of a service (#1450). Called by
//! `scripts/lib/state-put.sh`, with the exit codes of `scripts/lib/state_put.py`.

use std::path::Path;

use hobnix_core::system::state_put;
use hobnix_core::{EXIT_OK, Error};

use crate::output;

/// `same`: the file differs or is missing.
const EXIT_DIFFERS: u8 = 1;
/// A problem, with its reason on stderr.
const EXIT_PROBLEM: u8 = 2;

pub(crate) fn run(args: &[String]) -> hobnix_core::Result<u8> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (rel, done) = match words.as_slice() {
        // answers only in a hobnix that knows the command: the shell runs the old code otherwise
        ["probe"] => return Ok(EXIT_OK),
        ["same", source, top, rel] => {
            let same = state_put::same(Path::new(source), Path::new(top), rel);
            (
                rel,
                same.map(|same| if same { EXIT_OK } else { EXIT_DIFFERS }),
            )
        }
        ["put", source, top, rel, stamp] => {
            let put = state_put::put(Path::new(source), Path::new(top), rel, stamp);
            (rel, put.map(|()| EXIT_OK))
        }
        _ => {
            return Err(Error::refused(
                "usage: hobnix state-put same <src> <top> <rel> | put <src> <top> <rel> <stamp>",
            ));
        }
    };
    Ok(done.unwrap_or_else(|error| {
        let written = output::error_line(format_args!("hobnix state-put: {rel}: {error}"));
        output::exit_with(written, EXIT_PROBLEM)
    }))
}
