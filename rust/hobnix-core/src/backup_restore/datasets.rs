//! The plan of `restore_make_datasets` in scripts/backup.sh (#1443): which share datasets a restore in place has to create first. This
//! only reads. The creation (`zfs create -p`), the owner, the mode and every sentence stay in backup.sh, which creates exactly the
//! datasets this plan names. The Bash code stays as the way back: anything this cannot answer like the old code is an error here.

use crate::Result;
use crate::error::Error;
use crate::system::Host;
use std::fs;
use std::path::Path;

#[cfg(test)]
mod tests;

/// The ZFS pool the share folders live in: the old code wrote `bulk/<folder>/<name>` as a literal.
const SHARE_POOL: &str = "bulk";
/// Names that are no shares: the folders of the pool and the special shares (compared in lower case).
const RESERVED: [&str; 5] = ["shares", "sensitive", "global", "homes", "printers"];

/// What a restore in place is asked about.
#[derive(Debug, Clone, Copy)]
pub struct DatasetRequest<'a> {
    /// The restic repository directory.
    pub repository: &'a Path,
    /// The file that holds the repository password.
    pub password_file: &'a Path,
    /// `latest` or the id of a snapshot.
    pub snapshot: &'a str,
    /// The snapshot tag; only `shares` has datasets.
    pub tag: &'a str,
    /// The path that is restored.
    pub path: &'a str,
    /// The mount point of the bulk pool (`$BULK` of backup.sh).
    pub bulk: &'a str,
    /// The file that tells the layout of the bulk pool (`zfs` when it is not there).
    pub bulk_type_file: &'a Path,
}

/// One thing the plan says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatasetStep {
    /// The dataset is missing and there is no folder with files in its place.
    Create(String),
    /// The share is a plain folder with files: left as it is. The path of the folder.
    Skip(String),
}

fn unreadable(what: &str) -> Error {
    Error::failed(format!("the plan cannot be made like the old code: {what}"))
}

/// The folder of the pool (`shares` or `sensitive`) and the one share the path names, if it names one. None when the path is neither
/// the folder, nor a share in it (the old `case` on the path).
fn folder_and_share<'a>(path: &'a str, bulk: &str) -> Option<(&'static str, Option<&'a str>)> {
    for folder in ["shares", "sensitive"] {
        let root = format!("{bulk}/{folder}");
        if path == root {
            return Some((folder, None));
        }
        if let Some(name) = path
            .strip_prefix(&root)
            .and_then(|rest| rest.strip_prefix('/'))
        {
            if name.contains('/') {
                return None;
            }
            return Some((folder, (!name.is_empty()).then_some(name)));
        }
    }
    None
}

/// The share names one level below `path` in the snapshot: the lines of `restic ls` that start with `<path>/`, followed by a name
/// without `/` (the old awk).
fn names_below(host: &Host, request: &DatasetRequest<'_>, path: &str) -> Result<Vec<String>> {
    if path.contains('\\') {
        return Err(unreadable("awk would read a backslash in the path"));
    }
    let listed = host.restic().ls(
        request.repository,
        request.password_file,
        request.snapshot,
        Some(request.tag),
        path,
    )?;
    let text = String::from_utf8(listed).map_err(|cause| unreadable("not UTF-8").because(cause))?;
    let prefix = format!("{path}/");
    Ok(text
        .split('\n')
        .filter_map(|line| line.strip_prefix(&prefix))
        .filter(|name| !name.is_empty() && !name.contains('/'))
        .map(str::to_string)
        .collect())
}

/// Whether the layout file says `snapraid` (the old `$(cat file)`: trailing line ends do not count; no file means `zfs`).
fn is_snapraid(file: &Path) -> bool {
    fs::read(file)
        .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).trim_end_matches('\n') == "snapraid")
}

/// A folder with at least one entry (`[ -d d ] && [ -n "$(ls -A d)" ]`).
fn is_folder_with_files(folder: &Path) -> bool {
    folder.is_dir() && fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some())
}

/// A name the plan can hand on as one line: no control character.
fn is_plain(text: &str) -> bool {
    !text.chars().any(char::is_control)
}

/// What a restore in place creates first. None when the old code did nothing at all: the path is not a share folder or one share in
/// it, the tag is not `shares`, the pool is a `SnapRAID` pool, or `zfs` is not installed.
///
/// # Errors
/// Failed when the old code could not be followed exactly: restic fails to list the folder, `zfs` cannot be asked, or a name has a
/// control character, a non-ASCII letter that folds to ASCII or (for the awk of the old code) the path has a backslash.
pub fn plan(host: &Host, request: &DatasetRequest<'_>) -> Result<Option<Vec<DatasetStep>>> {
    let path = request.path.strip_suffix('/').unwrap_or(request.path);
    if !is_plain(request.bulk) || !is_plain(path) {
        return Err(unreadable("a control character in a path"));
    }
    let Some((folder, share)) = folder_and_share(path, request.bulk) else {
        return Ok(None);
    };
    if request.tag != "shares" || is_snapraid(request.bulk_type_file) || !host.zfs().is_installed()
    {
        return Ok(None);
    }
    let names = match share {
        Some(name) => vec![name.to_string()],
        None => names_below(host, request, path)?,
    };
    let mut steps = Vec::new();
    for name in &names {
        if !is_plain(name) || name.contains('\u{130}') {
            return Err(unreadable("a name that bash folds differently"));
        }
        if name.contains(".deleted-") || name == "lost+found" {
            continue;
        }
        if RESERVED.contains(&name.to_lowercase().as_str()) {
            continue;
        }
        let dataset = format!("{SHARE_POOL}/{folder}/{name}");
        if host.zfs().dataset_exists(&dataset)? {
            continue;
        }
        let folder_path = format!("{}/{folder}/{name}", request.bulk);
        if is_folder_with_files(Path::new(&folder_path)) {
            steps.push(DatasetStep::Skip(folder_path));
        } else {
            steps.push(DatasetStep::Create(dataset));
        }
    }
    Ok(Some(steps))
}

/// The lines of `hobnix backup-restore datasets`: `none`, or `create<TAB>dataset` and `skip<TAB>folder` in the order of the plan.
#[must_use]
pub fn plan_lines(plan: Option<&[DatasetStep]>) -> Vec<String> {
    match plan {
        None => vec!["none".to_string()],
        Some(steps) => steps
            .iter()
            .map(|step| match step {
                DatasetStep::Create(dataset) => format!("create\t{dataset}"),
                DatasetStep::Skip(folder) => format!("skip\t{folder}"),
            })
            .collect(),
    }
}
