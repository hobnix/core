//! `hobnix backup-read shares|overview`: the read modes `--shares` and `--overview` of scripts/backup.sh (#1443).
//!
//! The lines are the contract of `hs sys backup shares|overview`. Everything backup.sh resolves (the tier roots, the setting of new
//! shares, the DC name, `$BULK`, `$FAST`) comes as an option: this file reads no environment.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_read::{self, BULK_TYPE_FILE, NewShares, ReadSettings};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use std::path::PathBuf;

const USAGE: &str = "usage: hobnix backup-read shares --state-dir <dir> --new-shares on|off --dc <name> [--root <dir>]... | overview --state-dir <dir> --new-shares on|off --bulk <dir> --fast <dir> [--root <dir>]...";

fn refused() -> Error {
    Error::refused(USAGE.to_string())
}

/// The options of both words.
#[derive(Default)]
struct Options {
    state_dir: Option<PathBuf>,
    new_shares: Option<NewShares>,
    dc: Option<String>,
    bulk: Option<PathBuf>,
    fast: Option<PathBuf>,
    roots: Vec<PathBuf>,
}

/// Sets `slot` once: a second time is a duplicate.
fn once<T>(slot: &mut Option<T>, value: T) -> Result<()> {
    if slot.replace(value).is_some() {
        return Err(refused());
    }
    Ok(())
}

fn parse(rest: &[String], allowed: &[&str]) -> Result<Options> {
    let mut options = Options::default();
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let value = words.next().ok_or_else(refused)?;
        if !allowed.contains(&word.as_str()) {
            return Err(refused());
        }
        match word.as_str() {
            "--state-dir" => once(&mut options.state_dir, PathBuf::from(value))?,
            "--new-shares" => once(&mut options.new_shares, NewShares::parse(value)?)?,
            "--dc" => once(&mut options.dc, value.clone())?,
            "--bulk" => once(&mut options.bulk, PathBuf::from(value))?,
            "--fast" => once(&mut options.fast, PathBuf::from(value))?,
            "--root" => options.roots.push(PathBuf::from(value)),
            _ => return Err(refused()),
        }
    }
    Ok(options)
}

/// The settings; `bulk` and `fast` stay empty for `shares`, which does not use them.
fn settings(options: &mut Options, with_pools: bool) -> Result<ReadSettings> {
    let (bulk, fast) = if with_pools {
        (
            options.bulk.take().ok_or_else(refused)?,
            options.fast.take().ok_or_else(refused)?,
        )
    } else {
        (PathBuf::new(), PathBuf::new())
    };
    Ok(ReadSettings {
        state_dir: options.state_dir.take().ok_or_else(refused)?,
        roots: std::mem::take(&mut options.roots),
        new_shares: options.new_shares.ok_or_else(refused)?,
        bulk,
        fast,
        bulk_type_file: PathBuf::from(BULK_TYPE_FILE),
    })
}

/// Prints the lines; the exit code of a lost line is the one of a lost output.
fn print_lines(lines: &[String]) -> u8 {
    for line in lines {
        if output::line(line).is_err() {
            return EXIT_OUTPUT_LOST;
        }
    }
    EXIT_OK
}

/// `hobnix backup-read shares|overview ...`.
pub(crate) fn run(rest: &[String], config: &Config) -> Result<u8> {
    let (word, options) = rest.split_first().ok_or_else(refused)?;
    match word.as_str() {
        "shares" => {
            let mut options = parse(options, &["--state-dir", "--new-shares", "--dc", "--root"])?;
            let dc = options.dc.take().ok_or_else(refused)?;
            let read = settings(&mut options, false)?;
            Ok(print_lines(&backup_read::share_lines(&read, &dc)?))
        }
        "overview" => {
            let allowed = ["--state-dir", "--new-shares", "--bulk", "--fast", "--root"];
            let mut options = parse(options, &allowed)?;
            let read = settings(&mut options, true)?;
            let rows = backup_read::overview_rows(&Host::from_config(config), &read)?;
            let lines: Vec<String> = rows.iter().map(backup_read::overview_line).collect();
            Ok(print_lines(&lines))
        }
        _ => Err(refused()),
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
            "shares --state-dir /s --new-shares on",
            "shares --state-dir /s --new-shares on --dc x --bogus 1",
            "shares --state-dir /s --state-dir /t --new-shares on --dc x",
            "shares --state-dir /s --new-shares on --dc",
            "shares --state-dir /s --new-shares maybe --dc x",
            "overview --state-dir /s --new-shares on --bulk /b",
            "overview --state-dir /s --new-shares on --bulk /b --fast /f --dc x",
            "other",
            "",
        ] {
            let error = run(&words(line), &config).expect_err(line);
            assert!(matches!(error, Error::Refused(_)), "{line}");
        }
    }
}
