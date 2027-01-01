//! `git` of a fetch: unlike the read path it reaches the network, so it gets the way out, never asks on a terminal and gives up on a
//! server that does not answer.

use super::super::{CatalogFiles, Verdict, failure};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::package_folder::remove_all;
use crate::system::process::{self, Call, Finished, Streams};
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

const OUTPUT_LIMIT: usize = 1 << 20;
const SSH: &str =
    "ssh -o BatchMode=yes -o ConnectTimeout=30 -o ServerAliveInterval=15 -o ServerAliveCountMax=4";

/// `git <args>` in `folder`, within `limit`.
fn run(
    files: &CatalogFiles,
    folder: Option<&Path>,
    args: &[&str],
    limit: Duration,
) -> Result<Finished, SystemError> {
    let Some(program) = &files.git else {
        return Err(failure(SystemErrorKind::NotFound, "git"));
    };
    let mut environment: Vec<(&str, &OsStr)> = files
        .network_environment
        .iter()
        .map(|(name, value)| (*name, value.as_os_str()))
        .collect();
    let mut set = |name: &'static str, value: &'static str| {
        if !environment.iter().any(|(known, _)| *known == name) {
            environment.push((name, OsStr::new(value)));
        }
    };
    set("GIT_TERMINAL_PROMPT", "0");
    set("GIT_ASKPASS", "true");
    set("GIT_HTTP_LOW_SPEED_LIMIT", "1000");
    set("GIT_HTTP_LOW_SPEED_TIME", "60");
    // a core.sshCommand of the person is not put over
    let reaches_out = matches!(args.first(), Some(&("clone" | "fetch")));
    let has_own_ssh = files
        .network_environment
        .iter()
        .any(|(name, _)| *name == "GIT_SSH");
    if reaches_out && !has_own_ssh && !has_ssh_command(files)? {
        set("GIT_SSH_COMMAND", SSH);
    }
    let place = folder.map(|folder| folder.display().to_string());
    let mut all: Vec<&str> = Vec::new();
    if let Some(place) = &place {
        all.extend(["-C", place.as_str()]);
    }
    all.extend_from_slice(args);
    process::run(
        &Call {
            program,
            args: &all,
            search_path: &files.search_path,
            env: &environment,
            streams: Streams::KeptErrors,
            time_limit: Some(limit),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        },
        SystemName::Packages,
        "git",
        args.first().copied().unwrap_or("git"),
    )
}

/// A call that must succeed; its last error line is the reason.
fn must(
    files: &CatalogFiles,
    folder: Option<&Path>,
    args: &[&str],
) -> Result<Verdict<()>, SystemError> {
    let finished = run(files, folder, args, files.git_limit)?;
    if finished.code == Some(0) {
        return Ok(Verdict::Accepted(()));
    }
    let said = String::from_utf8_lossy(&finished.stderr);
    let last = said.trim().lines().last().unwrap_or("failed");
    let verb = args.first().copied().unwrap_or("git");
    Ok(Verdict::Refused(format!("git {verb}: {last}")))
}

fn is_clone(folder: &Path) -> bool {
    folder.join(".git").is_dir() || folder.join("HEAD").is_file()
}

/// Whether `git config` of the person names a `core.sshCommand`.
fn has_ssh_command(files: &CatalogFiles) -> Result<bool, SystemError> {
    let found = run(
        files,
        None,
        &["config", "--get", "core.sshCommand"],
        files.git_limit,
    )?;
    Ok(found.code == Some(0) && !found.stdout.trim_ascii().is_empty())
}

/// Clones `url` into `folder`, or fetches the clone that is there. A clone of another address is never reused.
pub(super) fn update_clone(
    files: &CatalogFiles,
    folder: &Path,
    url: &str,
) -> Result<Verdict<()>, SystemError> {
    if is_clone(folder) {
        let origin = run(
            files,
            Some(folder),
            &["config", "--get", "remote.origin.url"],
            files.git_limit,
        )?;
        if String::from_utf8_lossy(&origin.stdout).trim() != url {
            remove_all(folder);
        }
    }
    if !is_clone(folder) {
        if let Some(parent) = folder.parent() {
            std::fs::create_dir_all(parent).map_err(|error| super::write_failure(parent, error))?;
        }
        let place = folder.display().to_string();
        let clone = ["clone", "--quiet", "--no-checkout", "--", url, &place];
        if let Verdict::Refused(reason) = must(files, None, &clone)? {
            return Ok(Verdict::Refused(reason));
        }
    }
    let fetch = ["fetch", "--quiet", "--tags", "--force", "origin"];
    must(files, Some(folder), &fetch)
}

pub(super) fn has_commit(
    files: &CatalogFiles,
    folder: &Path,
    commit: &str,
) -> Result<bool, SystemError> {
    let object = format!("{commit}^{{commit}}");
    let found = run(
        files,
        Some(folder),
        &["cat-file", "-e", &object],
        files.git_limit,
    )?;
    Ok(found.code == Some(0))
}

/// A commit that no branch or tag reaches any more is fetched by its id. Whether it came is asked with [`has_commit`].
pub(super) fn fetch_commit(
    files: &CatalogFiles,
    folder: &Path,
    commit: &str,
    limit: Duration,
) -> Result<(), SystemError> {
    let args = ["fetch", "--quiet", "origin", commit];
    match run(files, Some(folder), &args, limit) {
        Ok(_) => Ok(()),
        // the time for these fetches is used up: the commit is missing, which the caller says
        Err(error) if *error.kind() == SystemErrorKind::TimedOut => Ok(()),
        Err(error) => Err(error),
    }
}

pub(super) fn commit_of_tag(
    files: &CatalogFiles,
    folder: &Path,
    tag: &str,
) -> Result<Option<String>, SystemError> {
    let args = ["rev-list", "-n", "1", tag];
    let found = run(files, Some(folder), &args, files.git_limit)?;
    let commit = String::from_utf8_lossy(&found.stdout).trim().to_string();
    Ok((found.code == Some(0) && !commit.is_empty()).then_some(commit))
}
