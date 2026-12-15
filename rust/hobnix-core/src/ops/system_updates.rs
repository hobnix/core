//! `system updates`: how many new commits the checkout is behind its upstream, from refs that are already fetched; nothing is fetched. The
//! lines are those of scripts/system-updates.sh, byte for byte (tests/system-updates-rust.sh compares them).

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;

#[cfg(test)]
mod tests;

/// The operation `system updates`.
pub(crate) struct SystemUpdates;

/// The four rows `behind`, `ahead`, `upstream` and `fetched`.
pub(crate) struct UpdateRows {
    behind: u64,
    ahead: u64,
    upstream: Option<String>,
    fetched: Option<u64>,
}

/// What a column holds when there is no value.
const NO_VALUE: &str = "-";

impl SysLines for UpdateRows {
    fn sys_lines(&self) -> String {
        let upstream = self.upstream.as_deref().unwrap_or(NO_VALUE);
        let fetched = self
            .fetched
            .map_or_else(|| NO_VALUE.to_string(), |seconds| seconds.to_string());
        format!(
            "behind\t{}\nahead\t{}\nupstream\t{upstream}\nfetched\t{fetched}\n",
            self.behind, self.ahead
        )
    }
}

impl UpdateRows {
    /// A checkout without commits to report: no `.git`, no upstream, or no `git`.
    fn none() -> UpdateRows {
        UpdateRows {
            behind: 0,
            ahead: 0,
            upstream: None,
            fetched: None,
        }
    }
}

impl Read for SystemUpdates {
    type Input = NoInput;
    type Output = UpdateRows;

    const DECLARATION: Declaration = Declaration {
        name: "system updates",
        summary: "How many new commits the checkout is behind its upstream",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<UpdateRows> {
        let git = host.git();
        if !git.has_checkout() {
            return Ok(UpdateRows::none());
        }
        // a `git` that cannot be started or answers nothing is a checkout with nothing new, as for the script
        let Ok(Some(upstream)) = git.upstream() else {
            return Ok(UpdateRows::none());
        };
        Ok(UpdateRows {
            behind: git.commits_behind(&upstream).ok().flatten().unwrap_or(0),
            ahead: git.commits_ahead(&upstream).ok().flatten().unwrap_or(0),
            fetched: git.fetched_at().ok().flatten(),
            upstream: Some(upstream.to_string()),
        })
    }
}
