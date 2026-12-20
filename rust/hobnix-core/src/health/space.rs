//! The check of free space: the system disk, the merged `SnapRAID` view, the upload cache and the ZFS pools (scripts/health-check.sh).

use super::Problem;
use crate::Result;
use crate::pools;
use crate::system::{Host, StorageProbe, Tool};

/// At or above this percent a filesystem or pool is reported.
const MAX_FULL: i64 = 90;
/// The upload cache.
const CACHE: &str = "/mnt/bulk/cache";

/// `df --output=pcent <path> | tail -n1 | tr -dc 0-9`: the percent used, as digits; empty when it cannot be told.
fn used_percent(probe: &dyn StorageProbe, path: &str) -> Result<String> {
    let text = probe
        .ask(Tool::Df, &["--output=pcent", path])?
        .map(|answer| answer.text)
        .unwrap_or_default();
    let last = text
        .trim_end_matches('\n')
        .split('\n')
        .next_back()
        .unwrap_or_default();
    Ok(last.chars().filter(char::is_ascii_digit).collect())
}

/// `mountpoint -q <path>`.
pub(super) fn is_mounted(probe: &dyn StorageProbe, path: &str) -> Result<bool> {
    Ok(probe
        .ask(Tool::Mountpoint, &["-q", path])?
        .is_some_and(|answer| answer.is_good))
}

/// A percent that is at or above the limit.
fn is_full(percent: &str) -> bool {
    !percent.is_empty()
        && percent
            .parse::<i64>()
            .is_ok_and(|percent| percent >= MAX_FULL)
}

/// Filesystems and pools at or above 90 %.
pub(super) fn space(host: &Host, _now: i64) -> Result<Vec<Problem>> {
    let probe = host.storage_probe();
    let mut found = Vec::new();
    let mut mounts = vec!["/".to_string()];
    // on the ZFS layout /bulk is covered by the pool below
    if pools::has_snapraid(host)? {
        let root = pools::snap_root(host)?;
        if is_mounted(probe, &root)? {
            mounts.push(root);
        }
    }
    for mount in &mounts {
        let percent = used_percent(probe, mount)?;
        if is_full(&percent) {
            found.push(Problem::new(
                format!("space:{mount}"),
                format!("{mount} is {percent} % full"),
            ));
        }
    }
    cache(probe, &mut found)?;
    zfs_pools(probe, &mut found)?;
    Ok(found)
}

/// The upload cache may fill up during a big upload and empties itself. Full while holding files older than an hour means the mover is not
/// doing its job.
fn cache(probe: &dyn StorageProbe, found: &mut Vec<Problem>) -> Result<()> {
    if !is_mounted(probe, CACHE)? {
        return Ok(());
    }
    let percent = used_percent(probe, CACHE)?;
    if !is_full(&percent) {
        return Ok(());
    }
    let old = probe
        .ask(
            Tool::Find,
            &[CACHE, "-type", "f", "-mmin", "+60", "-print", "-quit"],
        )?
        .map(|answer| answer.text)
        .unwrap_or_default();
    if !old.is_empty() {
        found.push(Problem::new(
            "space:cache",
            format!("the upload cache is {percent} % full and is not being emptied. Details: hs cache-mover"),
        ));
    }
    Ok(())
}

/// ZFS pools: `zpool list -H -o name,cap`.
fn zfs_pools(probe: &dyn StorageProbe, found: &mut Vec<Problem>) -> Result<()> {
    if !probe.is_installed(Tool::Zpool)? {
        return Ok(());
    }
    let rows = probe
        .ask(Tool::Zpool, &["list", "-H", "-o", "name,cap"])?
        .map(|answer| answer.text)
        .unwrap_or_default();
    for row in rows.split('\n') {
        let mut words = row.split_whitespace();
        let (Some(pool), Some(cap)) = (words.next(), words.next()) else {
            continue;
        };
        let cap = cap.strip_suffix('%').unwrap_or(cap);
        if cap.chars().all(|character| character.is_ascii_digit()) && is_full(cap) {
            found.push(Problem::new(
                format!("space:pool:{pool}"),
                format!("ZFS pool {pool} is {cap} % full"),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
