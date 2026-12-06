//! `Authorization: Bearer <token>` (ADR 0012 decisions 4 to 6, ADR 0039 D4): web-serve.py `_bearer_refused` over
//! `token_store.TokenAuth.check`, in their order. The address is counted like a wrong password (key `tok:<address>`), the token id by
//! the limiter. The token file is read again when its time or size changed; `hobnix token-store` is its one writer.

use super::access::{Principal, refused};
use super::service::Signin;
use crate::web_socket::page::now_seconds;
use hobnix_core::api::socket::AuthOutcome;
use hobnix_core::auth::token::is_token;
use hobnix_core::auth::{Role, TokenRecord, TokenStore, token_id};
use hobnix_core::log::Level;
use std::path::PathBuf;
use std::sync::PoisonError;
use std::time::{Duration, SystemTime};

/// The `Retry-After` of a locked token id: web-serve.py sends the whole lock, whatever is left of it.
const LIMIT_RETRY: u64 = 300;

/// The rows of the token file, kept until the file changes.
#[derive(Debug)]
pub(super) struct TokenRows {
    store: TokenStore,
    stamp: Option<(SystemTime, u64)>,
    rows: Vec<TokenRecord>,
}

impl TokenRows {
    /// The rows of the file at `path`, read at the first question.
    pub(super) fn new(path: PathBuf) -> TokenRows {
        TokenRows {
            store: TokenStore::new(path),
            stamp: None,
            rows: Vec::new(),
        }
    }

    /// The rows now: read again when the time or the size of the file changed; a file that cannot be seen has none.
    fn fresh(&mut self) -> &[TokenRecord] {
        let stamp = std::fs::metadata(self.store.path())
            .ok()
            .and_then(|meta| Some((meta.modified().ok()?, meta.len())));
        if stamp.is_none() || stamp != self.stamp {
            self.rows = if stamp.is_some() {
                self.store.rows()
            } else {
                Vec::new()
            };
            self.stamp = stamp;
        }
        &self.rows
    }

    /// The row of `token` (every hash compared in constant time) and whether any row has its id.
    pub(super) fn find(&mut self, token: &str) -> (Option<TokenRecord>, bool) {
        let id = token_id(token);
        let rows = self.fresh();
        let hit = rows.iter().fold(
            None,
            |hit, row| if row.matches(token) { Some(row) } else { hit },
        );
        (hit.cloned(), rows.iter().any(|row| row.id == id))
    }
}

/// A refused token: status, sentence, the id it named (for the log) and whether the address counts a failure.
struct Failure {
    status: u16,
    text: String,
    id: Option<String>,
    count: bool,
}

fn failure(status: u16, text: impl Into<String>, id: Option<&str>, count: bool) -> Failure {
    Failure {
        status,
        text: text.into(),
        id: id.map(str::to_owned),
        count,
    }
}

/// The token of the header: after `Bearer ` (any case), without the spaces around it; "" when the header is not a bearer header.
fn presented(header: &str) -> &str {
    let header = header.trim();
    match header.get(..7) {
        Some(prefix) if prefix.eq_ignore_ascii_case("bearer ") => {
            header.get(7..).unwrap_or_default().trim()
        }
        _ => "",
    }
}

impl Signin {
    /// The person of a bearer header, or the answer that refuses it (401 or 429, `WWW-Authenticate: Bearer` on a refused token).
    pub(super) fn bearer(&self, header: &str, client: &str) -> Result<Principal, AuthOutcome> {
        let key = format!("tok:{client}");
        let now = now_seconds();
        let wait = self.state().throttle.wait(now, &[key.as_str()]);
        if wait > 0 {
            let text = format!("Too many tries. Wait {wait} seconds.");
            return Err(refused(429, text, Some(wait), false));
        }
        let failed = match self.token_check(header, now) {
            Ok(principal) => return Ok(principal),
            Err(failed) => failed,
        };
        if failed.count {
            self.state().throttle.failed(now, &[key.as_str()]);
        }
        // the id, never the token
        self.journal.write(
            Level::Info,
            "web_token_refused",
            &[
                ("id", failed.id.as_deref().unwrap_or("-")),
                ("from", client),
            ],
        );
        let retry = (failed.status == 429).then_some(LIMIT_RETRY);
        Err(refused(failed.status, failed.text, retry, true))
    }

    /// `TokenAuth.check`: the shape, the id's lock, the row, its expiry, the owner's role now; the role is the lower of the token's and
    /// the owner's.
    fn token_check(&self, header: &str, now: f64) -> Result<Principal, Failure> {
        let token = presented(header);
        if !is_token(token) {
            return Err(failure(401, "That is not a token.", None, true));
        }
        let id = token_id(token);
        let wait = self.state().limiter.locked(now, id);
        if wait > 0 {
            let text = format!("Too many wrong tries for this token. Wait {wait} seconds.");
            return Err(failure(429, text, Some(id), false));
        }
        let (found, known) = self
            .tokens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .find(token);
        let Some(record) = found else {
            if known {
                self.state().limiter.failed(now, id);
            }
            return Err(failure(
                401,
                "That token is not valid.",
                known.then_some(id),
                true,
            ));
        };
        let whole_now = Duration::try_from_secs_f64(now).map_or(0, |at| at.as_secs());
        if u64::try_from(record.expires).map_or(true, |expires| expires <= whole_now) {
            self.state().limiter.failed(now, id);
            return Err(failure(401, "That token has expired.", Some(id), true));
        }
        let Some(owner) = self.owner_role(&record.owner, &record.realm, now) else {
            self.state().limiter.failed(now, id);
            let text = "The owner of that token can no longer sign in.";
            return Err(failure(401, text, Some(id), true));
        };
        self.state().limiter.ok(id);
        Ok(Principal {
            role: Role::from_session(Some(&record.role)).min(owner),
            user: record.owner,
            realm: record.realm,
            token: Some(id.to_owned()),
        })
    }
}
