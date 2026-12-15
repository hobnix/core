//! The Git checkout of the server, read only (ADR 0047, ADR 0036 SA1): the commits it is behind its upstream and when it last fetched. Every
//! method is a typed read; none can fetch, pull, check out or write. `git` runs as the owner of the checkout when this process runs as root
//! and the owner is not (Git refuses a checkout that another user owns), started by the runner with that user and group: no `sudo`, and the
//! groups of this process are dropped by the standard library on the way from root.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, RunAs, Stderr, Stdin, Streams};
use super::program::Program;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

#[cfg(test)]
mod tests;

/// A read of a checkout is quick; a hung `git` is stopped after this.
const TIME_LIMIT: Duration = Duration::from_secs(10);
/// A count or a name is a line.
const OUTPUT_LIMIT: usize = 1 << 20;
/// The home of an owner that the table of users does not have.
const NO_HOME: &str = "/nonexistent";

/// A name of a revision (a branch, a tag, a hash) that cannot be taken for an option or for a range, and holds no character that Git
/// reads as more than a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision(String);

impl Revision {
    /// None for a name that starts with `-`, is empty, holds a control character, white space or one of `~^:?*[\`, or has `..` or `@{` in
    /// it, or is `@`: what Git itself refuses in the name of a ref, and the starts of an option and of a range.
    pub fn parse(name: &str) -> Option<Revision> {
        let is_plain = !name.is_empty()
            && !name.starts_with('-')
            && name != "@"
            && !name.contains("..")
            && !name.contains("@{")
            && !name.chars().any(|character| {
                character.is_control()
                    || character.is_whitespace()
                    || "~^:?*[\\".contains(character)
            });
        is_plain.then(|| Revision(name.to_string()))
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The Git checkout of the server.
pub trait Git: fmt::Debug + Send + Sync {
    /// Read. Whether the folder holds a `.git` (a folder, or a file of a linked checkout).
    fn has_checkout(&self) -> bool;

    /// Read. The upstream branch of the current one (`origin/main`); None when the checkout has none, `HEAD` is detached, or the answer is
    /// not a name that [`Revision::parse`] takes.
    ///
    /// # Errors
    /// `NotFound` when `git` cannot be started, `TimedOut`.
    fn upstream(&self) -> Result<Option<Revision>, SystemError>;

    /// Read. How many commits `upstream` has that `HEAD` does not (what `hs update` would pull), from refs that are already fetched; None
    /// when Git cannot count them.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn commits_behind(&self, upstream: &Revision) -> Result<Option<u64>, SystemError>;

    /// Read. How many commits `HEAD` has that `upstream` does not; None when Git cannot count them.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn commits_ahead(&self, upstream: &Revision) -> Result<Option<u64>, SystemError>;

    /// Read. When the refs were last fetched, in seconds since 1970: the modification time of `FETCH_HEAD` in the Git folder; None when there is
    /// none.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn fetched_at(&self) -> Result<Option<u64>, SystemError>;
}

/// The [`Git`] of this machine.
#[derive(Debug)]
pub(crate) struct GitTool {
    folder: PathBuf,
    program: Option<Program>,
    search_path: OsString,
    proc_root: PathBuf,
    passwd_file: PathBuf,
}

impl GitTool {
    pub(crate) fn new(config: &Config) -> GitTool {
        GitTool {
            folder: config.repo_folder(),
            program: config.program("git"),
            search_path: config.search_path().to_os_string(),
            proc_root: config.proc_root(),
            passwd_file: config.passwd_file(),
        }
    }

    fn failure(&self, kind: SystemErrorKind) -> SystemError {
        SystemError::new(
            SystemName::Git,
            "run",
            self.folder.display().to_string(),
            kind,
        )
    }

    /// What `git <arguments>` printed in the checkout, without the line break at the end; None when it ends with another code than 0.
    fn printed(&self, arguments: &[&str]) -> Result<Option<String>, SystemError> {
        let Some(program) = self.program.as_ref() else {
            return Err(self.failure(SystemErrorKind::NotFound));
        };
        let folder = self.folder.display().to_string();
        // a read must not run a program of the checkout's configuration or reach a host (ADR 0047 G3, G4)
        let mut all: Vec<&str> = vec![
            "-C",
            &folder,
            "-c",
            "core.fsmonitor=false",
            "-c",
            "protocol.allow=never",
        ];
        all.extend_from_slice(arguments);
        let owner = self.owner();
        let home = owner.as_ref().map_or(NO_HOME, |(_, home)| home.as_str());
        let environment: [(&str, &OsStr); 3] = [
            ("HOME", OsStr::new(home)),
            ("GIT_TERMINAL_PROMPT", OsStr::new("0")),
            ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
        ];
        let call = Call {
            program,
            args: &all,
            search_path: &self.search_path,
            env: &environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(TIME_LIMIT),
            output_limit: OUTPUT_LIMIT,
            run_as: owner.as_ref().map(|(run_as, _)| *run_as),
        };
        let finished = process::run(&call, SystemName::Git, "run", &folder)?;
        if finished.code != Some(0) || finished.is_stdout_cut {
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&finished.stdout).into_owned();
        Ok(Some(text.trim_end_matches('\n').to_string()))
    }

    /// The user to run as and its home, when this process runs as root and the checkout belongs to somebody else.
    fn owner(&self) -> Option<(RunAs, String)> {
        let own =
            effective_user(&fs::read_to_string(self.proc_root.join("self").join("status")).ok()?)?;
        let folder = fs::metadata(&self.folder).ok()?;
        let passwd = fs::read_to_string(&self.passwd_file).unwrap_or_default();
        identity(own, folder.uid(), folder.gid(), &passwd)
    }
}

/// The effective user of the lines of `/proc/self/status` (`Uid:` real, effective, saved and file system user).
fn effective_user(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

/// Who `git` runs as: nobody else when this process is not root or the folder belongs to root; else the owner of the folder, with the group
/// and the home folder of the table of users, or the group of the folder and no home when the table does not have it.
fn identity(own: u32, owner: u32, folder_group: u32, passwd: &str) -> Option<(RunAs, String)> {
    if own != 0 || owner == 0 {
        return None;
    }
    let entry = passwd.lines().find_map(|line| passwd_entry(line, owner));
    let (group, home) = entry.unwrap_or((None, NO_HOME.to_string()));
    Some((
        RunAs {
            uid: owner,
            gid: group.unwrap_or(folder_group),
        },
        if home.is_empty() {
            NO_HOME.to_string()
        } else {
            home
        },
    ))
}

/// The group and the home folder of a line of the table of users when it is the line of `user`.
fn passwd_entry(line: &str, user: u32) -> Option<(Option<u32>, String)> {
    let fields: Vec<&str> = line.split(':').collect();
    if fields.get(2)?.parse::<u32>().ok()? != user {
        return None;
    }
    Some((
        fields.get(3)?.parse::<u32>().ok(),
        fields.get(5)?.to_string(),
    ))
}

impl Git for GitTool {
    fn has_checkout(&self) -> bool {
        self.folder.join(".git").exists()
    }

    fn upstream(&self) -> Result<Option<Revision>, SystemError> {
        let printed =
            self.printed(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])?;
        Ok(printed.and_then(|name| Revision::parse(&name)))
    }

    fn commits_behind(&self, upstream: &Revision) -> Result<Option<u64>, SystemError> {
        self.count(&format!("HEAD..{upstream}"))
    }

    fn commits_ahead(&self, upstream: &Revision) -> Result<Option<u64>, SystemError> {
        self.count(&format!("{upstream}..HEAD"))
    }

    fn fetched_at(&self) -> Result<Option<u64>, SystemError> {
        let Some(folder) = self
            .printed(&["rev-parse", "--absolute-git-dir"])?
            .filter(|text| !text.is_empty())
        else {
            return Ok(None);
        };
        Ok(modified_at(&Path::new(&folder).join("FETCH_HEAD")))
    }
}

impl GitTool {
    fn count(&self, range: &str) -> Result<Option<u64>, SystemError> {
        let printed = self.printed(&["rev-list", "--count", range, "--"])?;
        Ok(printed.and_then(|text| text.trim().parse().ok()))
    }
}

/// `stat -c %Y`: the time a file was last modified, in whole seconds; None when it is not there.
fn modified_at(file: &Path) -> Option<u64> {
    let changed = fs::metadata(file).ok()?.modified().ok()?;
    changed
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|since| since.as_secs())
}
