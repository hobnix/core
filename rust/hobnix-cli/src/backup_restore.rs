//! `hobnix backup-restore check|apply`: the checks and the restic call of `hs backup restore <snapshot|latest> <path>` (#1443).
//!
//! `check --snapshot <s> --tag <t> --target <dir> --path <p> --state-dir <dir> --ext-pub <dir> --ext-priv <dir>` only reads and prints
//! `ok` or `refused<TAB>code<TAB>detail`. `apply --repo <dir> --password-file <file> --snapshot <s> --tag <t> --target <dir> --path <p>`
//! runs `restic restore` and prints `restored<TAB>yes|no`; what restic writes goes to standard error while it runs.
//!
//! `datasets --repo <dir> --password-file <file> --snapshot <s> --tag <t> --path <p> --bulk <dir> --bulk-type-file <file>` only reads and
//! prints the plan of the share datasets a restore in place creates first: `none`, or `create<TAB>dataset` and `skip<TAB>folder` lines. It ends
//! with 1 when it cannot answer like the old Bash code (the caller then runs that code).
//!
//! Exit codes of `apply`, which scripts/backup.sh reads: 0 done; 1 failed after restic started (the caller never runs its own call then);
//! 3 refused before restic started; 101 a line could not be written. `check` ends with 1 on any failure, with 0 after its line.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_restore::{self, DatasetRequest, RestoreCheck, RestoreRequest};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use std::cell::Cell;
use std::path::PathBuf;

const USAGE: &str = "usage: hobnix backup-restore check --snapshot <s> --tag <t> --target <dir> --path <p> --state-dir <dir> --ext-pub <dir> --ext-priv <dir> | apply --repo <dir> --password-file <file> --snapshot <s> --tag <t> --target <dir> --path <p> | datasets --repo <dir> --password-file <file> --snapshot <s> --tag <t> --path <p> --bulk <dir> --bulk-type-file <file>";
/// Refused before restic started.
const EXIT_NOT_RUN: u8 = 3;
/// Failed after restic started.
const EXIT_FAILED: u8 = 1;

const CHECK_OPTIONS: [&str; 7] = [
    "--snapshot",
    "--tag",
    "--target",
    "--path",
    "--state-dir",
    "--ext-pub",
    "--ext-priv",
];
const APPLY_OPTIONS: [&str; 6] = [
    "--repo",
    "--password-file",
    "--snapshot",
    "--tag",
    "--target",
    "--path",
];

/// The values of the options in `allowed`, in that order, each given once and none missing.
fn parse(rest: &[String], allowed: &[&str]) -> Option<Vec<String>> {
    let mut values: Vec<Option<String>> = vec![None; allowed.len()];
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let value = words.next()?;
        let slot = values.get_mut(allowed.iter().position(|name| name == word)?)?;
        if slot.replace(value.clone()).is_some() {
            return None;
        }
    }
    values.into_iter().collect()
}

const DATASETS_OPTIONS: [&str; 7] = [
    "--repo",
    "--password-file",
    "--snapshot",
    "--tag",
    "--path",
    "--bulk",
    "--bulk-type-file",
];

fn datasets(rest: &[String], config: &Config) -> Result<u8> {
    let values = parse(rest, &DATASETS_OPTIONS).ok_or_else(|| Error::refused(USAGE))?;
    let [
        repo,
        password_file,
        snapshot,
        tag,
        path,
        bulk,
        bulk_type_file,
    ] = values.as_slice()
    else {
        return Err(Error::refused(USAGE));
    };
    let steps = backup_restore::dataset_plan(
        &Host::from_config(config),
        &DatasetRequest {
            repository: &PathBuf::from(repo),
            password_file: &PathBuf::from(password_file),
            snapshot,
            tag,
            path,
            bulk,
            bulk_type_file: &PathBuf::from(bulk_type_file),
        },
    )?;
    for line in backup_restore::dataset_lines(steps.as_deref()) {
        if output::line(line).is_err() {
            return Ok(EXIT_OUTPUT_LOST);
        }
    }
    Ok(EXIT_OK)
}

