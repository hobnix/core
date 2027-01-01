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

mod owner;
mod revision;
#[cfg(test)]
mod tests;

use owner::{NO_HOME, effective_user, identity};
pub use revision::Revision;

/// A read of a checkout is quick; a hung `git` is stopped after this.
const TIME_LIMIT: Duration = Duration::from_secs(10);
/// A count or a name is a line.
const OUTPUT_LIMIT: usize = 1 << 20;

/// The Git checkout of the server.
pub trait Git: fmt::Debug + Send + Sync {
    /// The folder of the checkout, as the messages name it.
    fn folder_name(&self) -> String;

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

    /// Read. Whether tracked files differ from `HEAD` (`git status --porcelain --untracked-files=no` prints a line); false when Git cannot tell.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn is_dirty(&self) -> Result<bool, SystemError>;

    /// Read. When the refs were last fetched, in seconds since 1970: the modification time of `FETCH_HEAD` in the Git folder; None when there is
    /// none.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn fetched_at(&self) -> Result<Option<u64>, SystemError>;

    /// Read. What `git describe --tags --always` says of `HEAD`: the nearest tag, or the short hash; None when Git cannot tell.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn describe(&self) -> Result<Option<String>, SystemError>;

    /// Read. The names of the tags that start with `v` and a digit (`git tag --list 'v[0-9]*'`), one for each line, as Git prints them; None
    /// when Git cannot list tags (no checkout).
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn version_tags(&self) -> Result<Option<Vec<String>>, SystemError>;

    /// Read. The commit that `name` stands for (`git rev-parse --verify -q name^{commit}`); None when the checkout does not have it.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn commit_of(&self, name: &Revision) -> Result<Option<Revision>, SystemError>;

    /// Read. The commit of `HEAD`; None when Git cannot tell.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn head_commit(&self) -> Result<Option<Revision>, SystemError>;

    /// Read. Whether `ancestor` is part of the history of `descendant` (`git merge-base --is-ancestor`); false when Git cannot tell.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn is_ancestor(&self, ancestor: &Revision, descendant: &Revision) -> Result<bool, SystemError>;

    /// Read. The paths of the files that were added between two commits below `docs/changelog` (`git diff --name-only --diff-filter=A base
    /// head -- docs/changelog`), one for each line, as Git prints them (a name with unusual characters comes quoted); None when Git fails.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn changelog_files_added(
        &self,
        base: &Revision,
        head: &Revision,
    ) -> Result<Option<Vec<String>>, SystemError>;

    /// Read. Whether the tag is signed with an SSH key of the root-owned copy of the release keys (`trusted-keys/server.allowed_signers`
    /// in the etc folder, which has to hold a key; never the file of the checkout) and the signed object carries the very name that was
    /// asked for: an old signed tag cannot be passed off under a newer name.
    ///
    /// # Errors
    /// As [`Git::upstream`].
    fn is_signed_release(&self, tag: &Revision) -> Result<bool, SystemError>;
}

/// The root-owned copy of the keys that sign the releases (trusted-keys.nix), below the etc folder.
const SIGNERS_FILE: &str = "trusted-keys/server.allowed_signers";

/// The configuration of the checkout must not choose the program that judges a signature. Git picks the format from the tag itself, so the
/// programs for the other formats are switched off: only an SSH signature can pass.
const SIGNATURE_PROGRAMS: [&str; 10] = [
    "-c",
    "gpg.format=ssh",
    "-c",
    "gpg.ssh.program=ssh-keygen",
    "-c",
    "gpg.program=false",
    "-c",
    "gpg.openpgp.program=false",
    "-c",
    "gpg.x509.program=false",
];

/// The [`Git`] of this machine.
#[derive(Debug)]
pub(crate) struct GitTool {
    folder: PathBuf,
    program: Option<Program>,
    search_path: OsString,
    proc_root: PathBuf,
    passwd_file: PathBuf,
    signers_file: PathBuf,
}

