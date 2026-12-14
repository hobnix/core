//! The system side of the volume backup: Incus, mount, restic. A trait, so the tests use a fake.

use crate::system::{
    Config, ResticBackup, ResticRepository, ResticRestore, SystemError, VolumeTools,
};
use crate::{Error, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// What to mount, read only, for restic to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MountSource {
    /// A ZFS snapshot, `<dataset>@<snapshot>`.
    ZfsSnapshot(String),
    /// A folder (the snapshot folder of a `dir` pool), bind mounted.
    BindDir(PathBuf),
}

/// One `restic backup` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResticCall<'a> {
    /// The restic repository directory.
    pub repo: &'a Path,
    /// The file holding the restic repository password.
    pub password_file: &'a Path,
    /// The host name the snapshot is saved under.
    pub host: &'a str,
    /// The tags to save the snapshot with.
    pub tags: Vec<String>,
    /// The directory to back up.
    pub path: PathBuf,
}

/// A new volume to write into: what to mount read and write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WritableSource {
    /// A ZFS dataset, mounted with `mount -t zfs`.
    ZfsDataset(String),
}

/// A restic repository: a directory, or a file with its address (the off-site repository).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repository {
    /// The repository directory (`-r`).
    Directory(PathBuf),
    /// A file holding the repository address (`--repository-file`).
    AddressFile(PathBuf),
}

impl Repository {
    pub(crate) fn as_restic(&self) -> ResticRepository<'_> {
        match self {
            Repository::Directory(path) => ResticRepository::Directory(path),
            Repository::AddressFile(path) => ResticRepository::AddressFile(path),
        }
    }
}

/// One `restic restore` of a folder of a snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreCall<'a> {
    /// The repository to read.
    pub repository: &'a Repository,
    /// The file holding the restic repository password.
    pub password_file: &'a Path,
    /// `<snapshot id>:<folder in the snapshot>`.
    pub source: String,
    /// The directory to restore into.
    pub target: &'a Path,
}

/// Everything the volume backup does to the machine.
pub trait VolumeHost {
    /// `incus query <path>`, parsed.
    ///
    /// # Errors
    /// `Failed` when `incus` cannot be run or answers with an error or not with JSON.
    fn incus_query(&self, path: &str) -> Result<serde_json::Value>;
    /// `incus <args>`.
    ///
    /// # Errors
    /// `Failed` when `incus` cannot be run or ends with an error.
    fn incus(&self, args: &[&str]) -> Result<()>;
    /// Whether something is mounted at `dir`.
    fn is_mounted(&self, dir: &Path) -> bool;
    /// Mount read only; creates `dir` first.
    ///
    /// # Errors
    /// `Failed` when the directory cannot be made or the mount fails.
    fn mount_read_only(&self, source: &MountSource, dir: &Path) -> Result<()>;
    /// Unmount `dir`.
    ///
    /// # Errors
    /// `Failed` when the unmount fails.
    fn unmount(&self, dir: &Path) -> Result<()>;
    /// `restic backup`; its output goes to stderr (stdout carries the lines of the command).
    ///
    /// # Errors
    /// `Failed` when `restic` cannot be run or ends with an error.
    fn restic_backup(&self, call: &ResticCall<'_>) -> Result<()>;
    /// Mount read and write; creates `dir` first.
    ///
    /// # Errors
    /// `Failed` when the directory cannot be made or the mount fails.
    fn mount_writable(&self, source: &WritableSource, dir: &Path) -> Result<()>;
    /// `restic snapshots --json --tag <tag>`: the answer as text.
    ///
    /// # Errors
    /// `Failed` when `restic` cannot be run or ends with an error.
    fn restic_snapshots(
        &self,
        repository: &Repository,
        password_file: &Path,
        tag: &str,
    ) -> Result<String>;
    /// `restic restore`; its output goes to stderr (stdout carries the lines of the command).
    ///
    /// # Errors
    /// `Failed` when `restic` cannot be run or ends with an error.
    fn restic_restore(&self, call: &RestoreCall<'_>) -> Result<()>;
}

/// The real machine: the programs and the mount table are the system layer's.
#[derive(Debug)]
pub struct RealHost {
    tools: VolumeTools,
}

impl RealHost {
    /// The machine as `config` names its programs (`HS_INCUS` for the Incus client).
    pub fn new(config: &Config) -> RealHost {
        RealHost {
            tools: VolumeTools::new(config),
        }
    }
}

impl VolumeHost for RealHost {
    fn incus_query(&self, path: &str) -> Result<serde_json::Value> {
        Ok(self.tools.incus_query(path)?)
    }

    fn incus(&self, args: &[&str]) -> Result<()> {
        Ok(self.tools.incus(args)?)
    }

    fn is_mounted(&self, dir: &Path) -> bool {
        self.tools.is_mounted(dir)
    }

    fn mount_read_only(&self, source: &MountSource, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir).map_err(|error| Error::failed(format!("mount point: {error}")))?;
        let mounted: std::result::Result<(), SystemError> = match source {
            MountSource::ZfsSnapshot(name) => self.tools.mount_zfs_snapshot(name, dir),
            MountSource::BindDir(src) => self.tools.mount_bind_read_only(src, dir),
        };
        Ok(mounted?)
    }

    fn unmount(&self, dir: &Path) -> Result<()> {
        Ok(self.tools.unmount(dir)?)
    }

    fn restic_backup(&self, call: &ResticCall<'_>) -> Result<()> {
        Ok(self.tools.restic_backup(&ResticBackup {
            repo: call.repo,
            password_file: call.password_file,
            host: call.host,
            tags: &call.tags,
            path: &call.path,
        })?)
    }

    fn mount_writable(&self, source: &WritableSource, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir).map_err(|error| Error::failed(format!("mount point: {error}")))?;
        let WritableSource::ZfsDataset(name) = source;
        Ok(self.tools.mount_zfs_dataset(name, dir)?)
    }

    fn restic_snapshots(
        &self,
        repository: &Repository,
        password_file: &Path,
        tag: &str,
    ) -> Result<String> {
        let answer = self
            .tools
            .restic_snapshots(repository.as_restic(), password_file, tag)?;
        String::from_utf8(answer).map_err(|error| {
            Error::failed("restic snapshots: the answer is not text").because(error)
        })
    }

    fn restic_restore(&self, call: &RestoreCall<'_>) -> Result<()> {
        Ok(self.tools.restic_restore(&ResticRestore {
            repository: call.repository.as_restic(),
            password_file: call.password_file,
            source: &call.source,
            target: call.target,
        })?)
    }
}
