//! The protocol between hobnix-web and hobnixd on `/run/hobnixd/web.sock` (ADR 0037, #1429): one JSON object per line. Both sides write
//! [`Hello`] first; hobnix-web then writes one [`Request`] and hobnixd answers one [`Reply`]. Lines are at most [`MAX_LINE`] bytes. This
//! module is plain data and std I/O; the sockets themselves belong to the daemon and the web crates.

pub mod codec;
mod message;

pub use message::{
    AuthOutcome, AuthRequest, ChangeOutcome, Credential, Domain, Fact, Hello, MAX_PRESENTED,
    PageValues, Password, PlanRequest, Presented, ReadOutcome, ReadRequest, Reply, Request,
    SIGNIN_OPERATIONS, SecretField, SetCookie, SigninAnswer, SigninRequest, StartRequest,
};

/// The protocol number both sides send in [`Hello`]; a change that an old peer cannot read raises it.
pub const PROTOCOL: u32 = 1;
/// The longest line either side reads, without its newline (1 MiB); a longer line is refused without reading it whole.
pub const MAX_LINE: usize = 1 << 20;
/// The web service could not reach hobnixd (scripts/lib/error-codes.tsv, layer `run`).
pub const DAEMON_AWAY: &str = "daemon.away";
/// hobnixd and the web service speak another [`PROTOCOL`] (scripts/lib/error-codes.tsv, layer `run`).
pub const DAEMON_PROTOCOL: &str = "daemon.protocol";
/// hobnixd does not answer the session operations: `signin` is not in `webRustRoutes` (scripts/lib/error-codes.tsv, layer `run`).
pub const DAEMON_DISABLED: &str = "daemon.disabled";

#[cfg(test)]
mod tests;
