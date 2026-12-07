//! The `plan` and `start` operations of the web socket (#1431 step 3b): `POST /api/plan` and `POST /api/start` of scripts/web-serve.py.
//! hobnixd checks the cookie (with its CSRF token) or bearer token, the shape of the change against the allowlist (`CHANGES` as data in
//! hobnix-core), the role, and runs `hs sys <area> plan|start ...` through `hobnix_core::system`, never a command line. A start with a
//! request id runs once per actor and id (ADR 0038 JR5). The typed name is checked by the change script; `confirm` goes on unchanged.
//!
//! Not in this step: changes declared by packages are not known yet (they are refused), plans are not kept, and a plan goes on when
//! the browser closed its connection.

mod body;
mod handle;
mod parse;
mod requests;

pub use handle::ChangeStore;

#[cfg(test)]
mod tests;
