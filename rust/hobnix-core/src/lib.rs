//! Service layer: typed inputs and results, no terminal output (docs/adr/0001-rust-strangler.md).

pub mod api;
pub mod auth;
pub mod backup_config;
pub mod backup_drill;
pub mod backup_init;
pub mod backup_prune;
pub mod backup_read;
pub mod backup_restore;
pub mod backup_restore_ct;
pub mod backup_verify;
pub mod backup_volumes;
pub mod capability;
pub mod db;
pub mod error;
pub mod events;
pub mod forecast;
pub mod health;
pub mod jobs;
pub mod live;
pub mod locks;
pub mod log;
pub mod ops;
pub mod pair;
mod pair_host;
pub mod pools;
pub mod runner;
pub mod secret;
pub mod secrets;
pub mod system;
#[cfg(any(test, feature = "fake"))]
pub mod temp;
pub mod terminal;
pub mod unlock;

pub use error::{Cause, EXIT_MISSING, EXIT_OK, EXIT_REFUSED, Error, Reason, Result};
pub use ops::net::{PlanTexts, plan_lines};
pub use secret::Secret;

/// Version of this build of the Rust part.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_not_empty() {
        assert!(!version().is_empty());
    }
}
