//! A path made canonical the way `realpath -m` does it: links are followed where they exist, a part that does not exist is taken as
//! written, `..` goes up one part of what is resolved so far, and a link that leads back to the same place (a loop) cannot be resolved: it is
//! refused, because versions of `realpath -m` differ on it (some leave it as written, some fail) and a restore must fail closed.

use std::collections::{HashSet, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The error of a path that runs through a loop of links (Linux).
const ELOOP: i32 = 40;

/// A path that needs more link steps than this is refused (a loop is found earlier, by seeing the same state twice).
const LINK_LIMIT: usize = 4096;

fn push_parts(pending: &mut VecDeque<OsString>, path: &Path) {
    for component in path.components().rev() {
        match component {
            Component::Normal(name) => pending.push_front(name.to_os_string()),
            Component::ParentDir => pending.push_front(OsString::from("..")),
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
}

/// `realpath -m <path>`: an absolute path without links, `.` or `..`.
///
/// # Errors
/// The path is empty, it runs through a loop of links, it needs more than a few thousand link steps, or a part cannot be looked at for another reason than that it does not exist.
pub(super) fn resolve(path: &Path) -> io::Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty path"));
    }
    let start = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut pending = VecDeque::new();
    push_parts(&mut pending, &start);
    let mut resolved = PathBuf::from("/");
    let mut links = 0usize;
    let mut seen: HashSet<(PathBuf, Vec<OsString>)> = HashSet::new();
    while let Some(name) = pending.pop_front() {
        if name == ".." {
            resolved.pop();
            continue;
        }
        let candidate = resolved.join(&name);
        match fs::symlink_metadata(&candidate) {
            Ok(meta) if meta.file_type().is_symlink() => {
                links += 1;
                if links > LINK_LIMIT {
                    return Err(io::Error::other("too many links"));
                }
                // the same link with the same rest of the path ahead is a loop: no place can be named, so it is an error
                if !seen.insert((candidate.clone(), pending.iter().cloned().collect())) {
                    return Err(io::Error::from_raw_os_error(ELOOP));
                }
                let target = fs::read_link(&candidate)?;
                if target.is_absolute() {
                    resolved = PathBuf::from("/");
                }
                push_parts(&mut pending, &target);
            }
            Ok(_) => resolved = candidate,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                resolved = candidate;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(resolved)
}
