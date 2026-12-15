//! The tickets of the browser terminal (`Terminals` of `scripts/web_terminal.py`, #1432 step 5): a ticket lasts 30 seconds, is used once,
//! and belongs to one session and one target. hobnixd issues it after the gates of `_terminal_ticket` and redeems it when the
//! WebSocket opens (the next step); the open terminals are counted per session and in all. Nothing here writes a ticket, a keystroke or
//! an answer of the shell to a log.

use crate::web_socket::auth::Signin;
use hobnix_core::api::socket::{Credential, TicketOutcome, TicketRequest};
use hobnix_core::auth::{hex, session_hash};
use hobnix_core::system::Host;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// How long a ticket may wait to be used, in seconds (`TICKET_TTL`).
pub const TICKET_TTL: u64 = 30;
/// Tickets waiting to be used (`MAX_PENDING`).
pub const MAX_PENDING: usize = 32;
/// Terminals open at once, and per session (`MAX_TOTAL`, `MAX_PER_SESSION`).
pub const MAX_TOTAL: usize = 4;
/// Terminals one session may hold open.
pub const MAX_PER_SESSION: usize = 2;
/// The longest name of a target (`TARGET_RE`: a lower-case letter, then up to 40 lower-case letters, digits and dashes).
const TARGET_LENGTH: usize = 41;

/// The limits of one ticket book.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Seconds a ticket lasts.
    pub ttl: u64,
    /// Tickets waiting at once.
    pub pending: usize,
    /// Open terminals in all.
    pub total: usize,
    /// Open terminals per session.
    pub per_session: usize,
}

impl Limits {
    /// The limits of the browser terminal.
    pub const TERMINAL: Limits = Limits {
        ttl: TICKET_TTL,
        pending: MAX_PENDING,
        total: MAX_TOTAL,
        per_session: MAX_PER_SESSION,
    };
}

/// A ticket waiting: the session (its hash), the target and the second it ends.
#[derive(Debug)]
struct Waiting {
    session: String,
    target: String,
    until: u64,
}

#[derive(Debug, Default)]
struct State {
    tickets: HashMap<String, Waiting>,
    open: HashMap<String, usize>,
}

fn held(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// True when `target` is `host` or an instance name.
pub fn valid_target(target: &str) -> bool {
    let mut chars = target.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && target.len() <= TARGET_LENGTH
        && chars.all(|next| next.is_ascii_lowercase() || next.is_ascii_digit() || next == '-')
}

/// Constant-time equality of two texts.
fn same(left: &str, right: &str) -> bool {
    left.len() == right.len()
        && left
            .bytes()
            .zip(right.bytes())
            .fold(0_u8, |all, (one, other)| all | (one ^ other))
            == 0
}

/// The ticket book and the count of open terminals.
#[derive(Debug)]
pub struct Tickets {
    host: Host,
    limits: Limits,
    state: Arc<Mutex<State>>,
}

impl Tickets {
    /// A book that draws its tickets from the random source of `host`.
    pub fn new(host: Host, limits: Limits) -> Tickets {
        Tickets {
            host,
            limits,
            state: Arc::new(Mutex::new(State::default())),
        }
    }

    /// A ticket for `target` and the session `session` (its hash) at second `now`; None when too many wait or the random source fails.
    pub fn issue(&self, session: &str, target: &str, now: u64) -> Option<String> {
        let mut bytes = [0_u8; 24];
        self.host.kernel().fill_random(&mut bytes).ok()?;
        let ticket = hex(&bytes);
        let mut state = held(&self.state);
        state.tickets.retain(|_, waiting| waiting.until >= now);
        if state.tickets.len() >= self.limits.pending {
            return None;
        }
        state.tickets.insert(
            ticket.clone(),
            Waiting {
                session: session.to_owned(),
                target: target.to_owned(),
                until: now.saturating_add(self.limits.ttl),
            },
        );
        Some(ticket)
    }

    /// The target of `ticket` when it belongs to `session` and is not over. The ticket is gone after the first try, right or wrong.
    pub fn redeem(&self, ticket: &str, session: &str, now: u64) -> Option<String> {
        let waiting = held(&self.state).tickets.remove(ticket)?;
        (waiting.until >= now && !session.is_empty() && same(&waiting.session, session))
            .then_some(waiting.target)
    }

    /// A place for one more open terminal of `session`; None at the limits. The place is given back when the guard drops.
    pub fn acquire(&self, session: &str) -> Option<Open> {
        let mut state = held(&self.state);
        let all: usize = state.open.values().sum();
        let mine = state.open.get(session).copied().unwrap_or_default();
        if all >= self.limits.total || mine >= self.limits.per_session {
            return None;
        }
        state.open.insert(session.to_owned(), mine + 1);
        Some(Open {
            state: Arc::clone(&self.state),
            session: session.to_owned(),
        })
    }

    /// Tickets waiting and terminals open (for tests and the status line).
    pub fn counts(&self) -> (usize, usize) {
        let state = held(&self.state);
        (state.tickets.len(), state.open.values().sum())
    }
}

/// An open terminal's place; dropping it gives the place back.
#[derive(Debug)]
pub struct Open {
    state: Arc<Mutex<State>>,
    session: String,
}

impl Drop for Open {
    fn drop(&mut self) {
        let mut state = held(&self.state);
        match state.open.get(&self.session).copied() {
            Some(count) if count > 1 => {
                state.open.insert(self.session.clone(), count - 1);
            }
            _ => {
                state.open.remove(&self.session);
            }
        }
    }
}

/// The second now, as whole seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// `POST /api/terminal`: the gates of `_terminal_ticket`, in its order, then a ticket.
pub fn terminal_ticket(
    tickets: &Tickets,
    signin: &Signin,
    request: &TicketRequest,
    now: u64,
) -> TicketOutcome {
    let principal = match signin.authenticate(&request.credential, &request.client, true) {
        Ok(principal) => principal,
        Err(refusal) => return TicketOutcome::Refused { refusal },
    };
    // a shell on the host: no row in the role table, so admin only; a token never gets this word
    if let Err(refusal) = signin.allowed(&principal, &["terminal"], true, &[]) {
        return TicketOutcome::Refused { refusal };
    }
    if !signin.terminal_on() {
        return TicketOutcome::Off;
    }
    if !valid_target(&request.target) {
        return TicketOutcome::BadTarget;
    }
    if request.target != "host" && signin.storage_locked() {
        return TicketOutcome::Locked;
    }
    let Credential::Cookie { token, .. } = &request.credential else {
        // a token never gets here: `allowed` refused it above
        return TicketOutcome::TooMany;
    };
    match tickets.issue(&session_hash(token.expose()), &request.target, now) {
        Some(ticket) => TicketOutcome::Issued { ticket },
        None => TicketOutcome::TooMany,
    }
}

pub mod pty;
pub mod relay;

#[cfg(test)]
mod tests;
