//! The resources a finished job asks to be read again (OP5).

use crate::ops::{Access, Resource, Target};

/// The resource of each target that changes, in the order given, each once. A read gives nothing, and a file of settings is no live state.
pub fn refresh_resources(targets: &[Target]) -> Vec<Resource> {
    let mut resources = Vec::new();
    for target in targets {
        let is_live = !matches!(target.resource, Resource::Config(_));
        if target.access == Access::Changes && is_live && !resources.contains(&target.resource) {
            resources.push(target.resource.clone());
        }
    }
    resources
}
