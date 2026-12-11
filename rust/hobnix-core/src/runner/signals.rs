//! The resources a finished job asks to be read again (OP5).

use crate::ops::{Access, Resource, Target};

/// The resource of each target that changes, in the order given, each once. A read gives nothing.
pub fn refresh_resources(targets: &[Target]) -> Vec<Resource> {
    let mut resources = Vec::new();
    for target in targets {
        if target.access == Access::Changes && !resources.contains(&target.resource) {
            resources.push(target.resource.clone());
        }
    }
    resources
}
