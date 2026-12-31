//! The checked folders of the index packages, kept per commit (`cache_path`, `cache_valid`, `cache_store` of `scripts/pkg_repo.py`; the two sides read
//! each other's folders). A folder is only written after its tree hash matched the signed index; the marker `tree` holds that hash, and a different
//! entry is never served from it. It is built beside its final place and renamed into it, so the final path is whole or not there.

use crate::auth::hex;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::listing::Entry;

/// `index-cache/<repository>/<commit>-<first 12 hex digits of sha256(path)>` below the packages folder.
pub(super) fn folder(state: &Path, repository: &str, commit: &str, path: &str) -> PathBuf {
    let digest = hex(&Sha256::digest(path.as_bytes()));
    state
        .join("index-cache")
        .join(repository)
        .join(format!("{commit}-{}", digest.get(..12).unwrap_or_default()))
}

/// Whether the folder holds the files of exactly this tree; a use counts as one (prune keeps what was read lately).
pub(super) fn is_valid(cached: &Path, tree: &str) -> bool {
    let Ok(marker) = fs::read_to_string(cached.join("tree")) else {
        return false;
    };
    if marker.trim() != tree || !cached.join("pkg").is_dir() {
        return false;
    }
    if let Ok(handle) = fs::File::open(cached) {
        // a folder that cannot be touched is still a good folder
        let _touched = handle.set_modified(SystemTime::now());
    }
    true
}

/// A folder beside `cached` to build in, `.tmp-<id>` as the script names it (prune sweeps those).
fn scratch(cached: &Path) -> std::io::Result<PathBuf> {
    let parent = cached.parent().unwrap_or(cached);
    fs::DirBuilder::new().recursive(true).create(parent)?;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    for attempt in 0_u32..100 {
        let candidate = parent.join(format!(".tmp-{}-{stamp:x}-{attempt}", std::process::id()));
        if fs::DirBuilder::new().mode(0o700).create(&candidate).is_ok() {
            return Ok(candidate);
        }
    }
    Err(std::io::Error::other("no scratch folder"))
}

/// Removes a folder whose files are read only.
pub(in crate::system) fn remove_all(folder: &Path) {
    fn open_up(path: &Path) {
        if let Ok(listing) = fs::read_dir(path) {
            for entry in listing.filter_map(Result::ok) {
                let child = entry.path();
                if child.is_dir() && !child.is_symlink() {
                    let _opened = fs::set_permissions(&child, fs::Permissions::from_mode(0o755));
                    open_up(&child);
                }
            }
        }
    }
    let _opened = fs::set_permissions(folder, fs::Permissions::from_mode(0o755));
    open_up(folder);
    let _removed = fs::remove_dir_all(folder);
}

/// Writes the files and the marker below a scratch folder and moves it to `cached`. Err: the cache could not be written; nothing is left behind.
pub(super) fn store(cached: &Path, tree: &str, files: &[(&Entry, &[u8])]) -> std::io::Result<()> {
    let scratch = scratch(cached)?;
    let built = build(&scratch, tree, files).and_then(|()| install(&scratch, cached, tree));
    if built.is_err() {
        remove_all(&scratch);
    }
    built
}

fn build(scratch: &Path, tree: &str, files: &[(&Entry, &[u8])]) -> std::io::Result<()> {
    write_files(&scratch.join("pkg"), files)?;
    fs::write(scratch.join("tree"), format!("{tree}\n"))
}

/// Writes the files below `root`, which is made here: files 0444 or 0555, folders 0755.
pub(super) fn write_files(root: &Path, files: &[(&Entry, &[u8])]) -> std::io::Result<()> {
    fs::DirBuilder::new().mode(0o755).create(root)?;
    let mut folders = vec![root.to_path_buf()];
    for (entry, content) in files {
        let target = root.join(&entry.path);
        if let Some(parent) = target.parent() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o755)
                .create(parent)?;
            folders.push(parent.to_path_buf());
        }
        // no write bit for anyone: nothing a user can write is ever run as root
        let mode = if entry.is_executable() { 0o555 } else { 0o444 };
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&target)?;
        file.write_all(content)?;
        fs::set_permissions(&target, fs::Permissions::from_mode(mode))?;
    }
    folders.sort();
    folders.dedup();
    for path in folders.iter().rev() {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn install(scratch: &Path, cached: &Path, tree: &str) -> std::io::Result<()> {
    if is_valid(cached, tree) {
        // another read was first: its folder may be in use, keep it
        remove_all(scratch);
        return Ok(());
    }
    if cached.exists() {
        remove_all(cached);
    }
    match fs::rename(scratch, cached) {
        Ok(()) => Ok(()),
        // a second writer renamed first
        Err(_lost) if is_valid(cached, tree) => {
            remove_all(scratch);
            Ok(())
        }
        Err(error) => Err(error),
    }
}
