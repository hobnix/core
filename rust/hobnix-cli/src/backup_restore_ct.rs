//! `hobnix backup-restore-ct plan|apply`: the data and the restic call of `hs backup restore ct <ct>` (#1443).
//!
//! `plan --repo <dir> --password-file <file> --ct <name>` only reads and prints `snapshot<TAB>id` and `size<TAB>bytes|-`, or `none`.
//! `apply --repo <dir> --password-file <file> --snapshot <id> --target <dir> --root <path> [--path <rel>]...` runs `restic restore` and
//! prints `missing<TAB>path` for each given path that is not there afterwards; what restic writes goes to standard error while it runs.
//!
//! Exit codes of `apply`, which scripts/backup.sh reads: 0 done (missing lines may be printed); 1 failed after restic started (the caller
//! never runs its own call then); 3 refused before restic started; 101 a line could not be written. `plan` ends with 1 on any failure.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_restore_ct::{self, RestoreCtRequest};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use std::cell::Cell;
use std::path::PathBuf;

const USAGE: &str = "usage: hobnix backup-restore-ct plan --repo <dir> --password-file <file> --ct <name> | apply --repo <dir> --password-file <file> --snapshot <id> --target <dir> --root <path> [--path <rel>]...";
/// Refused before restic started.
const EXIT_NOT_RUN: u8 = 3;
/// Failed after restic started.
const EXIT_FAILED: u8 = 1;

/// The values of the single options in `allowed` (in that order, each given once, none missing) and the values of `--path`.
fn parse(rest: &[String], allowed: &[&str]) -> Option<(Vec<String>, Vec<String>)> {
    let mut values: Vec<Option<String>> = vec![None; allowed.len()];
    let mut paths = Vec::new();
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let value = words.next()?;
        if word == "--path" && allowed.contains(&"--root") {
            paths.push(value.clone());
            continue;
        }
        let slot = values.get_mut(allowed.iter().position(|name| name == word)?)?;
        if slot.replace(value.clone()).is_some() {
            return None;
        }
    }
    Some((values.into_iter().collect::<Option<Vec<_>>>()?, paths))
}

fn plan(rest: &[String], config: &Config) -> Result<u8> {
    let (values, paths) =
        parse(rest, &["--repo", "--password-file", "--ct"]).ok_or_else(|| Error::refused(USAGE))?;
    let [repo, password_file, ct] = values.as_slice() else {
        return Err(Error::refused(USAGE));
    };
    if !paths.is_empty() {
        return Err(Error::refused(USAGE));
    }
    let answer = backup_restore_ct::plan(
        &Host::from_config(config),
        &PathBuf::from(repo),
        &PathBuf::from(password_file),
        ct,
    )?;
    for line in backup_restore_ct::plan_lines(answer.as_ref()) {
        if output::line(line).is_err() {
            return Ok(EXIT_OUTPUT_LOST);
        }
    }
    Ok(EXIT_OK)
}

fn apply(rest: &[String], config: &Config) -> u8 {
    let Some((values, paths)) = parse(
        rest,
        &[
            "--repo",
            "--password-file",
            "--snapshot",
            "--target",
            "--root",
        ],
    ) else {
        return refused(&Error::refused(USAGE));
    };
    let [repo, password_file, snapshot, target, root] = values.as_slice() else {
        return refused(&Error::refused(USAGE));
    };
    let lost = Cell::new(false);
    let result = backup_restore_ct::apply(
        &Host::from_config(config),
        &RestoreCtRequest {
            repository: &PathBuf::from(repo),
            password_file: &PathBuf::from(password_file),
            snapshot,
            target: &PathBuf::from(target),
            root,
            paths: &paths,
        },
        &mut |line| lost.set(lost.get() | output::error_line(line).is_err()),
    );
    match result {
        _ if lost.get() => EXIT_OUTPUT_LOST,
        Ok(missing) => {
            let mut said = Ok(());
            for path in missing {
                said = said.and(output::line(format_args!("missing\t{path}")));
            }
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

/// `hobnix backup-restore-ct plan|apply ...`.
pub(crate) fn run(rest: &[String], config: &Config) -> Result<u8> {
    match rest.split_first() {
        Some((word, options)) if word == "plan" => plan(options, config),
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
            "--repo /r --password-file /p --snapshot aaaaaaaa --target /t",
            "--repo /r --password-file /p --snapshot aaaaaaaa --target /t --root /x --bogus 1",
            "--repo /r --repo /s --password-file /p --snapshot aaaaaaaa --target /t --root /x",
            "--repo /r --password-file /p --snapshot aaaaaaaa --target /t --root /x --path",
        ] {
            assert_eq!(apply(&words(line), &config), EXIT_NOT_RUN, "{line}");
        }
    }

    #[test]
    fn the_paths_are_collected_and_a_bad_line_of_plan_is_refused() {
        let given = words(
            "--repo /r --password-file /p --snapshot s --target /t --root /x --path /a --path /b",
        );
        let options = [
            "--repo",
            "--password-file",
            "--snapshot",
            "--target",
            "--root",
        ];
        let (values, paths) = parse(&given, &options).unwrap();
        assert_eq!(values.len(), 5);
        assert_eq!(paths, ["/a", "/b"]);
        let config = Config::from_env();
        for line in [
            "",
            "--repo /r",
            "--repo /r --password-file /p --ct a --path /x",
            "--ct",
        ] {
            assert!(
                matches!(plan(&words(line), &config), Err(Error::Refused(_))),
                "{line}"
            );
        }
    }
}