fn check(rest: &[String]) -> Result<u8> {
    let values = parse(rest, &CHECK_OPTIONS).ok_or_else(|| Error::refused(USAGE))?;
    let [snapshot, tag, target, path, state_dir, ext_pub, ext_priv] = values.as_slice() else {
        return Err(Error::refused(USAGE));
    };
    let verdict = backup_restore::check(&RestoreCheck {
        snapshot,
        tag,
        target: &PathBuf::from(target),
        path,
        state_dir: &PathBuf::from(state_dir),
        ext_pub: &PathBuf::from(ext_pub),
        ext_priv: &PathBuf::from(ext_priv),
    });
    if output::line(backup_restore::verdict_line(&verdict)).is_err() {
        return Ok(EXIT_OUTPUT_LOST);
    }
    Ok(EXIT_OK)
}

fn apply(rest: &[String], config: &Config) -> u8 {
    let Some(values) = parse(rest, &APPLY_OPTIONS) else {
        return refused(&Error::refused(USAGE));
    };
    let [repo, password_file, snapshot, tag, target, path] = values.as_slice() else {
        return refused(&Error::refused(USAGE));
    };
    let lost = Cell::new(false);
    let result = backup_restore::apply(
        &Host::from_config(config),
        &RestoreRequest {
            repository: &PathBuf::from(repo),
            password_file: &PathBuf::from(password_file),
            snapshot,
            tag,
            target: &PathBuf::from(target),
            path,
        },
        &mut |line| lost.set(lost.get() | output::error_line(line).is_err()),
    );
    match result {
        _ if lost.get() => EXIT_OUTPUT_LOST,
        Ok(found) => {
            let said = output::line(format_args!(
                "restored\t{}",
                if found { "yes" } else { "no" }
            ));
            output::exit_with(said, EXIT_OK)
        }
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

/// `hobnix backup-restore check|apply|datasets ...`.
pub(crate) fn run(rest: &[String], config: &Config) -> Result<u8> {
    match rest.split_first() {
        Some((word, options)) if word == "check" => check(options),
        Some((word, options)) if word == "apply" => Ok(apply(options, config)),
        Some((word, options)) if word == "datasets" => datasets(options, config),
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
            "--repo /r --password-file /p --snapshot latest --tag shares --target /t",
            "--repo /r --password-file /p --snapshot latest --tag shares --target /t --path /a --bogus 1",
            "--repo /r --repo /s --password-file /p --snapshot latest --tag shares --target /t --path /a",
            "--repo /r --password-file /p --snapshot latest --tag shares --target /t --path",
        ] {
            assert_eq!(apply(&words(line), &config), EXIT_NOT_RUN, "{line}");
        }
    }

    #[test]
    fn a_bad_line_of_datasets_is_refused() {
        let config = Config::from_env();
        for line in [
            "",
            "--repo /r --password-file /p --snapshot latest --tag shares --path /a --bulk /b",
            "--repo /r --password-file /p --snapshot latest --tag shares --path /a --bulk /b --bulk-type-file /t --bogus 1",
            "--repo /r --repo /s --password-file /p --snapshot latest --tag shares --path /a --bulk /b --bulk-type-file /t",
        ] {
            assert!(
                matches!(datasets(&words(line), &config), Err(Error::Refused(_))),
                "{line}"
            );
        }
    }

    #[test]
    fn a_bad_line_of_check_is_refused() {
        for line in [
            "",
            "--snapshot latest",
            "--snapshot latest --snapshot latest --tag a --target /t --path /a --state-dir /s --ext-pub /p --ext-priv /q",
            "--snapshot",
        ] {
            assert!(
                matches!(check(&words(line)), Err(Error::Refused(_))),
                "{line}"
            );
        }
    }
}
