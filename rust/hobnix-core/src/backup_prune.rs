//! `hs backup prune` (#1443): the leftovers of a run that ran out of space, stale locks, and the retention with its prune. scripts/backup.sh
//! keeps the lock of the backup (it holds it while this runs), the mount of the disk, `--dry-run`, and every sentence the user reads; this
//! prints machine lines only.
//!
//! `plan` only reads. `apply` changes, and its error says whether anything may have changed: [`Error::Refused`] before the first change
//! (backup.sh then runs its own code), [`Error::Failed`] after it may have (backup.sh reports it and never runs its own code).

#[cfg(test)]
mod tests;
mod tmp_files;

use crate::Result;
use crate::error::Error;
use crate::system::{Host, Retention};
use std::fs;
use std::path::Path;

/// What `hs backup prune` keeps: 7 daily, 4 weekly and 6 monthly snapshots per kind (the same retention as the nightly run, which has
/// its own copy in backup.sh).
pub const RETENTION: Retention = Retention {
    daily: 7,
    weekly: 4,
    monthly: 6,
};

/// What `apply` is asked to do.
#[derive(Debug, Clone, Copy)]
pub struct PruneRequest<'a> {
    /// The restic repository directory.
    pub repository: &'a Path,
    /// The file that holds the repository password.
    pub password_file: &'a Path,
    /// Whether backup.sh found a restic process on this host (`pgrep -x restic`). Then a lock may belong to it, and no lock is forced.
    pub restic_running: bool,
}

/// The line of `hobnix backup-prune plan`: `tmp_files<TAB>count`, the leftover files `apply` would delete.
///
/// # Errors
/// Failed when the `data` folder of the repository is not a folder (a link to one does not count) or cannot be read.
pub fn plan_lines(repository: &Path) -> Result<Vec<String>> {
    let found = tmp_files::find(&repository.join("data"))
        .map_err(|cause| Error::failed("cannot read the data folder").because(cause))?;
    Ok(vec![format!("tmp_files\t{}", found.len())])
}

/// Deletes the leftover files, clears stale locks, then applies the retention and prunes. Lines for the caller, in the order they
/// happen: `tmp_deleted<TAB>count`, `tmp_failed<TAB>count`, `unlock_all<TAB>yes|no` (whether locks were removed by force),
/// `forget<TAB>start`, `forget<TAB>done`. Each goes to `machine` when it is true. The output of restic goes to `restic_text`, line by
/// line, while it runs.
///
/// # Errors
/// Refused before anything is changed: the folder is not a restic repository (no `config` file, no `data` folder) or the password
/// file is not a file. Failed after that: restic ends with an error (the files are deleted by then, and `tmp_deleted` was given).
pub fn apply(
    host: &Host,
    request: &PruneRequest<'_>,
    machine: &mut dyn FnMut(&str),
    restic_text: &mut dyn FnMut(&str),
) -> Result<()> {
    let is_file = |path: &Path| fs::metadata(path).is_ok_and(|meta| meta.is_file());
    if !is_file(&request.repository.join("config")) {
        return Err(Error::refused("not a restic repository: no config file"));
    }
    if !is_file(request.password_file) {
        return Err(Error::refused("the password file is not a file"));
    }
    let data = request.repository.join("data");
    let found = tmp_files::find(&data)
        .map_err(|cause| Error::refused("cannot read the data folder").because(cause))?;

    let removed = tmp_files::remove(&found);
    machine(&format!("tmp_deleted\t{}", removed.deleted));
    machine(&format!("tmp_failed\t{}", removed.failed));

    let restic = host.restic_prune();
    let (repository, password_file) = (request.repository, request.password_file);
    // a failed unlock or list is not an error: restic then reports what is wrong in the call that follows
    let unlocked = restic.unlock(repository, password_file, false);
    let has_locks = restic
        .locks(repository, password_file)
        .is_ok_and(|answer| answer.iter().any(|byte| *byte != b'\n'));
    let force = has_locks && !request.restic_running;
    if force {
        let forced = restic.unlock(repository, password_file, true);
        drop(forced);
    }
    drop(unlocked);
    machine(&format!("unlock_all\t{}", if force { "yes" } else { "no" }));

    machine("forget\tstart");
    restic
        .forget_and_prune(repository, password_file, RETENTION, restic_text)
        .map_err(|cause| Error::failed("restic forget --prune failed").because(cause))?;
    machine("forget\tdone");
    Ok(())
}
