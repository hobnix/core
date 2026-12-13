//! The parts of `hobnixd`, the root daemon of Hobnix (ADR 0033, hobnix/core#1341): the supervisor that owns every long-lived task, and
//! the journal lines. The actors (the job monitor, the unit watcher) join as modules here; the binary in `main.rs` only wires them.
//!
//! Programs, sockets and kernel files are reached only through `hobnix_core::system` (ADR 0036 SA1; the scan in
//! `rust/hobnix-core/tests/system_boundary.rs` reads this crate too).

pub mod journal;
pub mod live;
pub mod monitor;
pub mod notifier;
pub mod pokes;
pub mod supervisor;
pub mod unit_watch;
pub mod watchdog;
pub mod web;
pub mod web_socket;
