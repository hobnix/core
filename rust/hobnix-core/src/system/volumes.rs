//! The programs and the kernel file the volume backup needs (ADR 0036 SA1): the Incus client, `mount`, `umount` and `restic`, and
//! the mount table in `/proc/self/mountinfo`. Every program goes through the one runner (SA6).

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Finished, Stderr, Stdin, Streams};
use super::program::Program;
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

/// The mount table of this process.
const MOUNT_TABLE: &str = "/proc/self/mountinfo";
/// A query or a mount answers at once; this only ends a program that hangs.
const SHORT_TIME_LIMIT: Duration = Duration::from_mins(10);
/// A snapshot or a delete of a big volume can take a while.
const INCUS_TIME_LIMIT: Duration = Duration::from_hours(1);
/// How much of an answer or of restic's output is kept; a longer answer of `incus query` counts as unreadable.
const OUTPUT_LIMIT: usize = 64 << 20;
/// What the client reads to find its server, its project and what it keeps about its user.
const INCUS_ENVIRONMENT: [&str; 6] = [
    "HOME",
    "INCUS_CONF",
    "INCUS_DIR",
    "INCUS_PROJECT",
    "INCUS_REMOTE",
    "INCUS_SOCKET",
];
/// What restic reads to find its cache.
pub(super) const RESTIC_ENVIRONMENT: [&str; 4] = [
    "HOME",
    "XDG_CACHE_HOME",
    "TMPDIR",
    "AWS_SHARED_CREDENTIALS_FILE",
];

/// One `restic backup`: no secret is given, the password is read from a file.
#[derive(Debug)]
pub struct ResticBackup<'a> {
    /// The restic repository directory.
    pub repo: &'a Path,
    /// The file holding the restic repository password.
    pub password_file: &'a Path,
    /// The host name the snapshot is saved under.
    pub host: &'a str,
    /// The tags to save the snapshot with.
    pub tags: &'a [String],
    /// The directory to back up.
    pub path: &'a Path,
}

/// Where a restic repository is: a directory, or a file holding its address (`--repository-file`, the off-site repository).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResticRepository<'a> {
    /// The repository directory.
    Directory(&'a Path),
    /// A file holding the repository address.
    AddressFile(&'a Path),
}

impl<'a> ResticRepository<'a> {
    /// The option and its value, as restic takes them.
    fn arguments(self) -> [Cow<'a, str>; 2] {
        match self {
            ResticRepository::Directory(path) => ["-r".into(), path.to_string_lossy()],
            ResticRepository::AddressFile(path) => {
                ["--repository-file".into(), path.to_string_lossy()]
            }
        }
    }
}

/// One `restic restore` of a folder of a snapshot into an existing directory.
#[derive(Debug)]
pub struct ResticRestore<'a> {
    /// The repository to read.
    pub repository: ResticRepository<'a>,
    /// The file holding the restic repository password.
    pub password_file: &'a Path,
    /// `<snapshot id>:<folder in the snapshot>`.
    pub source: &'a str,
    /// The directory to restore into.
    pub target: &'a Path,
}

/// A program of the volume backup, as the runner starts it.
#[derive(Debug)]
pub(super) struct Tool {
    name: String,
    /// None when no such program is found.
    program: Option<Program>,
    environment: Vec<(&'static str, OsString)>,
}

impl Tool {
    pub(super) fn new(config: &Config, name: &str, names: &[&'static str]) -> Tool {
        Tool {
            name: name.to_string(),
            program: config.program(name),
            environment: config
                .named(names.iter().copied())
                .map(|(variable, value)| (variable, value.to_os_string()))
                .collect(),
        }
    }

    /// Runs the tool with its error output kept, and gives its standard output when it ended with success.
    pub(super) fn succeeded(
        &self,
        search_path: &OsStr,
        action: &'static str,
        args: &[&str],
        time_limit: Duration,
    ) -> Result<Vec<u8>, SystemError> {
        let finished = self.run(search_path, args, Streams::KeptErrors, time_limit, action)?;
        let failure =
            |kind| SystemError::new(SystemName::Volumes, action, self.name.as_str(), kind);
        if finished.code != Some(0) {
            let said = String::from_utf8_lossy(&finished.stderr);
            return Err(failure(SystemErrorKind::Exited(finished.code)).with_detail(&said));
        }
        if finished.is_stdout_cut {
            return Err(failure(SystemErrorKind::Unparsable)
                .with_detail("the answer is too long or was not read to its end"));
        }
        Ok(finished.stdout)
    }

    /// Runs the tool; whatever its exit code says, the caller gives it a meaning.
    fn run(
        &self,
        config_path: &OsStr,
        args: &[&str],
        streams: Streams<'_>,
        time_limit: Duration,
        action: &'static str,
    ) -> Result<Finished, SystemError> {
        let program = self.program.as_ref().ok_or_else(|| {
            SystemError::new(
                SystemName::Volumes,
                action,
                self.name.as_str(),
                SystemErrorKind::NotFound,
            )
        })?;
        let environment: Vec<(&str, &OsStr)> = self
            .environment
            .iter()
            .map(|(variable, value)| (*variable, value.as_os_str()))
            .collect();
        let call = Call {
            program,
            args,
            search_path: config_path,
            env: &environment,
            streams,
            time_limit: Some(time_limit),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        };
        process::run(&call, SystemName::Volumes, action, &self.name)
    }
}

/// The machine as the volume backup uses it.
#[derive(Debug)]
pub struct VolumeTools {
    search_path: OsString,
    incus: Tool,
    mount: Tool,
    umount: Tool,
    restic: Tool,
}

impl VolumeTools {
    /// The tools as `config` names them (`HS_INCUS` for the client).
    pub fn new(config: &Config) -> VolumeTools {
        VolumeTools {
            search_path: config.search_path().to_os_string(),
            incus: Tool::new(config, config.incus_name(), &INCUS_ENVIRONMENT),
            mount: Tool::new(config, "mount", &[]),
            umount: Tool::new(config, "umount", &[]),
            restic: Tool::new(config, "restic", &RESTIC_ENVIRONMENT),
        }
    }

