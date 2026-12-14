//! The live-state lines of the web socket (#1431 step 6a): `POST /api/live/refresh` and `POST /api/live/sample` of
//! scripts/web-serve.py (`_live_refresh`, `_live_sample`), in their order: the credential and its CSRF token, then the topic and the
//! numbers, then the work. A refresh counts one topic up (`live.sh refresh <topic>`), a sample writes one delay (`state-db.py
//! live-sample`), both through [`hobnix_core::system`], never a command line.

use super::auth::features::FeatureSettings;
use super::auth::{Principal, Signin};
use crate::journal::Journal;
use hobnix_core::api::socket::{
    AuthOutcome, Credential, LiveOutcome, LiveRefreshRequest, LiveSampleRequest,
};
use hobnix_core::auth::sha256_hex;
use hobnix_core::log::Level;
use hobnix_core::system::Host;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Samples in one request (`SAMPLE_BATCH`).
const SAMPLE_BATCH: usize = 20;
/// Samples one session may send in a minute (`SAMPLE_PER_SESSION`).
const PER_SESSION: usize = 20;
/// Samples all sessions together may send in a minute (`SAMPLE_TOTAL`).
const TOTAL: usize = 120;
/// The longest delay a sample may name, in milliseconds.
const MAX_MS: u64 = 600_000;
/// The sliding window of the rate limit.
const WINDOW: Duration = Duration::from_mins(1);
/// A session map past this many entries is cleared of the ones without a sample in the window.
const MAX_SESSIONS: usize = 500;

const UNKNOWN_TOPIC: &str = "That topic is not known.";
const TOO_MANY: &str = "Too many samples; try again in a minute.";

/// The rate limit of the samples: a sliding minute per session and in total. In memory only.
#[derive(Debug, Default)]
struct SampleGate {
    all: Vec<Instant>,
    by: HashMap<String, Vec<Instant>>,
}

impl SampleGate {
    fn allow(&mut self, key: &str, now: Instant) -> bool {
        let recent = |at: &Instant| now.saturating_duration_since(*at) < WINDOW;
        self.all.retain(recent);
        let mut mine: Vec<Instant> = self.by.remove(key).unwrap_or_default();
        mine.retain(recent);
        let allowed = mine.len() < PER_SESSION && self.all.len() < TOTAL;
        if allowed {
            mine.push(now);
            self.all.push(now);
        }
        self.by.insert(key.to_owned(), mine);
        if self.by.len() > MAX_SESSIONS {
            self.by.retain(|_, times| !times.is_empty());
        }
        allowed
    }
}

/// What the live-state lines need: the topics there are, the scripts and the rate limit.
#[derive(Debug)]
pub struct LiveStore {
    host: Host,
    features: FeatureSettings,
    gate: Mutex<SampleGate>,
    journal: Journal,
}

fn answer(code: u16, body: Value) -> LiveOutcome {
    LiveOutcome::Answer { code, body }
}

fn bad(error: &str) -> LiveOutcome {
    answer(400, json!({ "error": error }))
}

/// The cookie and its CSRF token as `do_POST` checks them: a session, then the token. A bearer token never reaches here.
fn gate(signin: &Signin, credential: &Credential, client: &str) -> Result<Principal, LiveOutcome> {
    match credential {
        Credential::Cookie { .. } => signin
            .authenticate(credential, client, true)
            .map_err(|refusal| LiveOutcome::Refused { refusal }),
        Credential::Bearer { .. } => Err(LiveOutcome::Refused {
            refusal: AuthOutcome::Refused {
                status: 403,
                error: "A token can only plan and start changes.".to_owned(),
                retry_after: None,
                bearer: false,
                required: None,
                role: None,
            },
        }),
    }
}

/// The name for the log, as `re.sub(r"[^A-Za-z0-9._@-]", "_", user)`.
fn logged(user: &str) -> String {
    user.chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "._@-".contains(character) {
                character
            } else {
                '_'
            }
        })
        .collect()
}

