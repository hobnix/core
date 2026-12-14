//! The one-time console code of the first setup (`scripts/first_run.py`, ADR 0022): how a typed code is read, its hash in first-run.json,
//! the password rules of the setup, and the check of a code against the parsed file. The file itself, its lock and the password change
//! belong to the caller.

use super::{same_secret, sha256_hex};
use serde_json::{Map, Number, Value};

/// The letters of a code: no 0, O, 1 or I (it is read from a screen and typed).
pub const ALPHABET: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Letters of a code without dashes: four groups of five.
pub const CODE_LEN: usize = 20;
/// Wrong codes that burn a code for good.
pub const MAX_FAILS: f64 = 5.0;
/// The shortest new password.
pub const MIN_PASSWORD: usize = 10;
/// The longest password, in characters.
pub const MAX_PASSWORD: usize = 256;

/// What a person typed as the canonical code: any case, with or without dashes, spaces and tabs. `None` when it cannot be a code (also
/// for input longer than 64 characters).
pub fn normalize(typed: &str) -> Option<String> {
    if typed.chars().count() > 64 {
        return None;
    }
    let code: String = typed
        .to_uppercase()
        .chars()
        .filter(|character| !matches!(character, '-' | ' ' | '\t'))
        .collect();
    (code.chars().count() == CODE_LEN && code.chars().all(|character| ALPHABET.contains(character)))
        .then_some(code)
}

/// The hash first-run.json keeps of a canonical code: sha256 hex of `hs-first-run:` + code.
pub fn hash(code: &str) -> String {
    sha256_hex(&format!("hs-first-run:{code}"))
}

/// `None` when the setup may set this password, else the sentence to show.
pub fn password_problem(password: &str) -> Option<&'static str> {
    let len = password.chars().count();
    if len < MIN_PASSWORD {
        return Some("The password needs at least 10 characters.");
    }
    if len > MAX_PASSWORD
        || password
            .chars()
            .any(|character| character < ' ' || character == '\u{7f}')
    {
        return Some("The password may be up to 256 characters, on one line.");
    }
    None
}

/// The answer of [`redeem`].
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// No setup on this server (no file, or a state that is neither pending nor done).
    None,
    /// The setup is done already.
    Done,
    /// The code was burned by earlier wrong codes; nothing to write.
    Burned,
    /// The code expired.
    Expired,
    /// A wrong code: write `record` (one more failure). `burned` when this failure burned the code.
    Wrong {
        /// The record with the failure counted; every other field stays.
        record: Map<String, Value>,
        /// True when this was the last allowed failure.
        burned: bool,
    },
    /// The right code: set the password while still holding the lock; on success write [`done_record`], else keep the file (the code
    /// stays usable).
    Good,
}

/// A number field of the record as Python's `d.get(key, 0)`; a field that is not a number counts as 0.
fn number(record: &Map<String, Value>, key: &str) -> f64 {
    record.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

/// Checks `typed` against the parsed first-run.json (`None` when it is missing or unreadable) at `now`, in the order of `FirstRun.redeem`.
pub fn redeem(record: Option<&Value>, now: f64, typed: &str) -> Outcome {
    let Some(record) = record.and_then(Value::as_object) else {
        return Outcome::None;
    };
    match record.get("state").and_then(Value::as_str) {
        Some("done") => return Outcome::Done,
        Some("pending") => {}
        _ => return Outcome::None,
    }
    if number(record, "fails") >= MAX_FAILS {
        return Outcome::Burned;
    }
    if number(record, "expires") <= now {
        return Outcome::Expired;
    }
    let stored = record.get("hash").and_then(Value::as_str).unwrap_or("");
    if normalize(typed).is_some_and(|code| same_secret(&hash(&code), stored)) {
        return Outcome::Good;
    }
    let mut record = record.clone();
    let fails = count_failure(record.get("fails"));
    let burned = fails.as_f64().unwrap_or(0.0) >= MAX_FAILS;
    record.insert("fails".to_owned(), Value::Number(fails));
    Outcome::Wrong { record, burned }
}

/// `fails + 1`, an integer stays an integer and a float a float (Python `d.get("fails", 0) + 1`).
fn count_failure(fails: Option<&Value>) -> Number {
    match fails.and_then(Value::as_number) {
        Some(n) if n.is_i64() || n.is_u64() => {
            Number::from(n.as_i64().unwrap_or(i64::MAX).saturating_add(1))
        }
        Some(n) => {
            Number::from_f64(n.as_f64().unwrap_or(0.0) + 1.0).unwrap_or_else(|| Number::from(1))
        }
        None => Number::from(1),
    }
}

/// The record of a done setup, bound to `user`: the web wizard after the password is still to be shown.
pub fn done_record(user: &str, now: f64) -> Value {
    let mut record = Map::new();
    record.insert("state".to_owned(), Value::from("done"));
    record.insert("user".to_owned(), Value::from(user));
    record.insert(
        "done".to_owned(),
        Number::from_f64(now).map_or(Value::Null, Value::Number),
    );
    record.insert("wizard".to_owned(), Value::from("open"));
    Value::Object(record)
}
