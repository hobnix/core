//! `restic`, read only (ADR 0036 SA2, SA6): the list of the snapshots, the files of a snapshot, the size of the repository and the search for a file name in a local repository. The
//! password is read by restic from a file; it never goes through the arguments or the environment of the call.

use super::config::Config;
use super::error::SystemError;
use super::volumes::{RESTIC_ENVIRONMENT, Tool};
use std::ffi::OsString;
use std::fmt;
use std::path::Path;
use std::time::Duration;

/// Listing is quick; a search walks every snapshot of a big repository.
const LIST_TIME_LIMIT: Duration = Duration::from_mins(10);
/// Measuring reads the index of the whole repository.
const STATS_TIME_LIMIT: Duration = Duration::from_mins(30);
/// A search can take a while on a big repository (backup.sh has no limit either).
const FIND_TIME_LIMIT: Duration = Duration::from_hours(1);

/// The restic repository, read only.
pub trait ResticRead: fmt::Debug + Send + Sync {
    /// Read. The answer of `restic snapshots --json`, with `--tag <tag>` when `tag` is given.
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails, `Unparsable` when the answer is cut.
    fn snapshots(
        &self,
        repository: &Path,
        password_file: &Path,
        tag: Option<&str>,
    ) -> Result<Vec<u8>, SystemError>;

    /// Read. The answer of `restic find --json <pattern>`.
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails, `Unparsable` when the answer is cut.
    fn find(
        &self,
        repository: &Path,
        password_file: &Path,
        pattern: &str,
    ) -> Result<Vec<u8>, SystemError>;

    /// Read. The answer of `restic ls <snapshot> [--tag <tag>] <path>`: one path per line (restic may put a line about the snapshot in front).
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails (also for a path that is not in the snapshot), `Unparsable` when the answer is cut.
    fn ls(
        &self,
        repository: &Path,
        password_file: &Path,
        snapshot: &str,
        tag: Option<&str>,
        path: &str,
    ) -> Result<Vec<u8>, SystemError>;

    /// Read. The answer of `restic ls --json <snapshot> [--tag <tag>]`: one JSON object per line for the whole snapshot (the first
    /// describes the snapshot, the others its nodes).
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails, `Unparsable` when the answer is cut (a very big snapshot).
    fn ls_json(
        &self,
        repository: &Path,
        password_file: &Path,
        snapshot: &str,
        tag: Option<&str>,
    ) -> Result<Vec<u8>, SystemError>;

    /// Read. The answer of `restic stats --mode raw-data --json`.
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails, `Unparsable` when the answer is cut.
    fn raw_data_stats(
        &self,
        repository: &Path,
        password_file: &Path,
    ) -> Result<Vec<u8>, SystemError>;

    /// Read. The answer of `restic stats --mode restore-size --json <snapshot>`: what restoring the snapshot would write.
    ///
    /// # Errors
    /// `NotFound` without `restic`, `Exited` when it fails, `Unparsable` when the answer is cut.
    fn restore_size_stats(
        &self,
        repository: &Path,
        password_file: &Path,
        snapshot: &str,
    ) -> Result<Vec<u8>, SystemError>;
}

/// The [`ResticRead`] of this machine: the `restic` program.
#[derive(Debug)]
pub(crate) struct ResticTool {
    restic: Tool,
    search_path: OsString,
}

impl ResticTool {
    pub(crate) fn new(config: &Config) -> ResticTool {
        ResticTool {
            restic: Tool::new(config, "restic", &RESTIC_ENVIRONMENT),
            search_path: config.search_path().to_os_string(),
        }
    }
}

impl ResticRead for ResticTool {
    fn snapshots(
        &self,
        repository: &Path,
        password_file: &Path,
        tag: Option<&str>,
    ) -> Result<Vec<u8>, SystemError> {
        let (repository, password_file) = (
            repository.to_string_lossy(),
            password_file.to_string_lossy(),
        );
        let mut args = vec![
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "snapshots",
            "--json",
        ];
        if let Some(tag) = tag {
            args.extend(["--tag", tag]);
        }
        self.restic.succeeded(
            &self.search_path,
            "list snapshots with",
            &args,
            LIST_TIME_LIMIT,
        )
    }

    fn find(
        &self,
        repository: &Path,
        password_file: &Path,
        pattern: &str,
    ) -> Result<Vec<u8>, SystemError> {
        let (repository, password_file) = (
            repository.to_string_lossy(),
            password_file.to_string_lossy(),
        );
        let args = [
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "find",
            "--json",
            pattern,
        ];
        self.restic
            .succeeded(&self.search_path, "search with", &args, FIND_TIME_LIMIT)
    }

