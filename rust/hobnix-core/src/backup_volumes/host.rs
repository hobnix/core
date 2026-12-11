//! The system side of the volume backup: Incus, mount, restic. A trait, so the tests use a fake.

use crate::{Error, Result};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
    pub repo: &'a Path,
    pub password_file: &'a Path,
    pub host: &'a str,
    pub tags: Vec<String>,
    pub path: PathBuf,
}

/// Everything the volume backup does to the machine.
pub trait VolumeHost {
    /// `incus query <path>`, parsed.
    fn incus_query(&self, path: &str) -> Result<serde_json::Value>;
    /// `incus <args>`.
    fn incus(&self, args: &[&str]) -> Result<()>;
    /// Whether something is mounted at `dir`.
    fn is_mounted(&self, dir: &Path) -> bool;
    /// Mount read only; creates `dir` first.
    fn mount_read_only(&self, source: &MountSource, dir: &Path) -> Result<()>;
    fn unmount(&self, dir: &Path) -> Result<()>;
    /// `restic backup`; its output goes to stderr (stdout carries the lines of the command).
    fn restic_backup(&self, call: &ResticCall<'_>) -> Result<()>;
}

/// The real machine.
#[derive(Debug, Clone)]
pub struct RealHost {
    incus: String,
}

impl RealHost {
    /// `incus` is the program to run (env `HS_INCUS`, default `incus`).
    pub fn new(incus: &str) -> RealHost {
        RealHost {
            incus: incus.to_string(),
        }
    }
}

fn failed(what: &str, e: &io::Error) -> Error {
    Error::Failed(format!("{what}: {e}"))
}

fn run(mut cmd: Command, what: &str) -> Result<std::process::Output> {
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| failed(what, &e))?;
    if out.status.success() {
        Ok(out)
    } else {
        let text = String::from_utf8_lossy(&out.stderr);
        Err(Error::Failed(format!("{what}: {}", text.trim())))
    }
}

impl VolumeHost for RealHost {
    fn incus_query(&self, path: &str) -> Result<serde_json::Value> {
        let mut cmd = Command::new(&self.incus);
        cmd.args(["query", path]);
        let out = run(cmd, "incus query")?;
        serde_json::from_slice(&out.stdout)
            .map_err(|e| Error::Failed(format!("incus query {path}: {e}")))
    }

    fn incus(&self, args: &[&str]) -> Result<()> {
        let mut cmd = Command::new(&self.incus);
        cmd.args(args);
        run(cmd, "incus").map(|_| ())
    }

    fn is_mounted(&self, dir: &Path) -> bool {
        let Ok(text) = fs::read_to_string("/proc/self/mountinfo") else {
            return false;
        };
        // field 5 is the mount point; a space in it is written \040
        let wanted = dir.to_string_lossy().replace(' ', "\\040");
        text.lines()
            .any(|l| l.split(' ').nth(4) == Some(wanted.as_str()))
    }

    fn mount_read_only(&self, source: &MountSource, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir).map_err(|e| failed("mount point", &e))?;
        let mut cmd = Command::new("mount");
        match source {
            MountSource::ZfsSnapshot(name) => {
                cmd.args(["-t", "zfs", "-o", "ro", name]).arg(dir);
            }
            MountSource::BindDir(src) => {
                cmd.args(["-o", "bind,ro"]).arg(src).arg(dir);
            }
        }
        run(cmd, "mount").map(|_| ())
    }

    fn unmount(&self, dir: &Path) -> Result<()> {
        let mut cmd = Command::new("umount");
        cmd.arg(dir);
        run(cmd, "umount").map(|_| ())
    }

    fn restic_backup(&self, call: &ResticCall<'_>) -> Result<()> {
        let mut cmd = Command::new("restic");
        cmd.arg("-r")
            .arg(call.repo)
            .arg("--password-file")
            .arg(call.password_file)
            .args(["backup", "--host", call.host, "--exclude-caches"]);
        for tag in &call.tags {
            cmd.args(["--tag", tag]);
        }
        cmd.arg(&call.path);
        let status = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::from(io::stderr()))
            .status()
            .map_err(|e| failed("restic", &e))?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::Failed(format!("restic backup ended with {status}")))
        }
    }
}
