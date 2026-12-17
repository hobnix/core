//! The checks that read the state files of other commands: the disk self-tests, the disks taken out by hand, the recoveries, the locked
//! storage and the backup (scripts/health-check.sh).

use super::Problem;
use crate::Result;
use crate::system::{Host, MarkerFile};

const DAY: i64 = 86_400;
/// A short self-test must have run this many days ago at the latest, a long one this many.
const SHORT_DAYS: i64 = 14;
const LONG_DAYS: i64 = 45;
/// `HS_DETACH_MAX`: seconds a disk may stay detached.
const DETACH_SECONDS: i64 = 7_200;
/// `HS_RECOVER_MAX`: seconds a recovery may take.
const RECOVER_SECONDS: i64 = 259_200;

/// `sed -n 's/^<key>=//p' file`: what follows `<key>=` on the first line that starts with it. A key twice gives its first value here; the
/// script would hold both lines in one text.
fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.split('\n').find_map(|line| {
        line.strip_prefix(key)
            .and_then(|rest| rest.strip_prefix('='))
    })
}

/// A value that is a whole number of seconds (`[[ x =~ ^[0-9]+$ ]]`); None for anything else.
fn seconds(text: &str) -> Option<i64> {
    (!text.is_empty() && text.chars().all(|character| character.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// The disk self-tests must keep running (`selftest.state` is written by `hs disk selftest`).
pub(super) fn selftest(host: &Host, now: i64) -> Result<Vec<Problem>> {
    let Some(text) = host.health_state().selftest_state_text()? else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for (kind, limit) in [("short", SHORT_DAYS), ("long", LONG_DAYS)] {
        let Some(then) = value(&text, kind).and_then(seconds) else {
            continue;
        };
        if now - then > limit * DAY {
            found.push(Problem::new(
                format!("selftest:{kind}"),
                format!(
                    "no {kind} disk self-test for {} days. Details: journalctl -u hs-selftest-{kind}",
                    (now - then) / DAY
                ),
            ));
        }
    }
    Ok(found)
}

/// A disk taken out of /bulk by hand and forgotten: its files are missing for everyone meanwhile.
pub(super) fn detached(host: &Host, now: i64) -> Result<Vec<Problem>> {
    Ok(host
        .health_state()
        .detached_files()?
        .iter()
        .filter_map(|file| {
            let age = now - seconds(&file.text)?;
            (age > DETACH_SECONDS).then(|| {
                Problem::new(
                    format!("detached:{}", file.name),
                    format!(
                        "{name} has been detached for {} hours: its files are missing in /bulk. Give it back: hs sys disk start attach {name}",
                        age / 3600,
                        name = file.name
                    ),
                )
            })
        })
        .collect())
}

/// A recovery that was started and never finished.
pub(super) fn recovering(host: &Host, now: i64) -> Result<Vec<Problem>> {
    Ok(host
        .health_state()
        .recovery_files()?
        .iter()
        .filter_map(|file: &MarkerFile| {
            let age = now - file.changed.unwrap_or(now);
            (age > RECOVER_SECONDS).then(|| {
                Problem::new(
                    format!("recovering:{}", file.name),
                    format!(
                        "{name} has been out of the pool for {} days for a recovery: its files are missing in /bulk. When you are done: hs sys disk start {name} recover-finish",
                        age / DAY,
                        name = file.name
                    ),
                )
            })
        })
        .collect())
}

/// Encrypted storage waiting for the passphrase.
pub(super) fn storage_locked(host: &Host, _now: i64) -> Result<Vec<Problem>> {
    Ok(if host.health_state().is_storage_locked()? {
        vec![Problem::new(
            "storage:locked",
            "encrypted disks are locked: the pools, containers and shares wait for the passphrase. Run: hs unlock",
        )]
    } else {
        Vec::new()
    })
}

/// The values of `backup.state` as a check reads them.
struct BackupState<'a> {
    text: &'a str,
}

impl BackupState<'_> {
    fn get(&self, key: &str) -> &str {
        value(self.text, key).unwrap_or_default()
    }

    fn number(&self, key: &str) -> Option<i64> {
        seconds(self.get(key))
    }
}

/// The backup (only once `hs backup init` has run): recent, not failed, the disk not full.
pub(super) fn backup(host: &Host, now: i64) -> Result<Vec<Problem>> {
    let Some(text) = host.health_state().backup_state_text()? else {
        return Ok(Vec::new());
    };
    let state = BackupState { text: &text };
    let mut found = Vec::new();
    recent(&state, now, &mut found);
    if state.get("status") == "failed" {
        found.push(Problem::new(
            "backup:failed",
            "the last backup run had errors. Details: journalctl -u hs-backup",
        ));
    }
    drills(&state, now, &mut found);
    offsite_and_space(&state, now, &mut found);
    Ok(found)
}

/// A backup that never finished, or is older than 36 hours.
fn recent(state: &BackupState<'_>, now: i64, found: &mut Vec<Problem>) {
    match state.number("last_ok") {
        None if state.get("last_ok").is_empty() && state.get("status") != "new" => {
            found.push(Problem::new(
                "backup:never",
                "no backup has finished yet. Run: hs backup now",
            ));
        }
        Some(done) if now - done > 129_600 => found.push(Problem::new(
            "backup:stale",
            format!(
                "last successful backup is {} hours old. Details: journalctl -u hs-backup, or hs backup status",
                (now - done) / 3600
            ),
        )),
        _ => {}
    }
}

/// A backup nobody has restored from is a hope: the monthly drill must keep succeeding, for the files and then for a container.
fn drills(state: &BackupState<'_>, now: i64, found: &mut Vec<Problem>) {
    match (state.number("drill_ok"), state.number("first_ok")) {
        (Some(drill), _) if now - drill > 45 * DAY => found.push(Problem::new(
            "backup:drill",
            format!(
                "the last successful restore drill is {} days old. Try: hs backup drill",
                (now - drill) / DAY
            ),
        )),
        (None, Some(first)) if state.get("drill_ok").is_empty() && now - first > 45 * DAY => {
            found.push(Problem::new(
                "backup:drill",
                "no restore drill has succeeded yet. Try: hs backup drill",
            ));
        }
        _ => {}
    }
    if let Some(drill) = state
        .number("drill_ct_ok")
        .filter(|drill| now - drill > 90 * DAY)
    {
        found.push(Problem::new(
            "backup:drill-ct",
            format!(
                "the last successful container restore drill is {} days old. Try: hs backup drill ct",
                (now - drill) / DAY
            ),
        ));
    }
}

/// The off-site copy older than three days, and a backup disk that is 85 % full.
fn offsite_and_space(state: &BackupState<'_>, now: i64, found: &mut Vec<Problem>) {
    if state.get("offsite") == "1"
        && state
            .number("offsite_ok")
            .is_none_or(|done| now - done > 259_200)
    {
        found.push(Problem::new(
            "backup:offsite",
            "the off-site copy of the backup is more than 3 days old (or never ran). Try: hs backup offsite now",
        ));
    }
    let used = state.get("used_pct");
    if seconds(used).is_some_and(|percent| percent >= 85) {
        found.push(Problem::new(
            "backup:full",
            format!("the backup disk is {used}% full: leave shares out (`hs backup <share> off`) or use a bigger disk"),
        ));
    }
}

#[cfg(test)]
mod tests;
