//! The files of a package that a repository's signed index vouches for (ADR 0036 SA1): `read_at` of `scripts/pkg_repo.py`. The folder of an index package
//! is the one the index names by commit, path and tree hash: it is listed (`git ls-tree`), checked before a file is read, read blob by blob, hashed, and
//! only when the hash is the one of the signed index is a file of it given out, or the folder kept in `index-cache/` for the next read. Nothing of an
//! unverified folder is ever returned. A read never fetches: a commit that is not in the clone is refused, `hs pkg fetch` gets it.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::package_catalog::Verdict;
use super::program::Program;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

mod cache;
pub(super) use cache::remove_all;
mod git;
mod hash;
mod listing;
mod tagged;

#[cfg(test)]
mod interchange;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_support;

/// The default time limit of one `git` call.
const GIT_LIMIT: Duration = Duration::from_mins(3);
/// How much of the listing is kept: more than the files may have names for.
const LISTING_LIMIT: usize = 8 << 20;

/// What a signed index names for one package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackagePin {
    /// The repository.
    pub repository: String,
    /// The commit, 40 hex digits.
    pub commit: String,
    /// The folder of the package in the commit.
    pub path: String,
    /// `sha256:<hex>` of the files.
    pub tree: String,
}

/// The files of the packages of the repositories.
pub trait PackageFolders: fmt::Debug + Send + Sync {
    /// Read. The bytes of `file` of the verified folder; `limit` refuses a larger file before it is read. A folder that does not match its tree hash,
    /// a file that is not there or too large, a name that leaves the folder, a commit that is not in the clone: `Refused` with the reason.
    ///
    /// # Errors
    /// `NotFound` when `git` is needed and missing, `TimedOut` or `Exited` when it does not finish.
    fn read(
        &self,
        pin: &PackagePin,
        file: &str,
        limit: Option<usize>,
    ) -> Result<Verdict<Vec<u8>>, SystemError>;

    /// Read. The bytes of `file` of the package folder `path` at a release tag of a repository without an index (the tag is the one the catalog
    /// verified): `git show <tag>:<path>/<file>`, a larger file than `limit` refused before it is read. Same refusals for a name that leaves the
    /// folder and for a file that is not there.
    ///
    /// # Errors
    /// `NotFound` when `git` is needed and missing, `TimedOut` or `Exited` when it does not finish.
    fn read_tagged(
        &self,
        repository: &str,
        tag: &str,
        path: &str,
        file: &str,
        limit: Option<usize>,
    ) -> Result<Verdict<Vec<u8>>, SystemError>;

    /// Read. The commit a release tag of a repository without an index stands for (`git rev-list -n 1 <tag>`); None when the clone has no
    /// such tag.
    ///
    /// # Errors
    /// `NotFound` when `git` is needed and missing, `TimedOut` or `Exited` when it does not finish.
    fn commit_of(&self, repository: &str, tag: &str) -> Result<Option<String>, SystemError>;

    /// Change. Writes the files of the verified folder into `into`, which must not be there yet: files 0444 or 0555, folders 0755, so
    /// that nothing a user can write is ever run as root (`extract` of `pkg_repo.py`). Refused as [`PackageFolders::read`] refuses;
    /// nothing is left behind then.
    ///
    /// # Errors
    /// As [`PackageFolders::read`]; `Failed` when the folder cannot be written.
    fn stage(&self, pin: &PackagePin, into: &Path) -> Result<Verdict<()>, SystemError>;
}

/// The [`PackageFolders`] of this machine.
#[derive(Debug)]
pub(crate) struct GitFolders {
    state: PathBuf,
    git: git::GitRunner,
}

impl GitFolders {
    pub(crate) fn new(config: &Config) -> GitFolders {
        let time_limit = config
            .text("HS_PKG_GIT_TIMEOUT")
            .and_then(|text| text.trim().parse::<f64>().ok())
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
            .map_or(GIT_LIMIT, Duration::from_secs_f64);
        let program: Option<Program> = config.program("git");
        GitFolders {
            state: config.state_folder().join("packages"),
            git: git::GitRunner {
                program,
                search_path: config.search_path().to_os_string(),
                home: config.text("HOME").map(OsString::from),
                time_limit,
            },
        }
    }

    fn clone_of(&self, repository: &str) -> PathBuf {
        self.state.join("repos").join(repository)
    }

