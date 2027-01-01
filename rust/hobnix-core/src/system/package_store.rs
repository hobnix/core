//! The writes of a package install (`install` of `scripts/pkg_repo.py`): the folder a copy is staged in, the swap with the installed
//! one (the old copy kept in `previous/` for a rollback), `installed.toml` and the events file. The checks of the staged copy are not
//! here: `pkg.py stage-check` has them.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::package_folder::remove_all;
use std::fmt;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use toml::{Table, Value};

mod record;

#[cfg(test)]
mod tests;

/// What `installed.toml` says of the package that was just installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageRecord {
    /// The version of the release.
    pub version: String,
    /// The repository it came from.
    pub repository: String,
    /// The commit of the release.
    pub commit: String,
    /// The tag of the release.
    pub tag: String,
}

/// The installed packages of this machine, for writing.
pub trait PackageStore: fmt::Debug + Send + Sync {
    /// Read. The repository the copy in `current/` was installed from; None without a copy or without a record that says.
    ///
    /// # Errors
    /// None today.
    fn installed_from(&self, name: &str) -> Result<Option<String>, SystemError>;

    /// Read. Where a new copy of `name` is staged; nothing is made or removed.
    fn staging_folder(&self, name: &str) -> PathBuf;

    /// Read. The folder of the installed copies, `current/`.
    fn current_folder(&self) -> PathBuf;

    /// Change. Removes a staged copy and makes `current/`, ready for a new one.
    ///
    /// # Errors
    /// When `current/` cannot be made.
    fn clear_staging(&self, name: &str) -> Result<(), SystemError>;

    /// Change. Puts the staged copy in the place of the installed one, which is kept in `previous/` with its record, and writes the
    /// new record to `installed.toml` (what was applied stays). True when the record or the manifest differ from the installed
    /// ones, so that a running service must start again (`pkg_stamp` of pkg.sh).
    ///
    /// # Errors
    /// When a folder cannot be moved or a file cannot be written.
    fn put_in_place(&self, name: &str, record: &PackageRecord) -> Result<bool, SystemError>;

    /// Change. Writes the events file of the package; None removes it.
    ///
    /// # Errors
    /// When the file cannot be written or removed.
    fn write_events(&self, name: &str, text: Option<&str>) -> Result<(), SystemError>;

    /// Read. Whether a repository may be added from a local path (`HS_PKG_ALLOW_LOCAL=1`, for tests).
    fn allows_local_repositories(&self) -> bool;

    /// Read. The manifest of the installed copy of `name`, empty when it cannot be read; None when there is no copy.
    ///
    /// # Errors
    /// None today.
    fn installed_manifest(&self, name: &str) -> Result<Option<String>, SystemError>;

    /// Change. Removes the installed copy, its events file and its record in `installed.toml`.
    ///
    /// # Errors
    /// When a folder or a file cannot be removed or written.
    fn remove_package(&self, name: &str) -> Result<(), SystemError>;

    /// Change. Takes the name out of `capabilities-on` and `capabilities-off`.
    ///
    /// # Errors
    /// When a list cannot be written.
    fn forget_marks(&self, name: &str) -> Result<(), SystemError>;

    /// Change. Writes `repos.toml`, the list of the added repositories.
    ///
    /// # Errors
    /// When the file cannot be written.
    fn write_repositories(&self, text: &str) -> Result<(), SystemError>;

    /// Change. Writes the allowed signers of an added repository.
    ///
    /// # Errors
    /// When the file cannot be written.
    fn write_signers(&self, name: &str, text: &str) -> Result<(), SystemError>;

    /// Change. Removes what is kept of an added repository: its clone, its index, its cache and its key.
    ///
    /// # Errors
    /// When the key cannot be removed.
    fn forget_repository(&self, name: &str) -> Result<(), SystemError>;
}

/// The [`PackageStore`] of this machine.
#[derive(Debug)]
pub(crate) struct PackageStoreFiles {
    /// `<state>/packages`.
    packages: PathBuf,
    events: PathBuf,
    allows_local: bool,
}

impl PackageStoreFiles {
    pub(crate) fn new(config: &Config) -> PackageStoreFiles {
        let events = config
            .filled("HS_PKG_EVENTS_DIR")
            .map_or_else(|| config.state_folder().join("pkg-events"), PathBuf::from);
        PackageStoreFiles {
            packages: config.state_folder().join("packages"),
            events,
            allows_local: config.filled("HS_PKG_ALLOW_LOCAL") == Some("1"),
        }
    }

    fn current(&self, name: &str) -> PathBuf {
        self.packages.join("current").join(name)
    }

