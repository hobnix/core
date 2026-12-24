//! `hobnix backup-config list`: the read part of `hs backup config` (#1443).
//!
//! `list --repo <dir> --password-file <file> --nixos-dir <dir> --file <name>...` only reads and prints one line per host snapshot:
//! `id<TAB>time<TAB>held`, where `held` is the settings files the snapshot holds (in the order of the `--file` options, `, ` between
//! them, then `vendor/`) or `-`. scripts/backup.sh draws the table and keeps the old code as the way back; it ends with 1 on any failure.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_config;
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use std::path::PathBuf;

const USAGE: &str = "usage: hobnix backup-config list --repo <dir> --password-file <file> --nixos-dir <dir> --file <name>...";

/// The single options in `allowed` (in that order, each given once, none missing) and the values of `--file`.
fn parse(rest: &[String], allowed: &[&str]) -> Option<(Vec<String>, Vec<String>)> {
    let mut values: Vec<Option<String>> = vec![None; allowed.len()];
    let mut files = Vec::new();
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let value = words.next()?;
        if word == "--file" {
            files.push(value.clone());
            continue;
        }
        let slot = values.get_mut(allowed.iter().position(|name| name == word)?)?;
        if slot.replace(value.clone()).is_some() {
            return None;
        }
    }
    Some((values.into_iter().collect::<Option<Vec<_>>>()?, files))
}

fn list(rest: &[String], config: &Config) -> Result<u8> {
    let (values, files) = parse(rest, &["--repo", "--password-file", "--nixos-dir"])
        .ok_or_else(|| Error::refused(USAGE))?;
    let [repo, password_file, nixos_dir] = values.as_slice() else {
        return Err(Error::refused(USAGE));
    };
    let lines = backup_config::list_lines(
        &Host::from_config(config),
        &PathBuf::from(repo),
        &PathBuf::from(password_file),
        nixos_dir,
        &files,
    )?;
    for line in lines {
        if output::line(line).is_err() {
            return Ok(EXIT_OUTPUT_LOST);
        }
    }
    Ok(EXIT_OK)
}

/// `hobnix backup-config list ...`.
pub(crate) fn run(rest: &[String], config: &Config) -> Result<u8> {
    match rest.split_first() {
        Some((word, options)) if word == "list" => list(options, config),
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
    fn a_missing_unknown_or_duplicate_option_is_refused() {
        let config = Config::from_env();
        for line in [
            "",
            "other",
            "list --repo /r --password-file /p",
            "list --repo /r --repo /s --password-file /p --nixos-dir /n",
            "list --repo /r --password-file /p --nixos-dir /n --bogus x",
            "list --repo /r --password-file /p --nixos-dir",
        ] {
            let error = run(&words(line), &config).expect_err(line);
            assert!(matches!(error, Error::Refused(_)), "{line}");
        }
    }
}