    /// The checked listing of the package folder in the commit; Refused with the reason when it is not there or not allowed.
    fn listed(
        &self,
        pin: &PackagePin,
        clone: &Path,
    ) -> Result<Verdict<Vec<listing::Entry>>, SystemError> {
        let name = &pin.repository;
        let short = pin.commit.get(..12).unwrap_or(&pin.commit);
        let spec = format!("{}^{{commit}}", pin.commit);
        if !clone.is_dir()
            || self
                .git
                .run(clone, &["cat-file", "-e", &spec], 0)?
                .is_none()
        {
            return Ok(Verdict::Refused(format!(
                "{name}: the commit {short} is not in the local clone yet (hs pkg fetch)"
            )));
        }
        let folder = format!("{}:{}", pin.commit, pin.path);
        let Some(output) = self
            .git
            .run(
                clone,
                &["ls-tree", "-r", "-l", "-z", &folder],
                LISTING_LIMIT,
            )?
            .filter(|output| !output.is_cut)
        else {
            return Ok(Verdict::Refused(format!(
                "{name}: the folder {} is not in the commit {short}",
                pin.path
            )));
        };
        Ok(match listing::parse(&output.stdout) {
            Err(reason) => Verdict::Refused(format!("{name}: {reason}")),
            Ok(entries) => match listing::problem(&entries) {
                Some(reason) => Verdict::Refused(format!("{name}: {reason}")),
                None => Verdict::Accepted(entries),
            },
        })
    }

    /// The files of the commit at the path, checked against the tree hash; Refused with the reason when they are not what the index names.
    fn extracted(&self, pin: &PackagePin) -> Result<Verdict<Files>, SystemError> {
        let name = &pin.repository;
        let clone = self.clone_of(name);
        let entries = match self.listed(pin, &clone)? {
            Verdict::Accepted(entries) => entries,
            Verdict::Refused(reason) => return Ok(Verdict::Refused(reason)),
        };
        let mut files = Vec::with_capacity(entries.len());
        for entry in entries {
            let wanted = usize::try_from(entry.size).unwrap_or(usize::MAX);
            let blob = self
                .git
                .run(
                    &clone,
                    &["cat-file", "blob", &entry.id],
                    wanted.saturating_add(1),
                )?
                .filter(|got| !got.is_cut && got.stdout.len() == wanted);
            let Some(blob) = blob else {
                return Ok(Verdict::Refused(format!(
                    "{name}: {} cannot be read from the commit",
                    entry.path
                )));
            };
            files.push((entry, blob.stdout));
        }
        let hashed: Vec<hash::HashedFile<'_>> = files
            .iter()
            .map(|(entry, content)| hash::HashedFile {
                path: &entry.path,
                is_executable: entry.is_executable(),
                content,
            })
            .collect();
        let got = hash::tree_hash(&hashed);
        if got != pin.tree {
            return Ok(Verdict::Refused(format!(
                "{name}: the files at the pinned commit do not match the tree hash in the signed index ({}, expected {}); nothing was installed",
                got.get(..19).unwrap_or(&got),
                pin.tree.get(..19).unwrap_or(&pin.tree)
            )));
        }
        Ok(Verdict::Accepted(files))
    }
}

/// The files of a package folder with what git says of each.
type Files = Vec<(listing::Entry, Vec<u8>)>;

/// The path of a file below the folder, None when the name leaves it (`..`, absolute, a backslash, a drive letter).
fn inside(file: &str) -> bool {
    let drive = file.as_bytes().get(..2).is_some_and(|start| {
        start.first().is_some_and(u8::is_ascii_alphabetic) && start.get(1) == Some(&b':')
    });
    !(file.is_empty()
        || file.starts_with('/')
        || file.contains('\\')
        || file.split('/').any(|part| part == "..")
        || drive)
}

/// Whether the folder of a package may be named in a path of `git`: letters, digits and `._/-`, no `..` part.
fn path_allowed(path: &str) -> bool {
    !path.is_empty()
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._/-".contains(&byte))
        && !path.split('/').any(|part| part == "..")
}

/// A file of a folder that was checked and kept; the name is resolved, so a link cannot lead out of the folder.
fn read_kept(name: &str, base: &Path, file: &str, limit: Option<usize>) -> Verdict<Vec<u8>> {
    let missing = || Verdict::Refused(format!("{name}: {file} is not in the package"));
    let (Ok(root), Ok(full)) = (base.canonicalize(), base.join(file).canonicalize()) else {
        return missing();
    };
    if !full.starts_with(&root) {
        return Verdict::Refused(format!("{name}: '{file}' is outside the package folder"));
    }
    let too_big =
        |most: usize| Verdict::Refused(format!("{name}: {file} is larger than {most} bytes"));
    let Ok(opened) = fs::File::open(&full) else {
        return missing();
    };
    let Ok(meta) = opened.metadata() else {
        return missing();
    };
    if let Some(limit) = limit
        && meta.len() > limit as u64
    {
        return too_big(limit);
    }
    let mut data = Vec::new();
    let reach = limit.map_or(u64::MAX, |limit| (limit as u64).saturating_add(1));
    if opened.take(reach).read_to_end(&mut data).is_err() {
        return missing();
    }
    match limit {
        Some(limit) if data.len() > limit => too_big(limit),
        _ => Verdict::Accepted(data),
    }
}

