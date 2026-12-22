//! `[ -w path ]` without `access(2)` (which needs `unsafe` or a crate that hobnix-core does not take): the process may write the path when it is
//! root, or when the permission bits of the owner, the group or the others allow it for the user and group that own `/proc/self`. Supplementary
//! groups and read-only mounts are not looked at: the write itself then fails, which the callers take as the script does (it ends the same way).

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Whether this process may write `path`; false when it does not exist.
pub(crate) fn is_writable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    let Ok(me) = fs::metadata("/proc/self") else {
        return false;
    };
    if me.uid() == 0 {
        return true;
    }
    let mode = meta.mode();
    if meta.uid() == me.uid() {
        mode & 0o200 != 0
    } else if meta.gid() == me.gid() {
        mode & 0o020 != 0
    } else {
        mode & 0o002 != 0
    }
}
