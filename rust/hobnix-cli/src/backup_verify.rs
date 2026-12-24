//! `hobnix backup-verify run --repo <dir> --password-file <file>`: the check of `hs backup verify` (#1443). It runs
//! `restic check --read-data-subset=10%` and passes restic's text to standard error while it runs. It only reads.
//!
//! Exit codes, which scripts/backup.sh reads: 0 restic ended well; 1 restic failed or was not found (final: the caller never runs its own
//! check after it); 3 refused before restic was called (bad arguments, not a repository); 101 a line could not be written.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_verify::{self, VerifyRequest};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use std::cell::Cell;
use std::path::PathBuf;

const USAGE: &str = "usage: hobnix backup-verify run --repo <dir> --password-file <file>";
/// Refused before restic was called.
const EXIT_NOT_RUN: u8 = 3;
/// Restic failed.
const EXIT_FAILED: u8 = 1;

/// `--repo` and `--password-file`, each given once, nothing else.
fn parse(rest: &[String]) -> Option<(PathBuf, PathBuf)> {
    let (mut repo, mut password_file) = (None, None);
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let value = PathBuf::from(words.next()?);
        let slot = match word.as_str() {
            "--repo" => &mut repo,
            "--password-file" => &mut password_file,
            _ => return None,
        };
        if slot.replace(value).is_some() {
            return None;
        }
    }
    Some((repo?, password_file?))
}

fn refused(error: &Error) -> u8 {
    let said = output::error_line(format_args!("hobnix: {error}"));
    output::exit_with(said, EXIT_NOT_RUN)
}

fn check(rest: &[String], config: &Config) -> u8 {
    let Some((repo, password_file)) = parse(rest) else {
        return refused(&Error::refused(USAGE));
    };
    let lost = Cell::new(false);
    let result = backup_verify::run(
        &Host::from_config(config),
        &VerifyRequest {
            repository: &repo,
            password_file: &password_file,
        },
        &mut |line| lost.set(lost.get() | output::error_line(line).is_err()),
    );
    match result {
        _ if lost.get() => EXIT_OUTPUT_LOST,
        Ok(()) => EXIT_OK,
        Err(error @ Error::Refused(_)) => refused(&error),
        Err(error) => {
            let said = output::error_line(format_args!("hobnix: {error}"));
            output::exit_with(said, EXIT_FAILED)
        }
    }
}

/// `hobnix backup-verify run ...`.
pub(crate) fn run(rest: &[String], config: &Config) -> Result<u8> {
    match rest.split_first() {
        Some((word, options)) if word == "run" => Ok(check(options, config)),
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
    fn a_bad_line_is_not_run() {
        let config = Config::from_env();
        for line in [
            "",
            "--repo /r",
            "--password-file /p",
            "--repo /r --repo /s --password-file /p",
            "--repo /r --password-file /p --bogus 1",
            "--repo /r --password-file",
        ] {
            assert_eq!(check(&words(line), &config), EXIT_NOT_RUN, "{line}");
        }
    }
}
