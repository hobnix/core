//! Put one file into the state folder of a service that runs as a dynamic user, as root, without ever following a link the service
//! planted. The folder is the service's, so every name below it is untrusted. The port of `scripts/lib/state_put.py` (#1450).
//!
//! `top` is the state root (`/var/lib/hs/<name>`, a link that only root can change: it is resolved once). Below it every name is
//! opened or changed through `/proc/self/fd/<n>/<name>`, where `<n>` is the open descriptor of its parent: the kernel looks the name
//! up in that very folder, as `openat` does, whatever was renamed or linked since. One name at a time, never through a link.

use std::fs::{self, DirBuilder, File, Metadata, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, fchown};
use std::path::{Path, PathBuf};

use super::OPEN_FLAGS;

/// Bytes read at once: a big source is not held in memory.
const CHUNK: usize = 1 << 20;

/// A path below `top`: the folders, then the name of the file.
struct Relative<'a> {
    folders: Vec<&'a str>,
    name: &'a str,
}

fn relative(text: &str) -> io::Result<Relative<'_>> {
    let mut folders: Vec<&str> = text.split('/').filter(|part| !part.is_empty()).collect();
    let dotted = folders.iter().any(|part| matches!(*part, "." | ".."));
    match folders.pop() {
        Some(name) if !dotted => Ok(Relative { folders, name }),
        _ => Err(refused(format!("bad path {text}"))),
    }
}

fn refused(reason: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, reason)
}

/// The name `name` in the open folder `folder`.
fn entry(folder: &File, name: &str) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}/{name}", folder.as_raw_fd()))
}

/// Opens a name that is there, refusing a link and never waiting on a FIFO.
fn open_entry(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(OPEN_FLAGS)
        .open(path)
}

fn as_folder(file: File) -> io::Result<File> {
    if file.metadata()?.is_dir() {
        Ok(file)
    } else {
        Err(io::Error::from(io::ErrorKind::NotADirectory))
    }
}

/// The open folder that holds the last name. With `owner` a missing folder is made (0700) and given to the owner of `top`: the
/// service must be able to enter it.
fn walk(top: &Path, folders: &[&str], owner: Option<&Metadata>) -> io::Result<File> {
    let mut folder = as_folder(File::open(fs::canonicalize(top)?)?)?;
    for part in folders {
        let path = entry(&folder, part);
        let next = match (open_entry(&path), owner) {
            (Ok(found), _) => as_folder(found)?,
            (Err(error), Some(owner)) if error.kind() == io::ErrorKind::NotFound => {
                DirBuilder::new().mode(0o700).create(&path)?;
                let made = as_folder(open_entry(&path)?)?;
                fchown(&made, Some(owner.uid()), Some(owner.gid()))?;
                made
            }
            (Err(error), _) => return Err(error),
        };
        folder = next;
    }
    Ok(folder)
}

/// True when the file at `top`/`rel` is a regular file with the content of `source`. What the service made is never read unless it
/// is a regular file of the size of `source`: a FIFO would wait, a sparse terabyte would fill the memory.
///
/// # Errors
/// A `rel` with a dot part or no name, or a `source` that cannot be read.
pub fn same(source: &Path, top: &Path, rel: &str) -> io::Result<bool> {
    let wanted = relative(rel)?;
    let Ok(found) = walk(top, &wanted.folders, None)
        .and_then(|folder| open_entry(&entry(&folder, wanted.name)))
    else {
        return Ok(false);
    };
    let there = found.metadata()?;
    if !there.is_file() || there.len() != fs::metadata(source)?.len() {
        return Ok(false);
    }
    equal_content(found, File::open(source)?)
}

fn equal_content(mut left: File, mut right: File) -> io::Result<bool> {
    let (mut one, mut other) = (Vec::new(), Vec::new());
    loop {
        one.clear();
        other.clear();
        (&mut left).take(CHUNK as u64).read_to_end(&mut one)?;
        (&mut right).take(CHUNK as u64).read_to_end(&mut other)?;
        if one != other {
            return Ok(false);
        }
        if one.is_empty() {
            return Ok(true);
        }
    }
}

/// Writes `source` to `top`/`rel`: to a new name first, then renamed over the old one, so a planted link at the destination is
/// replaced and never written through. What was there is moved aside as `<file>.before-restore-<stamp>`, never read or copied. The
/// owner of the new file is the owner of `top`, its mode the mode of `source`.
///
/// # Errors
/// A bad `rel` or `stamp`, a `source` that cannot be read, a link or file where a folder should be, a folder at the destination, or
/// any failure to write. The old file is then where it was, or moved aside.
pub fn put(source: &Path, top: &Path, rel: &str, stamp: &str) -> io::Result<()> {
    let wanted = relative(rel)?;
    if stamp.contains('/') {
        return Err(refused(format!("bad stamp {stamp}")));
    }
    // opened before anything is moved: a source that cannot be read leaves the old file where it is
    let mut from = File::open(source)?;
    let mode = from.metadata()?.mode() & 0o7777;
    if fs::symlink_metadata(top).is_err() {
        make_top(top)?;
    }
    let owner = fs::metadata(top)?;
    let folder = walk(top, &wanted.folders, Some(&owner))?;
    let fresh = entry(
        &folder,
        &format!(".restore-{}-{}", std::process::id(), wanted.name),
    );
    let done = move_aside(&folder, &wanted, rel, stamp)
        .and_then(|()| write_new(&mut from, &fresh, &owner, mode))
        .and_then(|()| fs::rename(&fresh, entry(&folder, wanted.name)));
    if done.is_err() {
        // the reason of the failure is what is reported; a file that was never made is no second problem
        fs::remove_file(&fresh).unwrap_or_default();
    }
    done
}

/// A fresh install: the state folder is made like a moved one (0700, root until systemd takes it over at the first start).
fn make_top(top: &Path) -> io::Result<()> {
    if let Some(parent) = top.parent() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(parent)?;
    }
    DirBuilder::new().mode(0o700).create(top)
}

/// The old name is renamed, never copied or read: whatever the service made there (a link, a FIFO, a huge file) stays as it is.
fn move_aside(folder: &File, wanted: &Relative<'_>, rel: &str, stamp: &str) -> io::Result<()> {
    let old = entry(folder, wanted.name);
    match fs::symlink_metadata(&old) {
        Ok(there) if there.is_dir() => Err(refused(format!("{rel} is a folder there"))),
        Ok(_) => {
            let aside = format!("{}.before-restore-{stamp}", wanted.name);
            fs::rename(&old, entry(folder, &aside))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn write_new(from: &mut File, path: &Path, owner: &Metadata, mode: u32) -> io::Result<()> {
    // create_new is O_CREAT | O_EXCL: a link at this name is not followed
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    io::copy(from, &mut file)?;
    file.flush()?;
    fchown(&file, Some(owner.uid()), Some(owner.gid()))?;
    file.set_permissions(Permissions::from_mode(mode))
}

#[cfg(test)]
mod tests;
