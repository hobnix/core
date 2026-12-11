//! The `read` operation of the web socket (#1431 step 3a): `GET /api/sys/<words>` of scripts/web-serve.py. hobnixd checks the cookie or
//! token, finds the entry of the allowlist (`READS` as data in hobnix-core), checks the role of its row, and runs `hs sys <words>` through
//! `hobnix_core::system`, never a command line. The answers are kept for the ttl of the entry, one run per question at a time, an answer
//! past its ttl is given at once while a thread reads it again (stale while revalidate), and the common reads are kept warm while
//! somebody uses the interface (ADR 0037 rule 18).
//!
//! Not in this step: the reads that have a live topic are served by the direct read, as web-serve.py does while its collector does not
//! run (no `X-HS-Status` and `X-HS-Updated`); the cache is not saved over a restart; reads declared by packages are not known yet.

mod handle;
mod settings;
mod shape;
mod store;
mod warm;

pub use settings::ReadSettings;
pub use store::ReadStore;

#[cfg(test)]
mod tests;
