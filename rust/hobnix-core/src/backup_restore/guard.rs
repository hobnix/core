//! The checks of `hs backup restore` before anything changes: the shapes of the snapshot and the tag, the target, the path, and the place
//! the files would land in. The same answers as `snap_ok`, `tag_ok` and `restore_guard_state` of scripts/backup.sh, whose sentences stay
//! there: this gives a code.

use super::resolve::resolve;
use std::path::{Path, PathBuf};

/// What a restore is checked against.
#[derive(Debug, Clone, Copy)]
pub struct RestoreCheck<'a> {
    /// `latest` or the id of a snapshot.
    pub snapshot: &'a str,
    /// The snapshot tag.
    pub tag: &'a str,
    /// The folder the files are written below.
    pub target: &'a Path,
    /// The full original path that is restored.
    pub path: &'a str,
    /// The state folder (`/var/lib/hs`).
    pub state_dir: &'a Path,
    /// The public path of the state of the extension services.
    pub ext_pub: &'a Path,
    /// Where systemd keeps the real folder of the extension services.
    pub ext_priv: &'a Path,
}

/// Why a restore is refused. Nothing has been changed then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The snapshot is not `latest` or a hex id of 8 to 64 digits.
    BadSnapshot,
    /// The tag is not a plain label.
    BadTag,
    /// The target is not a folder.
    NoTarget,
    /// The path is not absolute.
    NotFullPath,
    /// The path has a pattern character or a dot part.
    PatternOrDot,
    /// The place the files would land in cannot be resolved.
    UnresolvedPlace,
    /// The state folder cannot be resolved.
    UnresolvedState,
    /// The files would land in, or above, the state of an extension service; holds the resolved place.
    StateOverlap(String),
}

impl Refusal {
    /// The word scripts/backup.sh maps to its sentence.
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::BadSnapshot => "bad_snapshot",
            Refusal::BadTag => "bad_tag",
            Refusal::NoTarget => "no_target",
            Refusal::NotFullPath => "not_full_path",
            Refusal::PatternOrDot => "pattern_or_dot",
            Refusal::UnresolvedPlace => "unresolved_place",
            Refusal::UnresolvedState => "unresolved_state",
            Refusal::StateOverlap(_) => "state_overlap",
        }
    }

    fn detail(&self) -> &str {
        match self {
            Refusal::StateOverlap(place) => place,
            Refusal::BadSnapshot
            | Refusal::BadTag
            | Refusal::NoTarget
            | Refusal::NotFullPath
            | Refusal::PatternOrDot
            | Refusal::UnresolvedPlace
            | Refusal::UnresolvedState => "-",
        }
    }
}

/// `^(latest|[0-9a-f]{8,64})$`.
pub(super) fn snapshot_ok(snapshot: &str) -> bool {
    snapshot == "latest"
        || ((8..=64).contains(&snapshot.len())
            && snapshot
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
}

/// `^[A-Za-z0-9][A-Za-z0-9:._-]{0,80}$`.
pub(super) fn tag_ok(tag: &str) -> bool {
    let mut bytes = tag.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && tag.len() <= 81
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b":._-".contains(&byte))
}

/// An exact path restic matches as it is written: no pattern character and no dot part.
fn has_pattern_or_dot(path: &str) -> bool {
    path.contains(['*', '?', '[', '\\'])
        || path.contains("/./")
        || path.contains("/../")
        || path.contains("//")
        || path.ends_with("/.")
        || path.ends_with("/..")
}

/// `dirname`, for a path as written (the parent of a relative one is `.`).
fn dirname(path: &Path) -> PathBuf {
    match path.parent() {
        None if path.has_root() => PathBuf::from("/"),
        None => PathBuf::from("."),
        Some(parent) if parent.as_os_str().is_empty() => PathBuf::from("."),
        Some(parent) => parent.to_path_buf(),
    }
}

/// Checks a restore, in the order of the Bash code: the snapshot, the tag, the target, the path, then the place.
///
/// # Errors
/// The [`Refusal`] that says which check failed.
pub fn check(request: &RestoreCheck<'_>) -> Result<(), Refusal> {
    if !snapshot_ok(request.snapshot) {
        return Err(Refusal::BadSnapshot);
    }
    if !tag_ok(request.tag) {
        return Err(Refusal::BadTag);
    }
    if !request.target.is_dir() {
        return Err(Refusal::NoTarget);
    }
    if !request.path.starts_with('/') {
        return Err(Refusal::NotFullPath);
    }
    if has_pattern_or_dot(request.path) {
        return Err(Refusal::PatternOrDot);
    }
    let place = resolve(&request.target.join(request.path.trim_start_matches('/')))
        .map_err(|_unresolved| Refusal::UnresolvedPlace)?;
    let state = resolve(request.state_dir).map_err(|_unresolved| Refusal::UnresolvedState)?;
    let overlap = || Refusal::StateOverlap(place.to_string_lossy().into_owned());
    for folder in [
        request.ext_pub.to_path_buf(),
        request.ext_priv.to_path_buf(),
        dirname(request.ext_priv),
    ] {
        let folder = resolve(&folder).map_err(|_unresolved| overlap())?;
        if place.starts_with(&folder) || folder.starts_with(&place) {
            return Err(overlap());
        }
    }
    // the state root itself or a parent of it (a link in it leads to the service folders)
    if state.starts_with(&place) {
        return Err(overlap());
    }
    Ok(())
}

/// The line of `hobnix backup-restore check`: `ok`, or `refused<TAB>code<TAB>detail` (`-` without a detail).
pub fn verdict_line(verdict: &Result<(), Refusal>) -> String {
    match verdict {
        Ok(()) => "ok".to_string(),
        Err(refusal) => format!("refused\t{}\t{}", refusal.code(), refusal.detail()),
    }
}

#[cfg(test)]
pub(super) fn dirname_for_tests(path: &str) -> PathBuf {
    dirname(Path::new(path))
}
