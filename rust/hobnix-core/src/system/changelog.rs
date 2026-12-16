//! The changelog of the checkout (ADR 0036 SA1): the entry files in `docs/changelog` and the guides in `docs` that an entry may point to.
//! It is what `folder` and `parse` of scripts/lib/changelog.py read.

use super::config::Config;
use super::error::SystemError;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// The changelog.
pub trait Changelog: fmt::Debug + Send + Sync {
    /// Read. The names of the files in the folder of the entries that end in `.toml`, in no order; none when the folder cannot be read.
    ///
    /// # Errors
    /// None today.
    fn entry_names(&self) -> Result<Vec<String>, SystemError>;

    /// Read. The text of one entry file; None when it is not a file, cannot be read or is not UTF-8. `name` has no folder in it.
    ///
    /// # Errors
    /// None today.
    fn entry_text(&self, name: &str) -> Result<Option<String>, SystemError>;

    /// Read. The text of the guide `docs/<name>.md`; None when it is not a file. A guide that cannot be read as text has no headings.
    ///
    /// # Errors
    /// None today.
    fn guide_text(&self, name: &str) -> Result<Option<String>, SystemError>;
}

/// The [`Changelog`] of this machine.
#[derive(Debug)]
pub(crate) struct ChangelogFiles {
    folder: PathBuf,
    guides: PathBuf,
}

impl ChangelogFiles {
    pub(crate) fn new(config: &Config) -> ChangelogFiles {
        ChangelogFiles {
            folder: config.changelog_folder(),
            guides: config.repo_folder().join("docs"),
        }
    }
}

/// A name that is a file name and nothing else: no folder, no `..`.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && name != "." && name != ".."
}

fn file_text(path: &Path) -> Option<String> {
    path.is_file()
        .then(|| fs::read_to_string(path).ok())
        .flatten()
}

impl Changelog for ChangelogFiles {
    fn entry_names(&self) -> Result<Vec<String>, SystemError> {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return Ok(Vec::new());
        };
        Ok(entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.strip_suffix(".toml").is_some())
            .collect())
    }

    fn entry_text(&self, name: &str) -> Result<Option<String>, SystemError> {
        Ok(is_plain_name(name)
            .then(|| file_text(&self.folder.join(name)))
            .flatten())
    }

    fn guide_text(&self, name: &str) -> Result<Option<String>, SystemError> {
        if !is_plain_name(name) {
            return Ok(None);
        }
        let path = self.guides.join(format!("{name}.md"));
        // a guide that is a file but not text is a guide without headings
        Ok(path
            .is_file()
            .then(|| fs::read_to_string(&path).unwrap_or_default()))
    }
}
