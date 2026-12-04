//! The tier of a route or allowlist entry (ADR 0039 rules 1 and 2).

use serde::{Deserialize, Serialize};

/// The tier of a route or allowlist entry, written `public` or `internal`.
///
/// Tier `public` means "stable shape", not "reachable from outside" (ADR 0039 rule 1): who may call a route stays the role check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// The shape is a promise: it changes only through a deprecation and an `api-level` raise (ADR 0039 rules 4 and 6).
    Public,
    /// The shape serves the web interface and may change in any release.
    Internal,
}
