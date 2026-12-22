//! A fake of the Git checkout: what a test puts in is what it gets.

use crate::system::error::SystemError;
use crate::system::git::{Git, Revision};
use std::collections::{BTreeMap, BTreeSet};

/// The fake [`Git`].
#[derive(Debug, Clone, Default)]
pub struct FakeGit {
    /// The folder of the checkout.
    pub folder: String,
    /// Whether the folder has a `.git`.
    pub checkout: bool,
    /// The upstream branch.
    pub upstream: Option<String>,
    /// The commits the upstream has that `HEAD` has not; None: Git cannot count them.
    pub behind: Option<u64>,
    /// The commits `HEAD` has that the upstream has not.
    pub ahead: Option<u64>,
    /// Whether tracked files differ from `HEAD`.
    pub dirty: bool,
    /// When the refs were fetched.
    pub fetched: Option<u64>,
    /// What `git describe` says.
    pub describe: Option<String>,
    /// The version tags.
    pub tags: Vec<String>,
    /// Git cannot list tags (there is no checkout).
    pub cannot_list_tags: bool,
    /// The commit of each name the checkout has.
    pub commits: BTreeMap<String, String>,
    /// The commit of `HEAD`.
    pub head: Option<String>,
    /// The pairs (ancestor, descendant) of commits that are in that order.
    pub ancestors: BTreeSet<(String, String)>,
    /// The tags that are signed with a trusted key under their own name.
    pub signed: BTreeSet<String>,
    /// The changelog files added between two commits, by (base, head); a pair that is not in it fails.
    pub added: BTreeMap<(String, String), Vec<String>>,
}

impl Git for FakeGit {
    fn folder_name(&self) -> String {
        self.folder.clone()
    }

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

    fn is_dirty(&self) -> Result<bool, SystemError> {
        Ok(self.dirty)
    }

    fn fetched_at(&self) -> Result<Option<u64>, SystemError> {
        Ok(self.fetched)
    }

    fn describe(&self) -> Result<Option<String>, SystemError> {
        Ok(self.describe.clone())
    }

    fn version_tags(&self) -> Result<Option<Vec<String>>, SystemError> {
        Ok((!self.cannot_list_tags).then(|| self.tags.clone()))
    }

    fn commit_of(&self, name: &Revision) -> Result<Option<Revision>, SystemError> {
        Ok(self
            .commits
            .get(name.as_str())
            .and_then(|hash| Revision::parse(hash)))
    }

    fn head_commit(&self) -> Result<Option<Revision>, SystemError> {
        Ok(self.head.as_deref().and_then(Revision::parse))
    }

    fn is_ancestor(&self, ancestor: &Revision, descendant: &Revision) -> Result<bool, SystemError> {
        Ok(self
            .ancestors
            .contains(&(ancestor.to_string(), descendant.to_string())))
    }

    fn changelog_files_added(
        &self,
        base: &Revision,
        head: &Revision,
    ) -> Result<Option<Vec<String>>, SystemError> {
        Ok(self
            .added
            .get(&(base.to_string(), head.to_string()))
            .cloned())
    }

    fn is_signed_release(&self, tag: &Revision) -> Result<bool, SystemError> {
        Ok(self.signed.contains(tag.as_str()))
    }
}
