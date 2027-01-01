//! `pkg fetch` of one repository (`fetch_index` and `fetch` of `scripts/pkg_repo.py`): the signed index is downloaded, checked and kept
//! only when its serial does not go back, and the clone gets the commits it names. It holds the lock file the script holds, so that a
//! fetch by `hs pkg` and one by the core never write at once.

mod download;
mod git;
mod index;

use super::tags;
use super::{CatalogFiles, CatalogRepository, Verdict};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// The index fetch, the clone and the fetches of commits take at most this many times the limit of one `git` call, and a minute.
const LOCK_FACTOR: u32 = 3;
const LOCK_POLL: Duration = Duration::from_millis(200);

/// A repository as a fetch needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRepository {
    /// What the catalog needs to know of it.
    pub described: CatalogRepository,
    /// The address of its git repository.
    pub url: String,
    /// The address of its signed index; None for a repository of release tags.
    pub index_address: Option<String>,
}

/// What a fetch found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Synced {
    /// The newest release: a tag, or `serial-<n>` for a repository with an index.
    pub tag: String,
    /// The commit of the tag; empty for an index, which names a commit for each package.
    pub commit: String,
    /// What is not as it should be although the fetch succeeded, one sentence each.
    pub warnings: Vec<String>,
}

pub(super) fn sync(
    files: &CatalogFiles,
    repository: &RemoteRepository,
) -> Result<Verdict<Synced>, SystemError> {
    match &repository.index_address {
        Some(address) => index::fetch(files, repository, address),
        None => tagged(files, repository),
    }
}

/// A repository without an index: the clone, then its newest tag that verifies.
fn tagged(
    files: &CatalogFiles,
    repository: &RemoteRepository,
) -> Result<Verdict<Synced>, SystemError> {
    let name = &repository.described.name;
    let clone = files.state.join("repos").join(name);
    if let Verdict::Refused(reason) = git::update_clone(files, &clone, &repository.url)? {
        return Ok(Verdict::Refused(reason));
    }
    let signers = files.signers(&repository.described);
    let tag = match tags::verified(files, &clone, name, signers.as_deref())? {
        Verdict::Accepted(tag) => tag,
        Verdict::Refused(reason) => return Ok(Verdict::Refused(reason)),
    };
    let Some(commit) = git::commit_of_tag(files, &clone, &tag)? else {
        return Ok(Verdict::Refused(format!(
            "{name}: the commit of {tag} cannot be read"
        )));
    };
    Ok(Verdict::Accepted(Synced {
        tag,
        commit,
        warnings: Vec::new(),
    }))
}

/// The folder of the index of a repository.
fn index_folder(files: &CatalogFiles, name: &str) -> PathBuf {
    files.state.join("index").join(name)
}

/// The lock of a repository (`index/<name>/.lock`), held until the returned file is dropped.
fn lock(files: &CatalogFiles, name: &str) -> Result<Verdict<File>, SystemError> {
    let folder = index_folder(files, name);
    fs::create_dir_all(&folder).map_err(|error| write_failure(&folder, error))?;
    let path = folder.join(".lock");
    let file = File::create(&path).map_err(|error| write_failure(&path, error))?;
    let wait = files
        .lock_wait
        .unwrap_or_else(|| files.git_limit.saturating_mul(LOCK_FACTOR) + Duration::from_mins(1));
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Verdict::Accepted(file)),
            Err(TryLockError::WouldBlock) if start.elapsed() < wait => thread::sleep(LOCK_POLL),
            Err(TryLockError::WouldBlock) => {
                return Ok(Verdict::Refused(format!(
                    "{name}: another pkg fetch is running (waited {} s); try again in a minute",
                    wait.as_secs()
                )));
            }
            Err(TryLockError::Error(error)) => return Err(write_failure(&path, error)),
        }
    }
}

fn write_failure(path: &Path, error: std::io::Error) -> SystemError {
    SystemError::new(
        SystemName::Packages,
        "fetch into",
        path.display().to_string(),
        SystemErrorKind::Refused,
    )
    .because(error)
}
