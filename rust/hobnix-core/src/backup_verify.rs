//! `hs backup verify` (#1443): `restic check --read-data-subset=10%` on the local backup repository. It only reads (restic takes a shared
//! lock) and changes nothing. scripts/backup.sh keeps the steps, the mount and the messages; restic's own text goes to the caller while it
//! runs.
//!
//! The error says whether restic ran: [`Error::Refused`] before it started (backup.sh then runs its own check), [`Error::Failed`] after
//! it was called (backup.sh ends with a failure and never runs a second check).

#[cfg(test)]
mod tests;

use crate::Result;
use crate::error::Error;
use crate::system::Host;
use std::fs;
use std::path::Path;

/// The part of the stored data `hs backup verify` reads, in percent.
pub const DATA_SUBSET_PERCENT: u32 = 10;

/// What `run` is asked to check.
#[derive(Debug, Clone, Copy)]
pub struct VerifyRequest<'a> {
    /// The restic repository directory.
    pub repository: &'a Path,
    /// The file that holds the repository password.
    pub password_file: &'a Path,
}

/// Checks the repository and reads a tenth of its data. Each line restic writes goes to `restic_text` while it runs.
///
/// # Errors
/// Refused before restic is called: the folder is not a restic repository (no `config` file) or the password file is not a file.
/// Failed after that: restic ends with an error, or is not there.
pub fn run(
    host: &Host,
    request: &VerifyRequest<'_>,
    restic_text: &mut dyn FnMut(&str),
) -> Result<()> {
    let is_file = |path: &Path| fs::metadata(path).is_ok_and(|meta| meta.is_file());
    if !is_file(&request.repository.join("config")) {
        return Err(Error::refused("not a restic repository: no config file"));
    }
    if !is_file(request.password_file) {
        return Err(Error::refused("the password file is not a file"));
    }
    host.restic_prune()
        .check_subset(
            request.repository,
            request.password_file,
            DATA_SUBSET_PERCENT,
            restic_text,
        )
        .map_err(|cause| Error::failed("restic check failed").because(cause))
}
