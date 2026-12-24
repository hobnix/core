//! `hs backup restore <snapshot|latest> <path>` (#1443): the checks before anything changes, and the restic call that writes the files.
//! scripts/backup.sh keeps the arguments, the mount of the backup disk, the datasets of a restore in place, the owners afterwards and every
//! sentence the user reads; this prints machine lines only.
//!
//! [`check`] only reads: it gives the same answers as the Bash guards (`snap_ok`, `tag_ok`, `restore_guard_state`), and backup.sh runs it
//! first. [`apply`] runs `restic restore` once; it overwrites the files below the target with those of the snapshot and deletes nothing.
//! Its error says whether anything may have changed: [`Error::Refused`] before restic started (backup.sh then runs its own call),
//! [`Error::Failed`] after (backup.sh reports it and never runs its own call).

mod datasets;
mod guard;
mod resolve;
#[cfg(test)]
mod tests;

use crate::Result;
use crate::error::Error;
use crate::system::{Host, RestoreCall};
use std::fs;
use std::path::Path;

pub use datasets::{
    DatasetRequest, DatasetStep, plan as dataset_plan, plan_lines as dataset_lines,
};
pub use guard::{Refusal, RestoreCheck, check, verdict_line};

/// What [`apply`] is asked to do.
#[derive(Debug, Clone, Copy)]
pub struct RestoreRequest<'a> {
    /// The restic repository directory.
    pub repository: &'a Path,
    /// The file that holds the repository password.
    pub password_file: &'a Path,
    /// `latest` or the id of a snapshot.
    pub snapshot: &'a str,
    /// The snapshot tag.
    pub tag: &'a str,
    /// The folder the files are written below (`/` restores in place, over the live files).
    pub target: &'a Path,
    /// The full original path that is restored.
    pub path: &'a str,
}

/// Runs `restic restore <snapshot> --tag <tag> --target <target> --include <path>` and says whether `<target>/<path>` exists afterwards
/// (restic restores nothing, without an error, when the path is not in the snapshot). Each line restic writes to its standard output
/// goes to `restic_text` while it runs. The state-folder guard is [`check`]'s job, which the caller ran before.
///
/// # Errors
/// Refused before restic is started: the snapshot or tag has a bad shape, the path is not absolute, the target is not a folder, the
/// folder is not a restic repository (no `config` file), or the password file is not a file. Failed after that: restic ends with an
/// error (files may have been written by then).
pub fn apply(
    host: &Host,
    request: &RestoreRequest<'_>,
    restic_text: &mut dyn FnMut(&str),
) -> Result<bool> {
    let is_file = |path: &Path| fs::metadata(path).is_ok_and(|meta| meta.is_file());
    if !guard::snapshot_ok(request.snapshot) {
        return Err(Error::refused("not a snapshot id"));
    }
    if !guard::tag_ok(request.tag) {
        return Err(Error::refused("not a snapshot tag"));
    }
    if !request.path.starts_with('/') {
        return Err(Error::refused("the path is not a full path"));
    }
    if !request.target.is_dir() {
        return Err(Error::refused("the target is not a folder"));
    }
    if !is_file(&request.repository.join("config")) {
        return Err(Error::refused("not a restic repository: no config file"));
    }
    if !is_file(request.password_file) {
        return Err(Error::refused("the password file is not a file"));
    }
    host.restic_restore()
        .restore(
            &RestoreCall {
                repository: request.repository,
                password_file: request.password_file,
                snapshot: request.snapshot,
                tag: Some(request.tag),
                target: request.target,
                includes: &[request.path],
            },
            restic_text,
        )
        .map_err(|cause| Error::failed("restic restore failed").because(cause))?;
    Ok(request
        .target
        .join(request.path.trim_start_matches('/'))
        .exists())
}