    /// Runs a tool with its error output kept, and gives its standard output when it ended with success.
    fn succeeded(
        &self,
        tool: &Tool,
        action: &'static str,
        args: &[&str],
        time_limit: Duration,
    ) -> Result<Vec<u8>, SystemError> {
        tool.succeeded(&self.search_path, action, args, time_limit)
    }

    /// `incus query <path>`, parsed.
    ///
    /// # Errors
    /// `NotFound` without the client, `Exited` when it fails, `Unparsable` when the answer is not JSON.
    pub fn incus_query(&self, path: &str) -> Result<serde_json::Value, SystemError> {
        let answer = self.succeeded(&self.incus, "query", &["query", path], SHORT_TIME_LIMIT)?;
        serde_json::from_slice(&answer).map_err(|error| {
            SystemError::new(
                SystemName::Volumes,
                "query",
                path,
                SystemErrorKind::Unparsable,
            )
            .because(error)
        })
    }

    /// `incus <args>`.
    ///
    /// # Errors
    /// `NotFound` without the client, `Exited` when it fails.
    pub fn incus(&self, args: &[&str]) -> Result<(), SystemError> {
        self.succeeded(&self.incus, "run incus", args, INCUS_TIME_LIMIT)
            .map(|_| ())
    }

    /// Mount the ZFS snapshot `name` (`<dataset>@<snapshot>`) read only at `dir`.
    ///
    /// # Errors
    /// `NotFound` without `mount`, `Exited` when it fails.
    pub fn mount_zfs_snapshot(&self, name: &str, dir: &Path) -> Result<(), SystemError> {
        let dir = dir.to_string_lossy();
        let args = ["-t", "zfs", "-o", "ro", name, dir.as_ref()];
        self.succeeded(&self.mount, "mount", &args, SHORT_TIME_LIMIT)
            .map(|_| ())
    }

    /// Bind mount the folder `source` read only at `dir`.
    ///
    /// # Errors
    /// `NotFound` without `mount`, `Exited` when it fails.
    pub fn mount_bind_read_only(&self, source: &Path, dir: &Path) -> Result<(), SystemError> {
        let (source, dir) = (source.to_string_lossy(), dir.to_string_lossy());
        let args = ["-o", "bind,ro", source.as_ref(), dir.as_ref()];
        self.succeeded(&self.mount, "mount", &args, SHORT_TIME_LIMIT)
            .map(|_| ())
    }

    /// Unmount `dir`.
    ///
    /// # Errors
    /// `NotFound` without `umount`, `Exited` when it fails.
    pub fn unmount(&self, dir: &Path) -> Result<(), SystemError> {
        let dir = dir.to_string_lossy();
        self.succeeded(&self.umount, "unmount", &[dir.as_ref()], SHORT_TIME_LIMIT)
            .map(|_| ())
    }

    /// Whether something is mounted at `dir` (field 5 of the mount table); false when the table cannot be read.
    pub fn is_mounted(&self, dir: &Path) -> bool {
        let Ok(text) = fs::read_to_string(MOUNT_TABLE) else {
            return false;
        };
        mount_point_listed(&text, dir)
    }

