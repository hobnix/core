//! The problems that the marker files of the automatic mitigation make (scripts/health-check.sh, ADR 0038): the apps frozen for a storage incident,
//! the ones a held lock kept out, the ones that could not be listed, a backup that was started and the pause of the bulk jobs. The script writes
//! the markers in a real run before it looks at them; here they are only read.
//!
//! Not the same as the script where the locale decides: `sort -u` of the list of apps that could not be listed sorts by the bytes here.

use super::Problem;
use crate::Result;
use crate::ops::notify::tab_fields;
use crate::system::Host;

#[cfg(test)]
mod tests;

/// The lines of a file as `grep` and `sort` see them: a last line without a newline counts.
fn file_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

/// `sed -n 's/^<prefix>//p' file | head -n1`: what follows the prefix on the first line that starts with it; empty when there is none.
fn after_prefix<'a>(text: &'a str, prefix: &str) -> &'a str {
    text.split('\n')
        .find_map(|line| line.strip_prefix(prefix))
        .unwrap_or_default()
}

/// `grep -qxF -- "$name" file`: a line that is the whole name.
fn lists(text: Option<&str>, name: &str) -> bool {
    text.is_some_and(|text| file_lines(text).contains(&name))
}

/// `read -r name` with the usual `IFS`: blanks at both ends dropped.
fn trimmed(line: &str) -> &str {
    line.trim_matches([' ', '\t', '\n'])
}

/// The apps frozen because a pool is almost full.
fn frozen(frozen: Option<&str>, paused: Option<&str>) -> Option<Problem> {
    let (frozen, paused) = (frozen?, paused?);
    let apps = file_lines(paused).join(",").replace(',', ", ");
    Some(Problem::new(
        "mitigation:frozen",
        format!(
            "pool {} is almost full, so the apps that write to it are frozen: {apps}. Samba still works. Free space, then let them run: hs storage incident resume",
            after_prefix(frozen, "pools=")
        ),
    ))
}

/// The apps that another command held, so that they were not frozen.
fn blocked(blocked: Option<&str>, frozen: Option<&str>, paused: Option<&str>) -> Option<Problem> {
    let blocked = blocked?;
    // a freeze that was resumed leaves the mark of the freeze, and nothing paused
    if frozen.is_some() && paused.is_none() {
        return None;
    }
    // `sed 1d file`, read with `read -r name by`: a last line without a newline is not read
    let mut lines: Vec<&str> = blocked.split('\n').collect();
    lines.pop();
    let mut held = Vec::new();
    for line in lines.into_iter().skip(1) {
        let [name, by] = tab_fields::<2>(line);
        if !lists(paused, name) {
            held.push(format!("{name} ({by})"));
        }
    }
    if held.is_empty() {
        return None;
    }
    let held_by = held.join(", ");
    let pools = blocked
        .split('\n')
        .next()
        .and_then(|first| first.strip_prefix("pools="))
        .unwrap_or_default();
    Some(Problem::new(
        "mitigation:blocked",
        format!(
            "pool {pools} is almost full, but some apps that write to it are not frozen, because another command holds them: {held_by}. The next health check tries again."
        ),
    ))
}

/// The apps that are paused but are not on the list of paused apps.
fn unlisted(unlisted: Option<&str>, paused: Option<&str>) -> Option<Problem> {
    let mut sorted = file_lines(unlisted?);
    sorted.sort_unstable();
    sorted.dedup();
    let names: Vec<&str> = sorted
        .into_iter()
        .map(trimmed)
        .filter(|name| !lists(paused, name))
        .collect();
    if names.is_empty() {
        return None;
    }
    let by_hand: Vec<String> = names
        .iter()
        .map(|name| format!("incus resume {name}"))
        .collect();
    let (names, by_hand) = (names.join(", "), by_hand.join("; "));
    Some(Problem::new(
        "mitigation:unlisted",
        format!(
            "apps are paused for a storage incident but are not on the list of paused apps, which could not be written, so hs storage incident resume does not know them: {names}. Free space, then let each run by hand: {by_hand}"
        ),
    ))
}

/// The problems of the markers, in the order of the script.
pub(super) fn mitigation(host: &Host, _now: i64) -> Result<Vec<Problem>> {
    let marks = host.health_state().mitigation_marks()?;
    let (frozen_text, paused) = (marks.frozen.as_deref(), marks.paused_apps.as_deref());
    let mut found = Vec::new();
    found.extend(frozen(frozen_text, paused));
    found.extend(blocked(marks.blocked.as_deref(), frozen_text, paused));
    found.extend(unlisted(marks.unlisted.as_deref(), paused));
    if let Some(backup) = marks.backup.as_deref() {
        let key = backup.split('\n').next().unwrap_or_default();
        found.push(Problem::new(
            "mitigation:backup",
            format!(
                "{key}: a disk is failing and the newest backup is older than 24 hours, so a backup was started (hs backup now). Nothing was copied from disk to disk; to move the data to a new disk use: hs disk <disk> move"
            ),
        ));
    }
    if let Some(pause) = marks.bulk_pause.as_deref() {
        let keys = after_prefix(pause, "keys=").replace(',', ", ");
        found.push(Problem::new(
            "mitigation:paused",
            format!(
                "the parity sync, the scrub and the cache mover are paused because of {keys}. Nothing was deleted or changed. Fix the cause, or lift the pause: hs health resume"
            ),
        ));
    }
    Ok(found)
}
