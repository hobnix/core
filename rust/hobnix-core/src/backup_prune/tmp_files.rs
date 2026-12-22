//! The leftover temporary files of a run that ran out of space: regular files whose name has `-tmp-` in it, anywhere under the `data`
//! folder of the repository. A link is never followed, and is never deleted: only a regular file counts (`find -type f -name '*-tmp-*'`).

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// How a deletion went; a file that cannot be deleted is counted, as `find -delete` skipped it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Removed {
    pub(super) deleted: usize,
    pub(super) failed: usize,
}

fn is_leftover(name: &OsStr) -> bool {
    name.as_bytes().windows(5).any(|part| part == b"-tmp-")
}

/// The leftover files under `data`.
///
/// # Errors
/// `data` is not a folder (a link to one is not), or cannot be read. A folder further down that cannot be read is skipped.
pub(super) fn find(data: &Path) -> io::Result<Vec<PathBuf>> {
    if !fs::symlink_metadata(data)?.is_dir() {
        return Err(io::Error::other("not a folder"));
    }
    let mut found = Vec::new();
    let mut folders = vec![data.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if folder == data => return Err(error),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            // `DirEntry::file_type` does not follow a link: a link is neither a folder to enter nor a file to delete
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() && is_leftover(&entry.file_name()) {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Deletes the files `find` gave. `remove_file` deletes a link itself, never what it points to.
pub(super) fn remove(files: &[PathBuf]) -> Removed {
    let mut removed = Removed::default();
    for file in files {
        if fs::remove_file(file).is_ok() {
            removed.deleted += 1;
        } else {
            removed.failed += 1;
        }
    }
    removed
}
