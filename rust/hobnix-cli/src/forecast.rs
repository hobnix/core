//! `hobnix forecast <word> [options]` (hidden, not an `hs` command): the maths of the capacity check for `scripts/lib/capacity.sh`
//! (#1267), with the words, the input and the answer of `scripts/forecast.py`.

use std::io::Read;

use hobnix_core::{EXIT_OK, Error, Result, forecast};

use crate::output;

/// More than a month of hourly readings or the text of one disk.
const INPUT_LIMIT: u64 = 1 << 22;
/// The exit code of the script for a call it does not know.
const EXIT_USAGE: u8 = 2;

pub(crate) fn run(args: &[String]) -> Result<u8> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    // answers only in a hobnix that knows the command: the shell runs the old code otherwise
    if words == ["probe"] {
        return Ok(EXIT_OK);
    }
    let takes_input = !matches!(words.first(), Some(&"cache-age-hours"));
    if !words.first().is_some_and(|word| forecast::knows(word)) {
        let written = output::error_line(
            "usage: hobnix forecast days-to-full|growth-pct-per-day [options] | wear | cache-age-hours <now> <oldest>",
        );
        return Ok(output::exit_with(written, EXIT_USAGE));
    }
    let mut input = Vec::new();
    if takes_input {
        std::io::stdin()
            .lock()
            .take(INPUT_LIMIT)
            .read_to_end(&mut input)
            .map_err(|error| Error::failed("cannot read the input").because(error))?;
    }
    let line = forecast::answer(&words, &String::from_utf8_lossy(&input)).unwrap_or_default();
    Ok(output::exit_with(output::line(line), EXIT_OK))
}
