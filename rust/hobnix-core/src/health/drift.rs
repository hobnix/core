//! The check of the configuration drift (scripts/health-check.sh): the checkout in /etc/nixos against Git and against what is running. Cheap on
//! purpose: local Git only, no fetch, no build.

use super::Problem;
use crate::Result;
use crate::system::{Host, SystemErrorKind};

#[cfg(test)]
mod tests;

/// `sed -n 's/^rev=//p' file | head -n1`: what follows `rev=` on the first line that starts with it.
fn built_revision(text: &str) -> Option<&str> {
    text.split('\n').find_map(|line| line.strip_prefix("rev="))
}

/// The first `count` characters of a revision (`${rev:0:8}`).
fn short(revision: &str) -> String {
    revision.chars().take(8).collect()
}

/// Uncommitted changes, local commits that are not in Git, a branch that diverged, and a system that was built from another revision.
pub(super) fn drift(host: &Host, _now: i64) -> Result<Vec<Problem>> {
    let git = host.git();
    if !git.has_checkout() {
        return Ok(Vec::new());
    }
    let repo = git.folder_name();
    let mut found = Vec::new();
    // without a `git` program there is nothing to say
    match git.is_dirty() {
        Ok(true) => found.push(Problem::new(
            "config:dirty",
            format!("{repo} has uncommitted changes, so Git does not match what runs and `hs update` may stop. Look at: git -C {repo} status"),
        )),
        Ok(false) => {}
        Err(error) if matches!(error.kind(), SystemErrorKind::NotFound) => return Ok(found),
        Err(error) => return Err(error.into()),
    }
    if let Some(upstream) = git.upstream()?
        && let (Some(ahead), Some(behind)) = (
            git.commits_ahead(&upstream)?,
            git.commits_behind(&upstream)?,
        )
    {
        if ahead > 0 && behind > 0 {
            found.push(Problem::new(
                "config:diverged",
                format!("{repo} has {ahead} local and {behind} new upstream commit(s): `hs update` will stop (it only fast-forwards). Look at: git -C {repo} log --oneline @{{u}}.."),
            ));
        } else if ahead > 0 {
            found.push(Problem::new(
                "config:ahead",
                format!("{repo} has {ahead} commit(s) that are not pushed. Push them: git -C {repo} push"),
            ));
        }
    }
    let text = host.health_state().last_rebuild_text()?;
    let ran = text.as_deref().and_then(built_revision).unwrap_or_default();
    if let Some(head) = git.head_commit()?
        && !ran.is_empty()
        && ran != head.as_str()
    {
        found.push(Problem::new(
            "config:unbuilt",
            format!(
                "the running system was built from {}, the checkout is at {}. Apply it: hs rebuild",
                short(ran),
                short(head.as_str())
            ),
        ));
    }
    Ok(found)
}
