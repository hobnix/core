//! The protocol between hobnix-web and hobnixd on `/run/hobnixd/web.sock` (ADR 0037, #1429): one JSON object per line. Both sides write
//! [`Hello`] first; hobnix-web then writes one [`Request`] and hobnixd answers one [`Reply`]. Lines are at most [`MAX_LINE`] bytes, a request line at most [`MAX_REQUEST_LINE`]. This
//! module is plain data and std I/O; the sockets themselves belong to the daemon and the web crates.

pub mod codec;
mod message;

pub use message::{
    AuthOutcome, AuthRequest, BoardRequest, ChangeOutcome, Credential, Domain, EventsOpened,
    EventsRequest, EventsSubscribeRequest, Fact, FileOutcome, FileRequest, FileRoute, Hello,
    JobLine, JobStreamRequest, LiveOutcome, LiveRefreshRequest, LiveSampleRequest, LogLine,
    LogStreamRequest, MAX_PRESENTED, NetmapLine, NetmapStreamRequest, PageValues, PairRequest,
    Password, PlanRequest, Presented, ReadOutcome, ReadRequest, Reply, Request, RestRequest,
    RestRoute, SIGNIN_OPERATIONS, SecretField, SetCookie, SigninAnswer, SigninRequest,
    StartRequest, StreamLine, StreamOpened, TerminalInput, TerminalLine, TerminalOpenRequest,
    TerminalOpened, TicketOutcome, TicketRequest,
};

/// The protocol number both sides send in [`Hello`]; a change that an old peer cannot read raises it.
pub const PROTOCOL: u32 = 1;
/// The longest line either side reads, without its newline (1 MiB), except the request line of the web socket: a longer line is
/// refused without reading it whole (ADR 0037 rule 7).
pub const MAX_LINE: usize = 1 << 20;
/// The longest request line the daemon reads on the web socket (4 MiB + 64 KiB): a file manager selection of 4 MiB
/// (`FM_SELECTION_BYTES` of web-serve.py) and the other fields of the line. Replies and the hello stay at [`MAX_LINE`].
pub const MAX_REQUEST_LINE: usize = (4 << 20) + (64 << 10);
/// The web service could not reach hobnixd (scripts/lib/error-codes.tsv, layer `run`).
pub const DAEMON_AWAY: &str = "daemon.away";
/// hobnixd and the web service speak another [`PROTOCOL`] (scripts/lib/error-codes.tsv, layer `run`).
pub const DAEMON_PROTOCOL: &str = "daemon.protocol";
/// A request line was longer than [`MAX_REQUEST_LINE`] (scripts/lib/error-codes.tsv, layer `run`).
pub const DAEMON_LINE_TOO_LONG: &str = "daemon.line-too-long";
/// hobnixd does not answer the session operations: `signin` is not in `webRustRoutes` (scripts/lib/error-codes.tsv, layer `run`).
pub const DAEMON_DISABLED: &str = "daemon.disabled";

#[cfg(test)]
mod tests;
