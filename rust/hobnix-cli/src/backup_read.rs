//! `hobnix backup-read shares|overview|state|snapshots|find|stats|rules`: the read modes `--shares`, `--overview`, `--state`, `--snapshots`, `--find` and `--rules` of scripts/backup.sh (#1443), and the data `status` shows about the repository (`stats`: two lines, `snapshots<TAB>count` and `repo_bytes<TAB>bytes`).
//!
//! The lines are the contract of `hs sys backup shares|overview`. Everything backup.sh resolves (the tier roots, the setting of new
//! shares, the DC name, `$BULK`, `$FAST`, the disk and mount paths) comes as an option: this file reads no environment.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_read::{
    self, BULK_TYPE_FILE, NewShares, PassState, ReadSettings, RulesSettings, StateSettings,
};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};
use std::path::PathBuf;

const USAGE: &str = "usage: hobnix backup-read shares --state-dir <dir> --new-shares on|off --dc <name> [--root <dir>]... | overview --state-dir <dir> --new-shares on|off --bulk <dir> --fast <dir> [--root <dir>]... | state --state-dir <dir> --pass-state ok|locked|missing --device <path> --mount <dir> --browse <dir> [--no-mount yes] | snapshots --repo <dir> --password-file <file> --tag <tag> | find --repo <dir> --password-file <file> --word <word> | stats --repo <dir> --password-file <file> | rules --state-dir <dir> --incus-root <dir> --instance <name>";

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
    pass_state: Option<PassState>,
    device: Option<PathBuf>,
    mount: Option<PathBuf>,
    browse: Option<PathBuf>,
    no_mount: Option<bool>,
    repo: Option<PathBuf>,
    password_file: Option<PathBuf>,
    tag: Option<String>,
    word: Option<String>,
    incus_root: Option<PathBuf>,
    instance: Option<String>,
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
            "--pass-state" => once(&mut options.pass_state, PassState::parse(value)?)?,
            "--device" => once(&mut options.device, PathBuf::from(value))?,
            "--mount" => once(&mut options.mount, PathBuf::from(value))?,
            "--browse" => once(&mut options.browse, PathBuf::from(value))?,
            "--no-mount" if value == "yes" => once(&mut options.no_mount, true)?,
            "--repo" => once(&mut options.repo, PathBuf::from(value))?,
            "--password-file" => once(&mut options.password_file, PathBuf::from(value))?,
            "--tag" => once(&mut options.tag, value.clone())?,
            "--word" => once(&mut options.word, value.clone())?,
            "--incus-root" => once(&mut options.incus_root, PathBuf::from(value))?,
            "--instance" => once(&mut options.instance, value.clone())?,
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

/// `state`: every option but `--no-mount` is required.
fn state(rest: &[String], config: &Config) -> Result<u8> {
    let allowed = [
        "--state-dir",
        "--pass-state",
        "--device",
        "--mount",
        "--browse",
        "--no-mount",
    ];
    let mut options = parse(rest, &allowed)?;
    let settings = StateSettings {
        state_dir: options.state_dir.take().ok_or_else(refused)?,
        pass_state: options.pass_state.ok_or_else(refused)?,
        device: options.device.take().ok_or_else(refused)?,
        mount: options.mount.take().ok_or_else(refused)?,
        browse: options.browse.take().ok_or_else(refused)?,
        no_mount: options.no_mount.unwrap_or(false),
    };
    let lines = backup_read::state_lines(&Host::from_config(config), &settings)?;
    Ok(print_lines(&lines))
}

/// `rules`: every option is required.
fn rules(rest: &[String], config: &Config) -> Result<u8> {
    let mut options = parse(rest, &["--state-dir", "--incus-root", "--instance"])?;
    let settings = RulesSettings {
        state_dir: options.state_dir.take().ok_or_else(refused)?,
        incus_root: options.incus_root.take().ok_or_else(refused)?,
        instance: options.instance.take().ok_or_else(refused)?,
    };
    let lines = backup_read::rules_lines(&Host::from_config(config), &settings)?;
    Ok(print_lines(&lines))
}

/// `snapshots`, `find` and `stats`: the repository and the password FILE (never the password) are required, and the tag or the word (not for `stats`).
fn restic_read(word: &str, rest: &[String], config: &Config) -> Result<u8> {
    let key = if word == "snapshots" {
        "--tag"
    } else {
        "--word"
    };
    let allowed = if word == "stats" {
        vec!["--repo", "--password-file"]
    } else {
        vec!["--repo", "--password-file", key]
    };
    let mut options = parse(rest, &allowed)?;
    let repo = options.repo.take().ok_or_else(refused)?;
    let password_file = options.password_file.take().ok_or_else(refused)?;
    let host = Host::from_config(config);
    let lines = if word == "stats" {
        backup_read::repository_lines(&host, &repo, &password_file)?
    } else if word == "snapshots" {
        let tag = options.tag.take().ok_or_else(refused)?;
        backup_read::snapshot_lines(&host, &repo, &password_file, &tag)?
    } else {
        let search = options.word.take().ok_or_else(refused)?;
        backup_read::find_lines(&host, &repo, &password_file, &search)?
    };
    Ok(print_lines(&lines))
}

/// `hobnix backup-read shares|overview|state|snapshots|find|stats|rules ...`.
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
        "state" => state(options, config),
        "rules" => rules(options, config),
        "snapshots" | "find" | "stats" => restic_read(word, options, config),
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
            "state --state-dir /s --pass-state ok --device /d --mount /m",
            "state --state-dir /s --pass-state maybe --device /d --mount /m --browse /b",
            "state --state-dir /s --pass-state ok --device /d --mount /m --browse /b --no-mount no",
            "state --state-dir /s --pass-state ok --device /d --mount /m --browse /b --dc x",
            "state --state-dir /s --pass-state ok --device /d --mount /m --mount /n --browse /b",
            "snapshots --repo /r --password-file /p",
            "snapshots --repo /r --password-file /p --word x",
            "find --repo /r --password-file /p --tag shares",
            "find --repo /r --repo /s --password-file /p --word x",
            "stats --repo /r",
            "rules --state-dir /s --instance web",
            "rules --state-dir /s --incus-root /i --instance web --dc x",
            "stats --repo /r --password-file /p --tag x",
            "other",
            "",
        ] {
            let error = run(&words(line), &config).expect_err(line);
            assert!(matches!(error, Error::Refused(_)), "{line}");
        }
    }
}
