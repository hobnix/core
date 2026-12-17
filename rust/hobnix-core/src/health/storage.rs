//! The checks of the pools and the disks array: ZFS pools (health, not imported, scrub) and the `SnapRAID` layout (every member online, a parity
//! disk, the weekly scrub) of scripts/health-check.sh. Every question goes to the tool that knows: `zpool`, `systemctl`, `date`, and
//! `manage-pool.sh bulk --members`.

use super::Problem;
use crate::Result;
use crate::ops::notify::tab_fields;
use crate::pools;
use crate::system::{Host, StorageProbe, Tool};
use regex::Regex;

const DAY: i64 = 86_400;
/// A scrub older than this many days is reported (both run weekly).
const SCRUB_DAYS: i64 = 21;

/// What a tool printed, whatever its exit code was (`$(tool ... || true)`).
fn printed(probe: &dyn StorageProbe, tool: Tool, args: &[&str]) -> Result<String> {
    Ok(probe
        .ask(tool, args)?
        .map(|answer| answer.text)
        .unwrap_or_default())
}

/// The pools `zpool list -H -o name` names, as the shell splits the words of it.
fn zfs_pool_names(probe: &dyn StorageProbe) -> Result<Vec<String>> {
    Ok(printed(probe, Tool::Zpool, &["list", "-H", "-o", "name"])?
        .split_whitespace()
        .map(str::to_string)
        .collect())
}

