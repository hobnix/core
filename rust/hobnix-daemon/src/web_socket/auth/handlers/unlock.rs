//! `POST /api/unlock` (`_unlock` of scripts/web-serve.py): the passphrase of the locked storage. The order: the role of the row, the shape of
//! the passphrase, the throttle, whether the storage is locked, whether another unlock runs; then `hs sys unlock stdin` with the
//! passphrase on its input, in a unit of its own. The sentence of the answer never holds the passphrase, and nothing logs it.

use super::super::service::Signin;
use crate::web_socket::auth::Principal;
use crate::web_socket::page::now_seconds;
use hobnix_core::Secret;
use hobnix_core::api::socket::{ChangeOutcome, Presented};
use hobnix_core::log::Level;
use hobnix_core::unlock::{self, Status};
use serde_json::json;
use std::sync::TryLockError;

/// The longest passphrase, in characters.
const LONGEST: usize = 256;

fn said(code: u16, status: &str, reason: &str) -> ChangeOutcome {
    ChangeOutcome::Answer {
        code,
        body: json!({"status": status, "reason": reason}),
    }
}

/// True for a passphrase of one line: not empty, at most [`LONGEST`] characters, no control character.
fn is_passphrase(text: &str) -> bool {
    let count = text.chars().count();
    count > 0
        && count <= LONGEST
        && !text
            .chars()
            .any(|character| character < ' ' || character == '\u{7f}')
}

impl Signin {
    /// The answer to an unlock after the session and its CSRF token were checked.
    pub fn unlock(
        &self,
        principal: &Principal,
        passphrase: Option<&Presented>,
        client: &str,
    ) -> ChangeOutcome {
        if let Err(refusal) = self.allowed(principal, &["unlock", "stdin"], true, &[]) {
            return ChangeOutcome::Refused { refusal };
        }
        let Some(passphrase) = passphrase
            .map(Presented::expose)
            .filter(|text| is_passphrase(text))
        else {
            return said(
                400,
                "failed",
                "Enter the passphrase (one line, up to 256 characters).",
            );
        };
        let keys = [format!("unlock-ip:{client}"), "unlock".to_owned()];
        let key_refs = [keys[0].as_str(), keys[1].as_str()];
        if let Some(too_many) = self.throttled(&key_refs) {
            return too_many;
        }
        if !self.locked() {
            return said(409, "failed", "The storage is not locked.");
        }
        let running = match self.unlocking.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => {
                return said(409, "busy", "An unlock is already running.");
            }
        };
        let line = Secret::new(format!("{passphrase}\n"));
        let (code, output) = self.host.scripts().unlock(&line);
        drop(running);
        let result = unlock::parse(code, &output, passphrase);
        let word = match result.status {
            Status::Ok => "ok",
            Status::Failed => "failed",
        };
        self.count_unlock(result.status, &result.reason, &key_refs);
        self.journal.write(
            Level::Info,
            "web_unlock",
            &[
                ("user", &principal.user),
                ("from", client),
                ("status", word),
            ],
        );
        let http = match result.status {
            Status::Ok => 200,
            Status::Failed => 422,
        };
        ChangeOutcome::Answer {
            code: http,
            body: json!({"status": word, "reason": result.reason}),
        }
    }

    /// The 429 when the keys are locked for a while.
    fn throttled(&self, keys: &[&str]) -> Option<ChangeOutcome> {
        let wait = self.state().throttle.wait(now_seconds(), keys);
        (wait > 0).then(|| ChangeOutcome::Answer {
            code: 429,
            body: json!({
                "status": "failed",
                "reason": format!("Too many tries. Wait {wait} seconds."),
                "retry_after": wait,
            }),
        })
    }

    /// A failure counts for the throttle and waits the fail delay; a success clears the keys. A run that could not be started is not
    /// the person's failure.
    fn count_unlock(&self, status: Status, reason: &str, keys: &[&str]) {
        match status {
            Status::Failed if reason != unlock::NOT_RUN => {
                self.state().throttle.failed(now_seconds(), keys);
                self.fail_wait(0.0);
            }
            Status::Failed => {}
            Status::Ok => self.state().throttle.ok(keys),
        }
    }
}
