//! The read mode `--state` of scripts/backup.sh (#1443): `key<TAB>value` lines, the contract of `hs sys backup state`. Read only: the
//! off-site address of before 0.7 is moved by backup.sh (`offsite_adopt_old`) before it calls this code; the state of the password
//! comes from secret.sh as an argument.

use super::listing::read_limited;
use crate::Result;
use crate::error::Error;
use crate::system::{Host, Tool};
use regex::Regex;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// The result file of the last backup, in the state folder.
pub const RESULT_FILE: &str = "backup.state";

/// The file with the off-site address, in the state folder.
pub const OFFSITE_FILE: &str = "backup-offsite.repo";

/// The timer of the nightly backup.
pub const TIMER: &str = "hs-backup.timer";

/// The state of the backup password, as `secret_state` of scripts/lib/secret.sh says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassState {
    /// The password can be read.
    Ok,
    /// The vault is closed.
    Locked,
    /// There is no password.
    Missing,
}

impl PassState {
    /// `ok`, `locked` or `missing`.
    ///
    /// # Errors
    /// Refused for any other word.
    pub fn parse(word: &str) -> Result<PassState> {
        match word {
            "ok" => Ok(PassState::Ok),
            "locked" => Ok(PassState::Locked),
            "missing" => Ok(PassState::Missing),
            other => Err(Error::refused(format!(
                "the password state is ok, locked or missing, not {other}"
            ))),
        }
    }
}

/// What `--state` needs, resolved by backup.sh.
#[derive(Debug, Clone)]
pub struct StateSettings {
    /// The state folder: `backup.state` and `backup-offsite.repo` are in it.
    pub state_dir: PathBuf,
    /// The state of the backup password.
    pub pass_state: PassState,
    /// The backup disk (`$DEV`).
    pub device: PathBuf,
    /// Where the backup disk is mounted (`$MNT`).
    pub mount: PathBuf,
    /// Where the snapshots are browsed (`$BROWSE`).
    pub browse: PathBuf,
    /// `HS_BACKUP_NO_MOUNT` was set: the disk counts as present.
    pub no_mount: bool,
}

/// The text of a file; empty when it is not there.
fn text_of(path: &Path) -> Result<String> {
    let bytes = read_limited(path)?.unwrap_or_default();
    if bytes.contains(&0) {
        return Err(Error::failed(format!(
            "{} is not plain text",
            path.display()
        )));
    }
    String::from_utf8(bytes)
        .map_err(|_error| Error::failed(format!("{} is not plain text", path.display())))
}

/// `sed -n "s/^key=//p" | tail -n1`: the last line that starts with `key=` wins, even with an empty value.
fn last_value<'a>(content: &'a str, key: &str) -> &'a str {
    content
        .split('\n')
        .filter_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        .next_back()
        .unwrap_or("")
}

/// The off-site address with the password of a `://user:password@` part hidden, as the sed of backup.sh does it. The lines are split
/// first: `[^/@]` also matches a line end here.
fn masked(content: &str) -> Result<String> {
    let pattern = Regex::new(r"(://[^/@]*):[^/@]*@")
        .map_err(|error| Error::failed(format!("the address pattern is wrong: {error}")))?;
    let lines: Vec<String> = content
        .split('\n')
        .map(|line| pattern.replacen(line, 1, "${1}:***@").into_owned())
        .collect();
    Ok(lines.join("\n").trim_end_matches('\n').to_string())
}

/// `mountpoint -q`.
fn is_mount_point(host: &Host, path: &Path) -> Result<bool> {
    let Some(text) = path.to_str() else {
        return Ok(false);
    };
    let answer = host.storage_probe().ask(Tool::Mountpoint, &["-q", text])?;
    Ok(answer.is_some_and(|answer| answer.is_good))
}

/// A block device, or the disk is mounted; `HS_BACKUP_NO_MOUNT` skips the question. The order is the one of backup.sh.
fn disk_present(host: &Host, settings: &StateSettings) -> Result<bool> {
    Ok(settings.no_mount
        || host.kernel().is_block_device(&settings.device)
        || is_mount_point(host, &settings.mount)?)
}

/// The epoch of the next run of the timer in local time; empty when systemd says nothing. The exit codes are not looked at: backup.sh
/// keeps what the tools print whatever the code.
fn next_run(host: &Host) -> Result<String> {
    let args = ["show", TIMER, "-p", "NextElapseUSecRealtime", "--value"];
    let Some(answer) = host.storage_probe().ask(Tool::Systemctl, &args)? else {
        return Ok(String::new());
    };
    let value = answer.text.trim_end_matches('\n');
    if value.is_empty() {
        return Ok(String::new());
    }
    let epoch = host
        .storage_probe()
        .ask(Tool::Date, &["-d", value, "+%s"])?;
    Ok(epoch.map_or_else(String::new, |epoch| {
        epoch.text.trim_end_matches('\n').to_string()
    }))
}

fn pair(key: &str, value: &str) -> String {
    format!("{key}\t{value}")
}

/// One line for each key, with its last value in `content`.
fn values(content: &str, keys: &[&str], lines: &mut Vec<String>) {
    for key in keys {
        lines.push(pair(key, last_value(content, key)));
    }
}

/// The lines of `--state`, without the line end.
///
/// # Errors
/// Failed when `backup.state` or the off-site address is over `FILE_LIMIT`, not UTF-8, or holds a NUL byte (backup.sh then answers
/// with the Bash code).
pub fn state_lines(host: &Host, settings: &StateSettings) -> Result<Vec<String>> {
    let result = text_of(&settings.state_dir.join(RESULT_FILE))?;
    let offsite = text_of(&settings.state_dir.join(OFFSITE_FILE))?;
    let configured = if settings.pass_state == PassState::Missing {
        "no"
    } else {
        "yes"
    };
    let mut lines = vec![pair("configured", configured)];
    if settings.pass_state == PassState::Locked {
        lines.push(pair("vault", "closed"));
    }
    values(&result, &["last_ok", "last_try"], &mut lines);
    let status = last_value(&result, "status");
    lines.push(pair(
        "status",
        if status.is_empty() { "empty" } else { status },
    ));
    values(&result, &["used_pct", "snapshots", "repo_size"], &mut lines);
    let disk = disk_present(host, settings)?;
    lines.push(pair("disk", if disk { "present" } else { "absent" }));
    let browsing = is_mount_point(host, &settings.browse)?;
    lines.push(pair("browse", if browsing { "on" } else { "off" }));
    lines.push(pair("offsite", &masked(&offsite)?));
    let drill = [
        "offsite_ok",
        "last_drill",
        "drill_ok",
        "drill_ct_ok",
        "drill_ct_name",
    ];
    values(&result, &drill, &mut lines);
    lines.push(pair("next", &next_run(host)?));
    values(
        &result,
        &["used_bytes", "size_bytes", "drill_ct_partial"],
        &mut lines,
    );
    Ok(lines)
}
