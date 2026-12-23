//! A repository without an index: its newest release tag `vX.Y.Z` whose signature verifies, and the `index.toml` at that tag
//! (`verified_tag` and `index` of `scripts/pkg_repo.py`). `git` runs in the cached clone.

use super::{CatalogFiles, Verdict, failure};
use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use crate::system::process::{self, Call, Stderr, Stdin, Streams};
use regex::Regex;
use std::ffi::OsStr;
use std::path::Path;

const OUTPUT_LIMIT: usize = 4 << 20;

/// The order of a release tag: `v1.4.0-beta.2` is below `v1.4.0`. None for a tag that is neither (or whose numbers do not fit).
pub(super) fn tag_key(tag: &str, beta_allowed: bool) -> Option<(u64, u64, u64, u8, u64)> {
    let release = Regex::new(r"^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)\n?\z").ok()?;
    let beta =
        Regex::new(r"^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)-beta\.([1-9]\d*)\n?\z").ok()?;
    let number = |group: Option<regex::Match<'_>>| group?.as_str().parse::<u64>().ok();
    if let Some(found) = release.captures(tag) {
        return Some((
            number(found.get(1))?,
            number(found.get(2))?,
            number(found.get(3))?,
            1,
            0,
        ));
    }
    let found = beta.captures(tag).filter(|_| beta_allowed)?;
    Some((
        number(found.get(1))?,
        number(found.get(2))?,
        number(found.get(3))?,
        0,
        number(found.get(4))?,
    ))
}

/// What `git` printed for `args` in the clone; None when it did not end with 0.
fn git(files: &CatalogFiles, clone: &Path, args: &[&str]) -> Result<Option<Vec<u8>>, SystemError> {
    let Some(program) = &files.git else {
        return Err(failure(SystemErrorKind::NotFound, "git"));
    };
    let mut environment: Vec<(&str, &OsStr)> = vec![
        ("GIT_TERMINAL_PROMPT", OsStr::new("0")),
        ("GIT_ASKPASS", OsStr::new("true")),
    ];
    if let Some(home) = &files.home {
        environment.push(("HOME", home));
    }
    let mut all = vec!["-C", &clone.to_str().unwrap_or_default()];
    all.extend_from_slice(args);
    let finished = process::run(
        &Call {
            program,
            args: &all,
            search_path: &files.search_path,
            env: &environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(files.git_limit),
            output_limit: OUTPUT_LIMIT,
            run_as: None,
        },
        SystemName::Packages,
        "git",
        &clone.display().to_string(),
    )?;
    Ok((finished.code == Some(0)).then_some(finished.stdout))
}

/// The tags of the clone that count, newest first.
fn tags(files: &CatalogFiles, clone: &Path) -> Result<Vec<String>, SystemError> {
    if !clone.is_dir() {
        return Ok(Vec::new());
    }
    let listed = git(files, clone, &["tag", "--list", "v*"])?.unwrap_or_default();
    let mut keyed: Vec<_> = String::from_utf8_lossy(&listed)
        .split_whitespace()
        .filter_map(|tag| tag_key(tag, files.beta_allowed).map(|key| (key, tag.to_string())))
        .collect();
    keyed.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
    Ok(keyed.into_iter().map(|(_, tag)| tag).collect())
}

/// The newest tag that may be used: the first of an unsigned repository, else the first whose signature verifies.
pub(super) fn verified(
    files: &CatalogFiles,
    clone: &Path,
    name: &str,
    signers: Option<&Path>,
) -> Result<Verdict<String>, SystemError> {
    let tags = tags(files, clone)?;
    let Some(newest) = tags.first() else {
        return Ok(Verdict::Refused(format!(
            "{name} has no release tag (v1.2.3) yet"
        )));
    };
    let Some(signers) = signers else {
        return Ok(Verdict::Accepted(newest.clone()));
    };
    if !signers.is_file() {
        return Ok(Verdict::Refused(format!(
            "{name}: no trusted key; the release cannot be verified"
        )));
    }
    let allowed = format!("gpg.ssh.allowedSignersFile={}", signers.display());
    for tag in &tags {
        let checked = git(
            files,
            clone,
            &["-c", "gpg.format=ssh", "-c", &allowed, "verify-tag", tag],
        )?;
        if checked.is_some() {
            return Ok(Verdict::Accepted(tag.clone()));
        }
    }
    Ok(Verdict::Refused(format!(
        "{name}: none of its {} release tags has a valid signature from a trusted key",
        tags.len()
    )))
}

/// The `[package.<name>]` tables of `index.toml` at the tag.
pub(super) fn index_text(
    files: &CatalogFiles,
    clone: &Path,
    tag: &str,
) -> Result<Option<String>, SystemError> {
    let shown = git(files, clone, &["show", &format!("{tag}:index.toml")])?;
    Ok(shown.and_then(|bytes| String::from_utf8(bytes).ok()))
}
