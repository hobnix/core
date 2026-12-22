//! `hobnix backup-prune plan|apply`: the changing part of `hs backup prune` (#1443).
//!
//! `plan --repo <dir>` only reads and prints `tmp_files<TAB>count`. `apply --repo <dir> --password-file <file> --restic-running yes|no`
//! deletes the leftover temporary files, clears stale locks and runs `restic forget --prune`. Standard output has machine lines only
//! (`tmp_deleted`, `tmp_failed`, `unlock_all`, `forget`, tab separated); what restic writes goes to standard error while it runs.
//!
//! Exit codes of `apply`, which scripts/backup.sh reads: 0 done; 1 failed after something may have changed (the caller never runs its
//! own code then); 3 refused before any change (bad arguments, not a repository); 101 a line could not be written. `plan` ends with 1 on
//! any failure.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_prune::{self, PruneRequest};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use std::cell::Cell;
use std::path::PathBuf;

const USAGE: &str = "usage: hobnix backup-prune plan --repo <dir> | apply --repo <dir> --password-file <file> --restic-running yes|no";
/// Refused before any change.
const EXIT_NOT_RUN: u8 = 3;
/// Failed after something may have changed.
const EXIT_FAILED: u8 = 1;

/// The options, each given once.
#[derive(Default)]
struct Options {
    repo: Option<PathBuf>,
    password_file: Option<PathBuf>,
    restic_running: Option<bool>,
}

fn parse(rest: &[String], allowed: &[&str]) -> Option<Options> {
    let mut options = Options::default();
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let value = words.next()?;
        if !allowed.contains(&word.as_str()) {
            return None;
        }
        let fresh = match word.as_str() {
            "--repo" => options.repo.replace(PathBuf::from(value)).is_none(),
            "--password-file" => options
                .password_file
                .replace(PathBuf::from(value))
                .is_none(),
            "--restic-running" => {
                let running = match value.as_str() {
                    "yes" => true,
                    "no" => false,
                    _ => return None,
                };
                options.restic_running.replace(running).is_none()
            }
            _ => false,
        };
        if !fresh {
            return None;
        }
    }
    Some(options)
}

fn plan(rest: &[String]) -> Result<u8> {
    let options = parse(rest, &["--repo"]).ok_or_else(|| Error::refused(USAGE))?;
    let repo = options.repo.ok_or_else(|| Error::refused(USAGE))?;
    for line in backup_prune::plan_lines(&repo)? {
        if output::line(line).is_err() {
            return Ok(EXIT_OUTPUT_LOST);
        }
    }
    Ok(EXIT_OK)
}

fn apply(rest: &[String], config: &Config) -> u8 {
    let parsed = parse(rest, &["--repo", "--password-file", "--restic-running"]);
    let (Some(repo), Some(password_file), Some(restic_running)) = parsed
        .map(|options| (options.repo, options.password_file, options.restic_running))
        .unwrap_or_default()
    else {
        return refused(&Error::refused(USAGE));
    };
    let lost = Cell::new(false);
    let result = backup_prune::apply(
        &Host::from_config(config),
        &PruneRequest {
            repository: &repo,
            password_file: &password_file,
            restic_running,
        },
        &mut |line| lost.set(lost.get() | output::line(line).is_err()),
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

fn refused(error: &Error) -> u8 {
    let said = output::error_line(format_args!("hobnix: {error}"));
    output::exit_with(said, EXIT_NOT_RUN)
}

/// `hobnix backup-prune plan|apply ...`.
pub(crate) fn run(rest: &[String], config: &Config) -> Result<u8> {
    match rest.split_first() {
        Some((word, options)) if word == "plan" => plan(options),
        Some((word, options)) if word == "apply" => Ok(apply(options, config)),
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
    fn a_bad_line_of_apply_is_not_run() {
        let config = Config::from_env();
        for line in [
            "",
            "--repo /r",
            "--repo /r --password-file /p",
            "--repo /r --password-file /p --restic-running maybe",
            "--repo /r --repo /s --password-file /p --restic-running no",
            "--repo /r --password-file /p --restic-running no --bogus 1",
            "--repo /r --password-file /p --restic-running",
        ] {
            assert_eq!(apply(&words(line), &config), EXIT_NOT_RUN, "{line}");
        }
    }

    #[test]
    fn a_bad_line_of_plan_is_refused() {
        for line in ["", "--password-file /p", "--repo /r --repo /s", "--repo"] {
            assert!(
                matches!(plan(&words(line)), Err(Error::Refused(_))),
                "{line}"
            );
        }
    }
}
