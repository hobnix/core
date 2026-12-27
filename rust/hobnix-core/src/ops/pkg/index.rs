//! `pkg index`: the state of the package index as `hs sys pkg index` prints it (`--state` of `scripts/pkg-refresh.sh`): the file
//! `pkg-index-state` as it is, nothing before the first fetch (tests/pkg-index-state-rust.sh compares them). Read only.

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;

#[cfg(test)]
mod tests;

/// The operation `pkg index`.
pub(crate) struct PkgIndex;

/// The text of the file.
pub(crate) struct IndexState(String);

impl SysLines for IndexState {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for PkgIndex {
    type Input = NoInput;
    type Output = IndexState;

    const DECLARATION: Declaration = Declaration {
        name: "pkg index",
        summary: "When the package index was last fetched, and what went wrong",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<IndexState> {
        Ok(IndexState(
            host.packages().index_state()?.unwrap_or_default(),
        ))
    }
}