impl PackageFolders for GitFolders {
    fn stage(&self, pin: &PackagePin, into: &Path) -> Result<Verdict<()>, SystemError> {
        if !path_allowed(&pin.path) {
            return Ok(Verdict::Refused(format!(
                "{}: the path '{}' in index.toml is not allowed",
                pin.repository, pin.path
            )));
        }
        let files = match self.extracted(pin)? {
            Verdict::Accepted(files) => files,
            Verdict::Refused(reason) => return Ok(Verdict::Refused(reason)),
        };
        let kept: Vec<(&listing::Entry, &[u8])> = files
            .iter()
            .map(|(entry, content)| (entry, content.as_slice()))
            .collect();
        if let Err(error) = cache::write_files(into, &kept) {
            remove_all(into);
            return Err(SystemError::new(
                SystemName::Packages,
                "stage the package",
                into.display().to_string(),
                SystemErrorKind::Refused,
            )
            .because(error));
        }
        Ok(Verdict::Accepted(()))
    }

    fn read(
        &self,
        pin: &PackagePin,
        file: &str,
        limit: Option<usize>,
    ) -> Result<Verdict<Vec<u8>>, SystemError> {
        let name = &pin.repository;
        if !inside(file) {
            return Ok(Verdict::Refused(format!(
                "{name}: '{file}' is outside the package folder"
            )));
        }
        if !path_allowed(&pin.path) {
            return Ok(Verdict::Refused(format!(
                "{name}: the path '{}' in index.toml is not allowed",
                pin.path
            )));
        }
        let cached = cache::folder(&self.state, name, &pin.commit, &pin.path);
        if cache::is_valid(&cached, &pin.tree) {
            return Ok(read_kept(name, &cached.join("pkg"), file, limit));
        }
        let files = match self.extracted(pin)? {
            Verdict::Accepted(files) => files,
            Verdict::Refused(reason) => return Ok(Verdict::Refused(reason)),
        };
        let kept: Vec<(&listing::Entry, &[u8])> = files
            .iter()
            .map(|(entry, content)| (entry, content.as_slice()))
            .collect();
        // a state folder that cannot be written only means no cache: the answer is the same
        let stored = cache::store(&cached, &pin.tree, &kept);
        if stored.is_ok() {
            return Ok(read_kept(name, &cached.join("pkg"), file, limit));
        }
        Ok(
            match files.iter().find(|(entry, _content)| entry.path == file) {
                None => Verdict::Refused(format!("{name}: {file} is not in the package")),
                Some((_entry, content)) => match limit {
                    Some(limit) if content.len() > limit => {
                        Verdict::Refused(format!("{name}: {file} is larger than {limit} bytes"))
                    }
                    _ => Verdict::Accepted(content.clone()),
                },
            },
        )
    }

    fn commit_of(&self, repository: &str, tag: &str) -> Result<Option<String>, SystemError> {
        let clone = self.clone_of(repository);
        if !clone.is_dir() || tag.starts_with('-') {
            return Ok(None);
        }
        let printed = self.git.run(&clone, &["rev-list", "-n", "1", tag], 128)?;
        Ok(printed
            .filter(|output| !output.is_cut)
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .map(|text| text.trim().to_string()))
    }

    fn read_tagged(
        &self,
        repository: &str,
        tag: &str,
        path: &str,
        file: &str,
        limit: Option<usize>,
    ) -> Result<Verdict<Vec<u8>>, SystemError> {
        if !inside(file) {
            return Ok(Verdict::Refused(format!(
                "{repository}: '{file}' is outside the package folder"
            )));
        }
        if !path_allowed(path) || tag.starts_with('-') || tag.contains(':') {
            return Ok(Verdict::Refused(format!(
                "{repository}: the path '{path}' in index.toml is not allowed"
            )));
        }
        let spec = format!("{tag}:{path}/{file}");
        tagged::read(
            &self.git,
            &self.clone_of(repository),
            repository,
            &spec,
            file,
            limit,
        )
    }
}