/// A whole number (`[[ x =~ ^[0-9]+$ ]]`).
fn number(text: &str) -> Option<i64> {
    (!text.is_empty() && text.chars().all(|character| character.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// ZFS pools: not healthy, a pool that was meant to be imported and is not, and the weekly scrub.
pub(super) fn zfs(host: &Host, now: i64) -> Result<Vec<Problem>> {
    let probe = host.storage_probe();
    if !probe.is_installed(Tool::Zpool)? {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for pool in zfs_pool_names(probe)? {
        if printed(probe, Tool::Zpool, &["status", "-x", &pool])?.contains("is healthy") {
            continue;
        }
        let health = health_of(probe, &pool)?;
        found.push(Problem::new(
            format!("zfs:{pool}:{health}"),
            format!(
                "ZFS pool {pool} is not healthy (state {health}). Details: zpool status {pool}"
            ),
        ));
    }
    missing_pools(probe, &mut found)?;
    for pool in zfs_pool_names(probe)? {
        scrub(probe, &pool, now, &mut found)?;
    }
    Ok(found)
}

/// `zpool list -H -o health <pool> || echo unknown`.
fn health_of(probe: &dyn StorageProbe, pool: &str) -> Result<String> {
    let answer = probe.ask(Tool::Zpool, &["list", "-H", "-o", "health", pool])?;
    Ok(match answer {
        Some(answer) if answer.is_good => answer.text.trim_end_matches('\n').to_string(),
        Some(answer) => format!("{}unknown", answer.text)
            .trim_end_matches('\n')
            .to_string(),
        None => "unknown".to_string(),
    })
}

/// A pool NixOS imports at boot (`zfs-import-<pool>.service`) that `zpool list` does not show failed to import.
fn missing_pools(probe: &dyn StorageProbe, found: &mut Vec<Problem>) -> Result<()> {
    if !probe.is_installed(Tool::Systemctl)? {
        return Ok(());
    }
    let Some(listed) = probe
        .ask(Tool::Zpool, &["list", "-H", "-o", "name"])?
        .filter(|answer| answer.is_good)
    else {
        return Ok(());
    };
    let units = printed(
        probe,
        Tool::Systemctl,
        &[
            "list-unit-files",
            "--plain",
            "--no-legend",
            "zfs-import-*.service",
        ],
    )?;
    for unit in units
        .split('\n')
        .filter_map(|line| line.split_whitespace().next())
    {
        let without_prefix = unit.strip_prefix("zfs-import-").unwrap_or(unit);
        let pool = without_prefix
            .strip_suffix(".service")
            .unwrap_or(without_prefix);
        if pool.is_empty() || pool == unit {
            continue;
        }
        // `grep -qx -- "$p"`: a whole line
        if !listed.text.split('\n').any(|line| line == pool) {
            found.push(Problem::new(
                format!("zfs:{pool}:missing"),
                format!("ZFS pool {pool} is not imported. Details: journalctl -u zfs-import-{pool}, zpool import"),
            ));
        }
    }
    Ok(())
}

/// The weekly scrub must keep running and must not have found errors:
/// `scrub repaired 0B in 00:10:02 with 0 errors on Sun Oct  4 00:24:01 2026`.
fn scrub(probe: &dyn StorageProbe, pool: &str, now: i64, found: &mut Vec<Problem>) -> Result<()> {
    let status = printed(probe, Tool::Zpool, &["status", pool])?;
    // `sed -n 's/^ *scan: *//p' | head -n1`
    let scan = status
        .split('\n')
        .find_map(|line| {
            line.trim_start_matches(' ')
                .strip_prefix("scan:")
                .map(|rest| rest.trim_start_matches(' '))
        })
        .unwrap_or_default();
    // the pattern is fixed, so it always compiles; a copy that does not would be a missing check, not a wrong one
    let Ok(pattern) = Regex::new(r"with ([0-9]+) errors on (.+)$") else {
        return Ok(());
    };
    if let Some(parts) = pattern.captures(scan) {
        let errors = parts.get(1).map_or("", |part| part.as_str());
        if errors.parse::<u128>().ok() != Some(0) {
            found.push(Problem::new(
                format!("zfs:{pool}:scrub-errors"),
                format!("the last scrub of ZFS pool {pool} found {errors} error(s). Details: zpool status -v {pool}"),
            ));
        }
        let date = parts.get(2).map_or("", |part| part.as_str());
        let when = printed(probe, Tool::Date, &["-d", date, "+%s"])?;
        if let Some(when) =
            number(when.trim_end_matches('\n')).filter(|when| now - when > SCRUB_DAYS * DAY)
        {
            found.push(Problem::new(
                format!("zfs:{pool}:scrub-old"),
                format!(
                    "the last scrub of ZFS pool {pool} finished {} days ago (weekly expected). Details: journalctl -u zfs-scrub",
                    (now - when) / DAY
                ),
            ));
        }
    } else if !scan.contains("scrub in progress") {
        let created = printed(
            probe,
            Tool::Zpool,
            &["get", "-Hp", "-o", "value", "creation", pool],
        )?;
        if number(created.trim_end_matches('\n'))
            .is_some_and(|created| now - created > SCRUB_DAYS * DAY)
        {
            found.push(Problem::new(
                format!("zfs:{pool}:scrub-never"),
                format!(
                    "ZFS pool {pool} has never finished a scrub. Start one: zpool scrub {pool}"
                ),
            ));
        }
    }
    Ok(())
}

/// The `SnapRAID` layout: every member online, a parity disk at all, and the weekly scrub.
pub(super) fn bulk(host: &Host, now: i64) -> Result<Vec<Problem>> {
    if !pools::has_snapraid(host)? {
        return Ok(Vec::new());
    }
    let probe = host.storage_probe();
    let mut found = Vec::new();
    let members = probe.bulk_members()?;
    let members = members.trim_end_matches('\n');
    for line in members.split('\n') {
        // `read -r name _ mstate _` with a tab as the separator: an empty column is skipped
        let [name, _, state, _] = tab_fields::<4>(line);
        if !name.is_empty() && state != "ONLINE" {
            found.push(Problem::new(
                format!("bulk:{name}:{state}"),
                format!("bulk disk {name} is {state}. Replace it with: hs pool bulk replace"),
            ));
        }
    }
    // `awk -F'\t' '$4 == "parity"'`: the fourth column as it is
    let has_parity = members
        .split('\n')
        .any(|line| line.split('\t').nth(3) == Some("parity"));
    if !members.is_empty() && !has_parity {
        found.push(Problem::new(
            "bulk:no-parity",
            "bulk has no parity disk: a failed disk loses its data",
        ));
    }
    snapraid_scrub(probe, now, &mut found)?;
    Ok(found)
}

/// The weekly `SnapRAID` scrub (`bulk-sync.sh --scrub` writes the time of a finished one).
fn snapraid_scrub(probe: &dyn StorageProbe, now: i64, found: &mut Vec<Problem>) -> Result<()> {
    let files = probe.snapraid_files()?;
    if !files.has_members {
        return Ok(());
    }
    if let Some(done) = files.scrub_state.as_deref().and_then(number) {
        if now - done > SCRUB_DAYS * DAY {
            found.push(Problem::new(
                "bulk:scrub-old",
                format!(
                    "the last SnapRAID scrub finished {} days ago (weekly expected). Details: journalctl -u hs-bulk-scrub",
                    (now - done) / DAY
                ),
            ));
        }
    } else if files
        .content_changed
        .is_some_and(|changed| now - changed > 60 * DAY)
    {
        found.push(Problem::new(
            "bulk:scrub-never",
            "no SnapRAID scrub has finished yet. Start one: hs pool bulk sync --scrub",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
