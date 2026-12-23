//! A file of a package at a release tag, for a repository without an index (`read_at` of `scripts/pkg_repo.py` for an entry that is not from an
//! index): `git cat-file -s` first when a limit is given, then `git show`. The tag is the one the catalog verified, so no tree hash is involved.

use super::git::GitRunner;
use super::listing::MAX_FILE_BYTES;
use crate::system::error::SystemError;
use crate::system::package_catalog::Verdict;
use std::path::Path;

/// The bytes of `spec` (`<tag>:<path>/<file>`); a file that is larger than `limit`, or than the cap of one file when there is none, is refused.
pub(super) fn read(
    git: &GitRunner,
    clone: &Path,
    repository: &str,
    spec: &str,
    file: &str,
    limit: Option<usize>,
) -> Result<Verdict<Vec<u8>>, SystemError> {
    let missing = || Verdict::Refused(format!("{repository}: {file} is not in the package"));
    let too_big =
        |most: usize| Verdict::Refused(format!("{repository}: {file} is larger than {most} bytes"));
    let cap = usize::try_from(MAX_FILE_BYTES).unwrap_or(usize::MAX);
    let most = limit.unwrap_or(cap);
    if !clone.is_dir() {
        return Ok(missing());
    }
    let size = git.run(clone, &["cat-file", "-s", spec], 32)?;
    let size = size
        .and_then(|printed| String::from_utf8(printed.stdout).ok())
        .and_then(|text| text.trim().parse::<usize>().ok());
    let Some(size) = size else {
        return Ok(missing());
    };
    if size > most {
        return Ok(too_big(most));
    }
    let shown = git
        .run(clone, &["show", spec], most.saturating_add(1))?
        .filter(|printed| !printed.is_cut && printed.stdout.len() == size);
    Ok(shown.map_or_else(missing, |printed| Verdict::Accepted(printed.stdout)))
}
