//! `RequestIds` of scripts/web-serve.py: the answer of each start that carried a request id, for 24 hours, per actor. The same click
//! sent again runs nothing and gets the first answer; the id with another change is refused. In memory only: after a restart of
//! hobnixd a core job still has one job per id (its record, `jobs::request`), any other start sent again runs again, as with
//! web-serve.py. Never a secret, never the input (only its digest).

use hobnix_core::jobs::{REQUEST_ID_SECONDS, RequestId};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The most answers kept; the oldest goes first.
const MOST: usize = 10_000;
/// How long a second send waits for the run of the first one (web-serve.py `CHANGE_LIMIT`).
const WAIT: Duration = Duration::from_mins(1);

/// What a request id stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Asked {
    pub(super) area: String,
    pub(super) args: Vec<String>,
    pub(super) confirm: Option<String>,
    /// sha256 of the input, empty without one.
    pub(super) input: String,
}

#[derive(Debug)]
struct Kept {
    asked: Asked,
    answer: Value,
    at: Instant,
}

#[derive(Debug, Default)]
struct State {
    kept: HashMap<String, Kept>,
    running: HashSet<String>,
}

impl State {
    fn drop_old(&mut self) {
        let longest = Duration::from_secs(REQUEST_ID_SECONDS.unsigned_abs());
        self.kept.retain(|_, kept| kept.at.elapsed() < longest);
    }
}

/// What a claim found.
#[derive(Debug)]
pub(super) enum Claim<'a> {
    /// The answer of the first send.
    Repeat(Value),
    /// The id was used for another change.
    Reused,
    /// The first send still runs after the wait.
    Busy,
    /// Run the change; the claim ends when the guard is dropped.
    Run(Running<'a>),
}

/// The run of one request id.
#[derive(Debug)]
pub(super) struct Running<'a> {
    requests: &'a Requests,
    id: RequestId,
}

impl Running<'_> {
    /// Keeps the answer, without what it holds in `secret`.
    pub(super) fn keep(&self, asked: Asked, mut answer: Value) {
        if let Value::Object(object) = &mut answer {
            object.remove("secret");
        }
        let mut state = self.requests.locked();
        state.drop_old();
        if state.kept.len() >= MOST {
            let oldest = state
                .kept
                .iter()
                .min_by_key(|(_, kept)| kept.at)
                .map(|(id, _)| id.clone());
            if let Some(oldest) = oldest {
                state.kept.remove(&oldest);
            }
        }
        let at = Instant::now();
        let id = self.id.as_str().to_owned();
        state.kept.insert(id, Kept { asked, answer, at });
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.requests.locked().running.remove(self.id.as_str());
        self.requests.done.notify_all();
    }
}

/// The answers by request id; the id is already scoped to its actor ([`RequestId::for_actor`]).
#[derive(Debug, Default)]
pub(super) struct Requests {
    state: Mutex<State>,
    done: Condvar,
}

impl Requests {
    fn locked(&self) -> MutexGuard<'_, State> {
        // a thread that panicked while it held the lock left the data as it was
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn claim(&self, id: &RequestId, asked: &Asked) -> Claim<'_> {
        let (mut state, waited) = self
            .done
            .wait_timeout_while(self.locked(), WAIT, |state| {
                state.running.contains(id.as_str())
            })
            .unwrap_or_else(PoisonError::into_inner);
        state.drop_old();
        if let Some(kept) = state.kept.get(id.as_str()) {
            return if kept.asked == *asked {
                Claim::Repeat(kept.answer.clone())
            } else {
                Claim::Reused
            };
        }
        if waited.timed_out() && state.running.contains(id.as_str()) {
            return Claim::Busy;
        }
        state.running.insert(id.as_str().to_owned());
        Claim::Run(Running {
            requests: self,
            id: id.clone(),
        })
    }

    /// Makes every kept answer `age` older, for a test.
    #[cfg(test)]
    pub(super) fn age_for_test(&self, age: Duration) {
        for kept in self.locked().kept.values_mut() {
            kept.at = kept.at.checked_sub(age).unwrap_or(kept.at);
        }
    }
}
