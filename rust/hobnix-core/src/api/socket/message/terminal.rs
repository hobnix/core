//! The ticket of the browser terminal and of the graphical VM console (#1432 step 5): `POST /api/terminal` and `POST /api/vmconsole`
//! of scripts/web-serve.py. A ticket is the one thing the page needs to open the WebSocket: hobnixd issues it after the same gates
//! as before (session, CSRF, role, switch, target, lock, limit) and redeems it once when the WebSocket opens. hobnix-web decides nothing.

use serde::{Deserialize, Serialize};

use super::{AuthOutcome, Credential};

/// `POST /api/terminal {target}`: a ticket for one terminal.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketRequest {
    /// The cookie of the session and its CSRF token.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
    /// The target as the page sent it (`host` or the name of an instance); empty when it was not a string.
    pub target: String,
}

/// The answer to a [`TicketRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case", deny_unknown_fields)]
pub enum TicketOutcome {
    /// The ticket: 30 seconds, one use, for this session and this target.
    Issued {
        /// The ticket.
        ticket: String,
    },
    /// The session, the CSRF token or the role was refused: the answer of the `auth` operation (a [`AuthOutcome::Refused`]).
    Refused {
        /// The refusal.
        refusal: AuthOutcome,
    },
    /// The browser terminal is switched off (403).
    Off,
    /// The target is no host or instance name (400).
    BadTarget,
    /// The storage is locked and the target is an instance (409).
    Locked,
    /// Too many tickets wait to be used (429).
    TooMany,
}

/// `GET /api/terminal/ws?ticket=...` (the WebSocket upgrade) : open the terminal the ticket was made for. hobnixd answers a
/// [`TerminalOpened`], then writes [`TerminalLine`]s and reads [`TerminalInput`]s until one side closes.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalOpenRequest {
    /// The cookie of the session.
    pub credential: Credential,
    /// The client address after the proxy rules.
    pub client: String,
    /// The ticket of the query, as sent.
    pub ticket: String,
}

/// The first line the daemon writes after a [`TerminalOpenRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case", deny_unknown_fields)]
pub enum TerminalOpened {
    /// The shell runs: lines follow.
    Open,
    /// The browser terminal is switched off (403).
    Off,
    /// No session, or no ticket of this session that is still good (403 `ticket`).
    Ticket,
    /// The storage is locked and the target is an instance (409).
    Locked,
    /// Too many terminals are open (429).
    TooMany,
    /// The shell could not be started (500).
    Failed,
}

/// One line the daemon writes to an open terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase", deny_unknown_fields)]
pub enum TerminalLine {
    /// What the shell printed, as base64.
    Output {
        /// The bytes.
        data: String,
    },
    /// The terminal ends: the WebSocket closes with this code and reason (1000 the shell ended, 4001 idle, 4002 time limit, 4003 the
    /// session ended).
    End {
        /// The close code.
        code: u16,
        /// The close reason.
        reason: String,
    },
}

/// One line the web role writes to an open terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase", deny_unknown_fields)]
pub enum TerminalInput {
    /// What the person typed, as base64.
    Input {
        /// The bytes.
        data: String,
    },
    /// The page has a new size; hobnixd checks the bounds.
    Resize {
        /// Columns.
        columns: i64,
        /// Rows.
        rows: i64,
    },
}
