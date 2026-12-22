//! `hs backup init` (#1443): the safety check before the backup disk is erased. It only reads. scripts/backup.sh keeps everything else on
//! purpose: the plan, the typed name, `wipefs`, `mkfs.ext4`, the password and `restic init` stay Bash, so no Rust path erases a disk.
//!
//! [`check`] asks `lsblk` for the disk and its partitions and applies the rules of the old `jq` program: the disk is refused when it or
//! any node below it is mounted, has the file system `zfs_member`, `linux_raid_member`, `swap` or `LVM2_member`, or has a label that
//! starts with `bulk-data-` or `bulk-parity-`.

use crate::Result;
use crate::error::Error;
use crate::system::Host;
use serde_json::Value;
use std::path::Path;

/// What [`check`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskVerdict {
    /// Nothing in use, nothing of a pool: the disk may be offered for erasing.
    Free,
    /// These paths (the disk and its partitions, in tree order, joined by a space) are in use or belong to a pool.
    InUse(String),
}

/// The line the caller reads: `ok`, or `refused` and a tab and the paths.
#[must_use]
pub fn verdict_line(verdict: &DiskVerdict) -> String {
    match verdict {
        DiskVerdict::Free => "ok".to_string(),
        DiskVerdict::InUse(paths) => format!("refused\t{paths}"),
    }
}

/// Whether a file system type is one that belongs to a pool, an array, a volume group or swap.
fn is_member_type(fstype: &str) -> bool {
    matches!(
        fstype,
        "zfs_member" | "linux_raid_member" | "swap" | "LVM2_member"
    )
}

/// Whether any entry of `mountpoints` is not null. A field that is not a list counts as none, as `// []` does for jq.
fn is_mounted(node: &Value) -> bool {
    node.get("mountpoints")
        .and_then(Value::as_array)
        .is_some_and(|points| points.iter().any(|point| !point.is_null()))
}

fn text_of<'a>(node: &'a Value, field: &str) -> &'a str {
    node.get(field).and_then(Value::as_str).unwrap_or("")
}

fn is_in_use(node: &Value) -> bool {
    is_mounted(node)
        || is_member_type(text_of(node, "fstype"))
        || text_of(node, "label").starts_with("bulk-data-")
        || text_of(node, "label").starts_with("bulk-parity-")
}

/// The nodes in tree order: the node, then its children, recursively. A node that is not an object is an error (jq fails on it, too).
fn collect_paths(node: &Value, paths: &mut Vec<String>) -> std::result::Result<(), ()> {
    if node.is_null() {
        return Ok(());
    }
    if !node.is_object() {
        return Err(());
    }
    if is_in_use(node) {
        paths.push(text_of(node, "path").to_string());
    }
    if let Some(children) = node.get("children").and_then(Value::as_array) {
        for child in children {
            collect_paths(child, paths)?;
        }
    }
    Ok(())
}

/// The verdict for the JSON `lsblk -J` printed. An empty list of paths is free, as an empty `jq` result is.
///
/// # Errors
/// The text is not JSON, or has no `blockdevices` list, or a node in it is not an object. The caller then runs the old check.
pub fn judge(lsblk_json: &[u8]) -> Result<DiskVerdict> {
    let unreadable = || Error::failed("the lsblk answer cannot be read");
    let root: Value = serde_json::from_slice(lsblk_json)
        .map_err(|cause| Error::failed("the lsblk answer is not JSON").because(cause))?;
    let devices = root
        .get("blockdevices")
        .and_then(Value::as_array)
        .ok_or_else(unreadable)?;
    let mut paths = Vec::new();
    for device in devices {
        collect_paths(device, &mut paths).map_err(|()| unreadable())?;
    }
    let joined = paths.join(" ");
    Ok(if joined.is_empty() {
        DiskVerdict::Free
    } else {
        DiskVerdict::InUse(joined)
    })
}

/// Asks `lsblk` about the device and judges the answer.
///
/// # Errors
/// `lsblk` is not there or fails, or its answer cannot be read (see [`judge`]). The caller then runs the old check.
pub fn check(host: &Host, device: &Path) -> Result<DiskVerdict> {
    let answer = host
        .disk_tree()
        .tree(device)
        .map_err(|cause| Error::failed("lsblk failed").because(cause))?;
    judge(&answer)
}

#[cfg(test)]
mod tests;
