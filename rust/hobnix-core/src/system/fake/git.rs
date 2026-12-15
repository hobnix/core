//! A fake of the Git checkout: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::git::{Git, Revision};

/// The fake [`Git`].
#[derive(Debug, Clone, Default)]
pub struct FakeGit {
    /// Whether the folder has a `.git`.
    pub checkout: bool,
    /// The upstream branch.
    pub upstream: Option<String>,
    /// The commits the upstream has that `HEAD` has not; None: Git cannot count them.
    pub behind: Option<u64>,
    /// The commits `HEAD` has that the upstream has not.
    pub ahead: Option<u64>,
    /// When the refs were fetched.
    pub fetched: Option<u64>,
}

impl Git for FakeGit {
    fn has_checkout(&self) -> bool {
        self.checkout
    }

    fn upstream(&self) -> Result<Option<Revision>, SystemError> {
        Ok(self.upstream.as_deref().and_then(Revision::parse))
    }

    fn commits_behind(&self, _upstream: &Revision) -> Result<Option<u64>, SystemError> {
        Ok(self.behind)
    }

    fn commits_ahead(&self, _upstream: &Revision) -> Result<Option<u64>, SystemError> {
        Ok(self.ahead)
    }

    fn fetched_at(&self) -> Result<Option<u64>, SystemError> {
        Ok(self.fetched)
    }
}
