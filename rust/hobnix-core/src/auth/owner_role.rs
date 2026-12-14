//! The role a token's owner has now (`token_store.py` `TokenAuth.owner_role`, ADR 0012 decision 6): read at most once an hour per owner; while
//! the domain controller does not answer, the last known role holds for a day, then nothing above viewer.

use super::role::Role;
use std::collections::HashMap;

/// Seconds an owner's role may be old before it is read again.
pub const RECHECK: f64 = 3600.0;
/// Seconds without a domain controller after which an owner counts as viewer.
pub const DC_GRACE: f64 = 86400.0;

/// What the directory says about an owner now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The owner has this role now.
    Role(Role),
    /// The account is disabled, removed, or in none of the three groups any more.
    Gone,
    /// The domain controller does not answer: no verdict.
    Down,
}

/// Asks the directory for an owner's role (hobnixd: `wbinfo`; tests: a script).
pub trait Resolver {
    /// The verdict for `owner` of `realm`.
    fn resolve(&mut self, owner: &str, realm: &str) -> Verdict;
}

/// One cached answer.
#[derive(Debug, Clone, Copy)]
struct Cached {
    role: Role,
    /// When it was read.
    at: f64,
    /// The last time the verdict was a role (0 when never).
    good: f64,
}

/// The owner roles read so far, keyed by owner and realm.
#[derive(Debug, Clone, Default)]
pub struct OwnerRoleCache {
    cache: HashMap<(String, String), Cached>,
}

impl OwnerRoleCache {
    /// An empty cache.
    pub fn new() -> OwnerRoleCache {
        OwnerRoleCache::default()
    }

    /// The owner's role at `now`, `None` when the owner is gone. Asks `resolver` only when the cached answer is [`RECHECK`] seconds old.
    pub fn owner_role(
        &mut self,
        now: f64,
        owner: &str,
        realm: &str,
        resolver: &mut dyn Resolver,
    ) -> Option<Role> {
        let key = (owner.to_owned(), realm.to_owned());
        let known = self.cache.get(&key).copied();
        if let Some(cached) = known.filter(|cached| now - cached.at < RECHECK) {
            return Some(cached.role);
        }
        let fresh = match (resolver.resolve(owner, realm), known) {
            (Verdict::Role(role), _) => Cached {
                role,
                at: now,
                good: now,
            },
            (Verdict::Down, Some(cached)) => Cached {
                role: if now - cached.good <= DC_GRACE {
                    cached.role
                } else {
                    Role::Viewer
                },
                at: now,
                good: cached.good,
            },
            (Verdict::Down, None) => Cached {
                role: Role::Viewer,
                at: now,
                good: 0.0,
            },
            (Verdict::Gone, _) => {
                self.cache.remove(&key);
                return None;
            }
        };
        self.cache.insert(key, fresh);
        Some(fresh.role)
    }
}