impl LiveStore {
    /// The store for this installation: the topics of `lib/live-topics.tsv` in `HS_SCRIPTS`.
    pub fn from_env(host: Host, journal: Journal) -> LiveStore {
        LiveStore::new(
            host,
            FeatureSettings::from_vars(|name| std::env::var(name).ok()),
            journal,
        )
    }

    /// The store with the places of `features`.
    pub fn new(host: Host, features: FeatureSettings, journal: Journal) -> LiveStore {
        LiveStore {
            host,
            features,
            gate: Mutex::new(SampleGate::default()),
            journal,
        }
    }

    /// The answer to a refresh.
    pub fn refresh(&self, signin: &Signin, request: &LiveRefreshRequest) -> LiveOutcome {
        let principal = match gate(signin, &request.credential, &request.client) {
            Ok(principal) => principal,
            Err(refusal) => return refusal,
        };
        let known = self.features.topic_names();
        let Some(topic) = request
            .topic
            .as_deref()
            .filter(|topic| known.contains(*topic))
        else {
            return bad(UNKNOWN_TOPIC);
        };
        // best effort, as `ls.cli_refresh`: a failed count is logged and the page still gets its answer
        if let Err(error) = self.host.scripts().refresh_topics(&[topic.to_owned()]) {
            self.journal.write(
                Level::Warn,
                "live_refresh_failed",
                &[("error", &error.to_string())],
            );
        }
        self.journal.write(
            Level::Info,
            "live_refresh",
            &[("user", &logged(&principal.user)), ("topic", topic)],
        );
        answer(200, json!({"ok": true}))
    }

    /// The answer to a batch of delay samples.
    pub fn sample(&self, signin: &Signin, request: &LiveSampleRequest) -> LiveOutcome {
        if let Err(refusal) = gate(signin, &request.credential, &request.client) {
            return refusal;
        }
        let known = self.features.topic_names();
        let samples = match checked(&request.samples, &known) {
            Ok(samples) => samples,
            Err(refusal) => return refusal,
        };
        let key = match &request.credential {
            Credential::Cookie { token, .. } => sha256_hex(token.expose()),
            Credential::Bearer { .. } => String::new(),
        };
        let allowed = self
            .gate
            .lock()
            .is_ok_and(|mut gate| gate.allow(&key, Instant::now()));
        if !allowed {
            return answer(429, json!({ "error": TOO_MANY }));
        }
        for (topic, ms) in samples {
            // a sample is best effort
            if let Err(error) = self.host.scripts().live_sample(topic, ms) {
                self.journal.write(
                    Level::Debug,
                    "live_sample_failed",
                    &[("error", &error.to_string())],
                );
            }
        }
        answer(200, json!({"ok": true}))
    }
}

/// The samples as `_live_sample` checks them, in its order: a list of 1 to [`SAMPLE_BATCH`] objects, then each topic, then each delay.
fn checked<'a>(
    raw: &'a Value,
    known: &BTreeSet<String>,
) -> Result<Vec<(&'a str, u32)>, LiveOutcome> {
    let shape = || {
        bad(&format!(
            "samples must be a list of 1 to {SAMPLE_BATCH} {{topic, ms}}."
        ))
    };
    let list = raw.as_array().ok_or_else(shape)?;
    if !(1..=SAMPLE_BATCH).contains(&list.len()) || !list.iter().all(Value::is_object) {
        return Err(shape());
    }
    let mut out = Vec::new();
    for sample in list {
        let topic = sample
            .get("topic")
            .and_then(Value::as_str)
            .filter(|topic| known.contains(*topic))
            .ok_or_else(|| bad(UNKNOWN_TOPIC))?;
        let ms = sample
            .get("ms")
            .and_then(Value::as_u64)
            .filter(|ms| *ms <= MAX_MS)
            .and_then(|ms| u32::try_from(ms).ok())
            .ok_or_else(|| bad("ms must be a whole number of milliseconds from 0 to 600000."))?;
        out.push((topic, ms));
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