    /// The tables of `installed.toml`; a file that is not there or does not parse says nothing (`installed()` of pkg.py).
    fn records(&self) -> Table {
        fs::read_to_string(self.packages.join("installed.toml"))
            .ok()
            .and_then(|text| text.parse::<Table>().ok())
            .and_then(|mut file| match file.remove("package") {
                Some(Value::Table(packages)) => Some(packages),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// Moves the installed copy to `previous/<name>@<commit>`, the only one kept, and its record beside it.
    fn keep_previous(&self, name: &str, old: &Table) -> std::io::Result<()> {
        let previous = self.packages.join("previous");
        fs::create_dir_all(&previous)?;
        let of_this = format!("{name}@");
        for entry in fs::read_dir(&previous)?.filter_map(Result::ok) {
            if entry.file_name().to_string_lossy().starts_with(&of_this) {
                remove_all(&entry.path());
            }
        }
        let commit = old
            .get("commit")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let short: String = commit.chars().take(12).collect();
        fs::rename(self.current(name), previous.join(format!("{name}@{short}")))?;
        let entry = serde_json::to_string(old)?;
        fs::write(previous.join(format!("{name}.entry.json")), entry)
    }

    fn swap(&self, name: &str, new: &PackageRecord) -> std::io::Result<bool> {
        let mut records = self.records();
        let old = match records.get(name) {
            Some(Value::Table(table)) => table.clone(),
            _ => Table::new(),
        };
        let new_record = record::of(new, &old);
        let manifest = |folder: PathBuf| fs::read(folder.join("package.toml")).ok();
        let is_changed = new_record != old
            || manifest(self.current(name)) != manifest(self.staging_folder(name));
        if self.current(name).is_dir() {
            self.keep_previous(name, &old)?;
        }
        fs::rename(self.staging_folder(name), self.current(name))?;
        records.insert(name.to_string(), Value::Table(new_record));
        replace(
            &self.packages.join("installed.toml"),
            &record::text(&records),
        )?;
        Ok(is_changed)
    }

    fn events_file(&self, name: &str, text: Option<&str>) -> std::io::Result<()> {
        let file = self.events.join(format!("{name}.tsv"));
        let Some(text) = text else {
            return match fs::remove_file(&file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        };
        fs::create_dir_all(&self.events)?;
        replace(&file, text)
    }
}

/// Writes `text` beside `file` and renames it into place, readable by everyone.
fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    let mut beside = file.as_os_str().to_owned();
    beside.push(".new");
    let beside = PathBuf::from(beside);
    let mut new = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(&beside)?;
    new.write_all(text.as_bytes())?;
    fs::set_permissions(&beside, fs::Permissions::from_mode(0o644))?;
    fs::rename(&beside, file)
}

fn failure(action: &'static str, object: &Path, error: std::io::Error) -> SystemError {
    SystemError::new(
        SystemName::Packages,
        action,
        object.display().to_string(),
        SystemErrorKind::Refused,
    )
    .because(error)
}

impl PackageStore for PackageStoreFiles {
    fn installed_from(&self, name: &str) -> Result<Option<String>, SystemError> {
        if !self.current(name).is_dir() {
            return Ok(None);
        }
        let records = self.records();
        let repository = records
            .get(name)
            .and_then(|record| record.get("repo"))
            .and_then(Value::as_str)
            .filter(|repository| !repository.is_empty());
        Ok(repository.map(str::to_string))
    }

    fn staging_folder(&self, name: &str) -> PathBuf {
        self.packages.join("current").join(format!(".new-{name}"))
    }

    fn current_folder(&self) -> PathBuf {
        self.packages.join("current")
    }

    fn clear_staging(&self, name: &str) -> Result<(), SystemError> {
        let staged = self.staging_folder(name);
        if fs::symlink_metadata(&staged).is_ok() {
            remove_all(&staged);
        }
        fs::create_dir_all(self.packages.join("current"))
            .map_err(|error| failure("make the folder of", &staged, error))
    }

    fn put_in_place(&self, name: &str, record: &PackageRecord) -> Result<bool, SystemError> {
        self.swap(name, record)
            .map_err(|error| failure("install", &self.current(name), error))
    }

    fn write_events(&self, name: &str, text: Option<&str>) -> Result<(), SystemError> {
        self.events_file(name, text)
            .map_err(|error| failure("write the events of", &self.events.join(name), error))
    }

    fn allows_local_repositories(&self) -> bool {
        self.allows_local
    }

    fn installed_manifest(&self, name: &str) -> Result<Option<String>, SystemError> {
        let copy = self.current(name);
        Ok(copy
            .is_dir()
            .then(|| fs::read_to_string(copy.join("package.toml")).unwrap_or_default()))
    }

    fn remove_package(&self, name: &str) -> Result<(), SystemError> {
        let copy = self.current(name);
        remove_all(&copy);
        if copy.exists() {
            return Err(failure("remove", &copy, std::io::ErrorKind::Other.into()));
        }
        self.write_events(name, None)?;
        let mut records = self.records();
        records.remove(name);
        let file = self.packages.join("installed.toml");
        replace(&file, &record::text(&records)).map_err(|error| failure("write", &file, error))
    }

    fn forget_marks(&self, name: &str) -> Result<(), SystemError> {
        let Some(state) = self.packages.parent() else {
            return Ok(());
        };
        for list in ["capabilities-on", "capabilities-off"] {
            let file = state.join(list);
            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };
            let mut left = text
                .lines()
                .filter(|line| *line != name)
                .collect::<Vec<_>>()
                .join("\n");
            if !left.is_empty() {
                left.push('\n');
            }
            if left != text {
                replace(&file, &left).map_err(|error| failure("write", &file, error))?;
            }
        }
        Ok(())
    }

    fn write_repositories(&self, text: &str) -> Result<(), SystemError> {
        let file = self.packages.join("repos.toml");
        fs::create_dir_all(&self.packages)
            .and_then(|()| replace(&file, text))
            .map_err(|error| failure("write", &file, error))
    }

    fn write_signers(&self, name: &str, text: &str) -> Result<(), SystemError> {
        let keys = self.packages.join("keys");
        let file = keys.join(format!("{name}.signers"));
        fs::create_dir_all(&keys)
            .and_then(|()| replace(&file, text))
            .map_err(|error| failure("write", &file, error))
    }

    fn forget_repository(&self, name: &str) -> Result<(), SystemError> {
        for folder in ["repos", "index", "index-cache"] {
            remove_all(&self.packages.join(folder).join(name));
        }
        let key = self.packages.join("keys").join(format!("{name}.signers"));
        match fs::remove_file(&key) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(failure("remove", &key, error))
            }
            _ => Ok(()),
        }
    }
}
