//! `hobnix backup-drill files --repo <dir> --password-file <file> --count <n> --target <folder>`: the file drill of `hs backup drill` (#1443).
//! It picks `n` files of the newest shares backup (the system random source), restores exactly those into the empty folder `target` and
//! prints one line per file: `identical|changed|gone|missing<TAB>path<TAB>size` (`-` for no size). scripts/backup.sh makes and removes the
//! folder, says every sentence and writes the two state lines.
//!
//! Exit codes, which scripts/backup.sh reads: 0 the table was printed (a `missing` row is bad: the caller counts them); 3 nothing was
//! restored and nothing was written (bad arguments, restic's list failed, no random number, not an empty target: the caller runs its old
//! code); 4 the newest backup has no file to try; 5 the restore itself failed (final: the old code never runs after it); 101 a line could
//! not be written. Exit 1 is not used: it is what an older `hobnix` says for a subcommand it does not know, so the caller reads it as not run.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_drill::{self, DrillRequest, DrillRow};
use hobnix_core::pair::{OsRandom, Random};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use std::path::PathBuf;

const USAGE: &str = "usage: hobnix backup-drill files --repo <dir> --password-file <file> --count <n> --target <folder>";
/// Nothing was restored.
const EXIT_NOT_RUN: u8 = 3;
/// The newest backup has no file to try.
const EXIT_NO_FILE: u8 = 4;
/// The restore failed.
const EXIT_RESTORE_FAILED: u8 = 5;
/// The most files one drill takes.
const MAX_COUNT: usize = 100_000;

struct Arguments {
    repository: PathBuf,
    password_file: PathBuf,
    count: usize,
    target: PathBuf,
}

/// The four options, each given once, nothing else; the count is a whole number from 1 to [`MAX_COUNT`].
fn parse(rest: &[String]) -> Option<Arguments> {
    let (mut repository, mut password_file, mut count, mut target) = (None, None, None, None);
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let value = words.next()?;
        let repeated = match word.as_str() {
            "--repo" => repository.replace(PathBuf::from(value)).is_some(),
            "--password-file" => password_file.replace(PathBuf::from(value)).is_some(),
            "--target" => target.replace(PathBuf::from(value)).is_some(),
            "--count" => {
                let number = value.parse::<usize>().ok()?;
                if !(1..=MAX_COUNT).contains(&number) {
                    return None;
                }
                count.replace(number).is_some()
            }
            _ => return None,
        };
        if repeated {
            return None;
        }
    }
    Some(Arguments {
        repository: repository?,
        password_file: password_file?,
        count: count?,
        target: target?,
    })
}

/// A number below `bound` from the system random source, without a bias (numbers from the unfair end of the range are drawn again).
fn random_below(source: &mut dyn Random, bound: usize) -> Option<usize> {
    let bound = u64::try_from(bound).ok().filter(|bound| *bound > 0)?;
    let unfair_from = u64::MAX - (u64::MAX % bound);
    loop {
        let mut bytes = [0u8; 8];
        source.fill(&mut bytes).ok()?;
        let number = u64::from_le_bytes(bytes);
        if number < unfair_from {
            return usize::try_from(number % bound).ok();
        }
    }
}

fn say_not_run(error: &Error) -> u8 {
    let said = output::error_line(format_args!("hobnix: {error}"));
    output::exit_with(said, EXIT_NOT_RUN)
}

fn print_table(rows: &[DrillRow]) -> u8 {
    for row in rows {
        if output::line(format_args!("{}", row.line())).is_err() {
            return EXIT_OUTPUT_LOST;
        }
    }
    EXIT_OK
}

fn drill(arguments: &Arguments, config: &Config) -> Result<u8> {
    let host = Host::from_config(config);
    let request = DrillRequest {
        repository: &arguments.repository,
        password_file: &arguments.password_file,
    };
    let mut source = OsRandom;
    let picked = backup_drill::pick(&host, &request, arguments.count, &mut |bound| {
        random_below(&mut source, bound)
    })?;
    if picked.is_empty() {
        return Ok(EXIT_NO_FILE);
    }
    match backup_drill::restore(&host, &request, &picked, &arguments.target) {
        Ok(()) => {}
        Err(error @ Error::Refused(_)) => return Err(error),
        Err(error) => {
            let said = output::error_line(format_args!("hobnix: {error}"));
            return Ok(output::exit_with(said, EXIT_RESTORE_FAILED));
        }
    }
    Ok(print_table(&backup_drill::compare(
        &arguments.target,
        &picked,
    )))
}

fn files(rest: &[String], config: &Config) -> u8 {
    let Some(arguments) = parse(rest) else {
        return say_not_run(&Error::refused(USAGE));
    };
    // Before restic restores anything every error is one the caller answers with its own code.
    drill(&arguments, config).unwrap_or_else(|error| say_not_run(&error))
}

/// `hobnix backup-drill files ...`.
pub(crate) fn run(rest: &[String], config: &Config) -> Result<u8> {
    match rest.split_first() {
        Some((word, options)) if word == "files" => Ok(files(options, config)),
        _ => Err(Error::refused(USAGE)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn a_good_line_is_read_and_a_bad_one_is_not() {
        let good = "--repo /r --password-file /p --count 5 --target /t";
        let parsed = parse(&words(good)).unwrap();
        assert_eq!((parsed.count, parsed.target), (5, PathBuf::from("/t")));
        for line in [
            "",
            "--repo /r --password-file /p --count 5",
            "--repo /r --password-file /p --count 0 --target /t",
            "--repo /r --password-file /p --count x --target /t",
            "--repo /r --password-file /p --count 100001 --target /t",
            "--repo /r --repo /s --password-file /p --count 5 --target /t",
            "--repo /r --password-file /p --count 5 --target /t --bogus 1",
            "--repo /r --password-file /p --count 5 --target",
        ] {
            assert!(parse(&words(line)).is_none(), "{line}");
        }
    }

    #[test]
    fn the_random_number_is_below_the_bound() {
        let mut source = OsRandom;
        for bound in [1, 2, 3, 1000] {
            for _ in 0..50 {
                assert!(random_below(&mut source, bound).is_some_and(|n| n < bound));
            }
        }
        assert!(random_below(&mut source, 0).is_none());
    }
}