impl GitTool {
    pub(crate) fn new(config: &Config) -> GitTool {
        GitTool {
            folder: config.repo_folder(),
            program: config.program("git"),
            search_path: config.search_path().to_os_string(),
            proc_root: config.proc_root(),
            passwd_file: config.passwd_file(),
            signers_file: config.etc_folder().join(SIGNERS_FILE),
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

/// `awk '$1 == "tag" { print $2; exit } NF == 0 { exit }' | tr -d '\r'` of the text of a tag object: None when there is no `tag` line before the
/// empty one; an empty name when the line has no second word.
fn signed_name(object: &str) -> Option<String> {
    for line in object.split('\n') {
        let mut words = line.split_whitespace();
        match words.next() {
            None => return None,
            Some("tag") => return Some(words.next().unwrap_or_default().replace('\r', "")),
            Some(_) => {}
        }
    }
    None
}

impl Git for GitTool {
    fn folder_name(&self) -> String {
        self.folder.display().to_string()
    }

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

    fn is_dirty(&self) -> Result<bool, SystemError> {
        let printed = self.printed(&["status", "--porcelain", "--untracked-files=no"])?;
        Ok(printed.is_some_and(|text| !text.is_empty()))
    }

    fn describe(&self) -> Result<Option<String>, SystemError> {
        self.printed(&["describe", "--tags", "--always"])
    }

    fn version_tags(&self) -> Result<Option<Vec<String>>, SystemError> {
        let printed = self.printed(&["tag", "--list", "v[0-9]*"])?;
        // no tag at all is no line, not an empty name
        Ok(printed.map(|text| {
            text.split('\n')
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .collect()
        }))
    }

    fn commit_of(&self, name: &Revision) -> Result<Option<Revision>, SystemError> {
        self.commit_named(&format!("{name}^{{commit}}"))
    }

    fn head_commit(&self) -> Result<Option<Revision>, SystemError> {
        let printed = self.printed(&["rev-parse", "HEAD"])?;
        Ok(printed.and_then(|hash| Revision::parse(&hash)))
    }

    fn is_ancestor(&self, ancestor: &Revision, descendant: &Revision) -> Result<bool, SystemError> {
        let printed = self.printed(&[
            "merge-base",
            "--is-ancestor",
            ancestor.as_str(),
            descendant.as_str(),
        ])?;
        Ok(printed.is_some())
    }

    fn changelog_files_added(
        &self,
        base: &Revision,
        head: &Revision,
    ) -> Result<Option<Vec<String>>, SystemError> {
        let printed = self.printed(&[
            "diff",
            "--name-only",
            "--diff-filter=A",
            base.as_str(),
            head.as_str(),
            "--",
            "docs/changelog",
        ])?;
        Ok(printed.map(|text| text.split('\n').map(str::to_string).collect()))
    }

    fn is_signed_release(&self, tag: &Revision) -> Result<bool, SystemError> {
        let holds_a_key = fs::read_to_string(&self.signers_file).is_ok_and(|text| {
            text.split('\n')
                .any(|line| !line.trim_start().is_empty() && !line.trim_start().starts_with('#'))
        });
        if !holds_a_key {
            return Ok(false);
        }
        let option = format!(
            "gpg.ssh.allowedSignersFile={}",
            self.signers_file.display()
        );
        let mut arguments = SIGNATURE_PROGRAMS.to_vec();
        arguments.extend(["-c", &option, "tag", "-v", tag.as_str()]);
        let verified = self.printed(&arguments)?;
        if verified.is_none() {
            return Ok(false);
        }
        Ok(self.name_in_tag(tag)?.as_deref() == Some(tag.as_str()))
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
    fn commit_named(&self, name: &str) -> Result<Option<Revision>, SystemError> {
        let printed = self.printed(&["rev-parse", "--verify", "-q", name])?;
        Ok(printed.and_then(|hash| Revision::parse(&hash)))
    }

    /// The name inside a tag object: the second word of its `tag` line, which stands before the first empty line (`cat-file tag`).
    fn name_in_tag(&self, tag: &Revision) -> Result<Option<String>, SystemError> {
        let printed = self.printed(&["cat-file", "tag", tag.as_str()])?;
        Ok(printed.and_then(|text| signed_name(&text)))
    }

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
