//! The facts of this server that `pkg fit` compares with, asked once. What cannot be read is None and becomes `-` or `unknown`.

use crate::Result;
use crate::system::{Graphics, Host};

/// What the server has.
#[derive(Debug, Clone, Default)]
pub(super) struct Server {
    /// All memory and what is available now, in bytes.
    pub(super) memory: Option<(u64, u64)>,
    /// Free bytes of the pool of the default profile's root disk.
    pub(super) disk_free: Option<u64>,
    /// Its size.
    pub(super) disk_total: Option<u64>,
    /// The graphics cards.
    pub(super) graphics: Option<Graphics>,
    /// Whether the instance `docker` is there; None when Incus does not answer.
    pub(super) has_docker: Option<bool>,
    /// Whether the part tailscale is on.
    pub(super) has_tailscale: bool,
}

pub(super) fn facts(host: &Host, has_tailscale: bool) -> Result<Server> {
    let pool_name = host.incus_reads().default_root_pool().unwrap_or_default();
    let pool = pool_name.and_then(|name| {
        host.storage_pools()
            .pools()
            .unwrap_or_default()
            .into_iter()
            .find(|pool| pool.name == name)
    });
    // a number below 0 is none, as the script takes only digits
    let counted = |bytes: Option<i64>| bytes.and_then(|bytes| u64::try_from(bytes).ok());
    let disk_total = counted(pool.as_ref().and_then(|pool| pool.total));
    let disk_free = counted(pool.and_then(|pool| Some(pool.total?.saturating_sub(pool.used?))));
    Ok(Server {
        memory: host.capacity_probe().memory()?,
        disk_free,
        disk_total,
        graphics: host.incus_reads().graphics().unwrap_or_default(),
        has_docker: host
            .incus()
            .instances()
            .ok()
            .map(|instances| instances.iter().any(|instance| instance.name == "docker")),
        has_tailscale,
    })
}