    /// `restic backup`. Its standard output is passed on to this process's error output, because the standard output carries the
    /// lines of the command; that happens when restic has ended. Its error output goes to the terminal at once. No time limit
    /// beyond a day: a first backup of a big volume is long.
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails.
    pub fn restic_backup(&self, backup: &ResticBackup<'_>) -> Result<(), SystemError> {
        let (repo, password_file) = (
            backup.repo.to_string_lossy(),
            backup.password_file.to_string_lossy(),
        );
        let path = backup.path.to_string_lossy();
        let mut args = vec![
            "-r",
            repo.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "backup",
            "--host",
            backup.host,
            "--exclude-caches",
        ];
        for tag in backup.tags {
            args.extend(["--tag", tag.as_str()]);
        }
        args.push(path.as_ref());
        self.restic_on_terminal(&args, "back up with")
    }

    /// Runs restic with its standard output passed on to this process's error output (the standard output carries the lines of the
    /// command) and its error output on the terminal at once. No time limit beyond a day: a big volume is long.
    fn restic_on_terminal(&self, args: &[&str], action: &'static str) -> Result<(), SystemError> {
        let streams = Streams::Unkept {
            stdin: Stdin::Closed,
            stderr: Stderr::Terminal,
        };
        let finished = self.restic.run(
            &self.search_path,
            args,
            streams,
            Duration::from_hours(24),
            action,
        )?;
        if std::io::stderr().write_all(&finished.stdout).is_err() {
            // a lost line of progress does not undo work that was done
        }
        if finished.code == Some(0) {
            Ok(())
        } else {
            Err(SystemError::new(
                SystemName::Volumes,
                action,
                "restic",
                SystemErrorKind::Exited(finished.code),
            ))
        }
    }

    /// `restic snapshots --json --tag <tag>`: the answer as text.
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails.
    pub fn restic_snapshots(
        &self,
        repository: ResticRepository<'_>,
        password_file: &Path,
        tag: &str,
    ) -> Result<Vec<u8>, SystemError> {
        let [option, value] = repository.arguments();
        let password_file = password_file.to_string_lossy();
        let args = [
            option.as_ref(),
            value.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "snapshots",
            "--json",
            "--tag",
            tag,
        ];
        self.succeeded(&self.restic, "list snapshots with", &args, SHORT_TIME_LIMIT)
    }

    /// `restic restore <source> --target <target>`; owners are kept as in the snapshot (restic's default, run as root).
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails.
    pub fn restic_restore(&self, restore: &ResticRestore<'_>) -> Result<(), SystemError> {
        let [option, value] = restore.repository.arguments();
        let (password_file, target) = (
            restore.password_file.to_string_lossy(),
            restore.target.to_string_lossy(),
        );
        let args = [
            option.as_ref(),
            value.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "restore",
            restore.source,
            "--target",
            target.as_ref(),
        ];
        self.restic_on_terminal(&args, "restore with")
    }

    /// Mount the ZFS dataset `name` read and write at `dir`.
    ///
    /// # Errors
    /// `NotFound` without `mount`, `Exited` when it fails.
    pub fn mount_zfs_dataset(&self, name: &str, dir: &Path) -> Result<(), SystemError> {
        let dir = dir.to_string_lossy();
        let args = ["-t", "zfs", name, dir.as_ref()];
        self.succeeded(&self.mount, "mount", &args, SHORT_TIME_LIMIT)
            .map(|_| ())
    }
}

/// Whether the mount table `text` lists `dir` as a mount point; a space in a path is written `\040` there.
fn mount_point_listed(text: &str, dir: &Path) -> bool {
    let wanted = dir.to_string_lossy().replace(' ', "\\040");
    text.lines()
        .any(|line| line.split(' ').nth(4) == Some(wanted.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "36 35 98:0 / /run/hs/backup-volumes/a\\040b rw - ext3 /dev/x rw\n\
                         37 35 98:1 / /mnt rw - ext3 /dev/y rw\n";

    #[test]
    fn a_mount_point_is_the_fifth_field() {
        assert!(mount_point_listed(TABLE, Path::new("/mnt")));
        assert!(mount_point_listed(
            TABLE,
            Path::new("/run/hs/backup-volumes/a b")
        ));
        assert!(!mount_point_listed(TABLE, Path::new("/")));
        assert!(!mount_point_listed(TABLE, Path::new("/dev/x")));
    }

    #[test]
    fn a_missing_program_is_not_found() {
        let config = Config::from_variables([("PATH", "/nonexistent"), ("HS_INCUS", "incus")]);
        let tools = VolumeTools::new(&config);
        let no_client = tools.incus(&["list"]).expect_err("no client");
        assert_eq!(no_client.kind(), &SystemErrorKind::NotFound);
        let no_umount = tools.unmount(Path::new("/mnt")).expect_err("no umount");
        assert_eq!(no_umount.kind(), &SystemErrorKind::NotFound);
    }
}
