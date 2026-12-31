//! The locks a job takes for its targets (OP5, JR6 to JR10).

use crate::locks::{LockKey, LockSet, Mode};
use crate::ops::{Access, Resource, Target};

/// The locks of the targets that change: all instances is the lock over all instances, exclusive; one instance is its own lock. A
/// read takes no lock. Pools and disks get their keys with the first change that names them (owner answer 4).
pub fn lock_set(targets: &[Target]) -> LockSet {
    LockSet::new(
        targets
            .iter()
            .filter(|target| target.access == Access::Changes)
            .map(|target| match &target.resource {
                Resource::Instances => LockKey::AllInstances(Mode::Exclusive),
                Resource::Instance(name) => LockKey::Instance(name.clone()),
                Resource::Config(file) => LockKey::Config(*file),
                Resource::Packages => LockKey::Packages,
            }),
    )
}