    fn ls(
        &self,
        repository: &Path,
        password_file: &Path,
        snapshot: &str,
        tag: Option<&str>,
        path: &str,
    ) -> Result<Vec<u8>, SystemError> {
        let (repository, password_file) = (
            repository.to_string_lossy(),
            password_file.to_string_lossy(),
        );
        let mut args = vec![
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "ls",
            snapshot,
        ];
        if let Some(tag) = tag {
            args.extend(["--tag", tag]);
        }
        args.push(path);
        self.restic
            .succeeded(&self.search_path, "list files with", &args, LIST_TIME_LIMIT)
    }

    fn ls_json(
        &self,
        repository: &Path,
        password_file: &Path,
        snapshot: &str,
        tag: Option<&str>,
    ) -> Result<Vec<u8>, SystemError> {
        let (repository, password_file) = (
            repository.to_string_lossy(),
            password_file.to_string_lossy(),
        );
        let mut args = vec![
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "ls",
            "--json",
            snapshot,
        ];
        if let Some(tag) = tag {
            args.extend(["--tag", tag]);
        }
        self.restic
            .succeeded(&self.search_path, "list files with", &args, LIST_TIME_LIMIT)
    }

    fn raw_data_stats(
        &self,
        repository: &Path,
        password_file: &Path,
    ) -> Result<Vec<u8>, SystemError> {
        let (repository, password_file) = (
            repository.to_string_lossy(),
            password_file.to_string_lossy(),
        );
        let args = [
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "stats",
            "--mode",
            "raw-data",
            "--json",
        ];
        self.restic
            .succeeded(&self.search_path, "measure with", &args, STATS_TIME_LIMIT)
    }

    fn restore_size_stats(
        &self,
        repository: &Path,
        password_file: &Path,
        snapshot: &str,
    ) -> Result<Vec<u8>, SystemError> {
        let (repository, password_file) = (
            repository.to_string_lossy(),
            password_file.to_string_lossy(),
        );
        let args = [
            "-r",
            repository.as_ref(),
            "--password-file",
            password_file.as_ref(),
            "stats",
            "--mode",
            "restore-size",
            "--json",
            snapshot,
        ];
        self.restic
            .succeeded(&self.search_path, "measure with", &args, STATS_TIME_LIMIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_ls_argv_is_exact() {
        let dir = std::env::temp_dir().join(format!("hobnix-rread-ls-{}", std::process::id()));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("restic");
        fs::write(&script, "#!/bin/sh\necho \"$*\"\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let config = Config::from_variables([("PATH", dir.as_os_str())]);
        let tool = ResticTool::new(&config);
        let (repository, password) = (Path::new("/r"), Path::new("/p"));
        let plain = tool.ls(repository, password, "abc12345", None, "/etc/nixos");
        assert_eq!(
            String::from_utf8(plain.unwrap()).unwrap().trim(),
            "-r /r --password-file /p ls abc12345 /etc/nixos"
        );
        let tagged = tool.ls(repository, password, "latest", Some("shares"), "/b/s");
        assert_eq!(
            String::from_utf8(tagged.unwrap()).unwrap().trim(),
            "-r /r --password-file /p ls latest --tag shares /b/s"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_ls_json_argv_is_exact() {
        let dir = std::env::temp_dir().join(format!("hobnix-rread-lsj-{}", std::process::id()));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("restic");
        fs::write(&script, "#!/bin/sh\necho \"$*\"\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let config = Config::from_variables([("PATH", dir.as_os_str())]);
        let tool = ResticTool::new(&config);
        let answer = tool.ls_json(Path::new("/r"), Path::new("/p"), "latest", Some("shares"));
        assert_eq!(
            String::from_utf8(answer.unwrap()).unwrap().trim(),
            "-r /r --password-file /p ls --json latest --tag shares"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_restore_size_argv_is_exact() {
        let dir = std::env::temp_dir().join(format!("hobnix-rread-stats-{}", std::process::id()));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("restic");
        fs::write(&script, "#!/bin/sh\necho \"$*\"\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let config = Config::from_variables([("PATH", dir.as_os_str())]);
        let answer = ResticTool::new(&config)
            .restore_size_stats(Path::new("/r"), Path::new("/p"), "abc12345")
            .unwrap();
        assert_eq!(
            String::from_utf8(answer).unwrap().trim(),
            "-r /r --password-file /p stats --mode restore-size --json abc12345"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
