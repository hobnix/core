//! The layout of one job record, as it is in its file.

use serde::{Deserialize, Serialize};

/// `step` of a record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// The number of the step the job is on.
    pub n: i64,
    /// How many steps there are.
    pub of: i64,
    /// What this step does, for a person to read.
    pub text: String,
    /// Keys this code does not know (a newer writer or Python): kept, written after the known ones.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// `progress` of a record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// How much of the work is done.
    pub done: i64,
    /// How much work there is.
    pub total: i64,
    /// What `done` and `total` count, such as files.
    pub unit: String,
    /// Keys this code does not know (a newer writer or Python): kept, written after the known ones.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// `error` of a record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorInfo {
    /// A fixed word for programs, such as `exit`, `interrupted` or `input_timeout`.
    pub category: String,
    /// The same for a person to read.
    pub message: String,
    /// Keys this code does not know (a newer writer or Python): kept, written after the known ones.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// `cancel` of a record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cancel {
    /// The login name of who asked for it, when known.
    pub requested_by: Option<String>,
    /// When it was asked for.
    pub at: String,
    /// False when stopping this job half way can leave a half-done change behind.
    pub safe: bool,
    /// Keys this code does not know (a newer writer or Python): kept, written after the known ones.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// `waiting` of a record (ADR 0018): the pending question. Never an answer, never a default for a secret.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)] // a reader takes what is there: a record from another writer may lack fields
pub struct Waiting {
    /// The number of the question; an answer names it.
    pub seq: i64,
    /// The name of the setting the answer is for.
    pub key: String,
    /// The question as a person reads it.
    pub label: String,
    /// What sort of answer is asked for: `text`, `secret` or `choice`.
    pub kind: String,
    /// What an empty answer stands for; never there for a secret.
    pub default: Option<String>,
    /// The pattern the answer has to match.
    pub pattern: Option<String>,
    /// The answers to choose from.
    pub choices: Option<Vec<String>>,
    /// Why the answer before was not accepted.
    pub error: Option<String>,
    /// How many times this has been asked, this time included.
    pub attempt: i64,
    /// When it was asked.
    pub asked: String,
    /// Keys this code does not know (a newer writer or Python): kept, written after the known ones.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// One job record. The field order is the order in the file (ADR 0004 decision 3); every key is always written, absent = null.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// The name of the job for good, and of its file: `<date>-<time>-<slug>-<four letters>`.
    pub id: Option<String>,
    /// The short name inside the id.
    pub slug: Option<String>,
    /// What the job does, for a person to read.
    pub description: Option<String>,
    /// What started it: `cli`, `web`, `timer` or `extension`.
    pub source: Option<String>,
    /// The login name of the person who started it.
    pub initiator: Option<String>,
    /// The systemd unit that runs it.
    pub unit: Option<String>,
    /// When the record was made. Like all times here: UTC, as [`format_iso`](super::format_iso) writes it.
    pub queued: Option<String>,
    /// When the work began.
    pub started: Option<String>,
    /// When the job ended, however it ended.
    pub ended: Option<String>,
    /// `queued`, `running`, `waiting`, `ok`, `failed`, `cancelled`, `interrupted` or `skipped`.
    pub state: Option<String>,
    /// The exit status of the command, once there is one.
    pub exit: Option<i64>,
    /// Where the job is among its steps.
    pub step: Option<Step>,
    /// How far a countable piece of work has come.
    pub progress: Option<Progress>,
    /// Why the job did not end well.
    pub error: Option<ErrorInfo>,
    /// What the job made; the keys depend on the job.
    pub result: Option<serde_json::Value>,
    /// Who cancelled the job and when.
    pub cancel: Option<Cancel>,
    /// The version of this layout.
    pub version: Option<i64>,
    /// ADR 0018: id of the orchestration job this one belongs to.
    pub parent: Option<String>,
    /// ADR 0018: `orchestration` or `step`.
    pub kind: Option<String>,
    /// ADR 0018: the pending question while the state is `waiting`.
    pub waiting: Option<Waiting>,
    /// The row key (web/src/jobkey.js: area and arguments, "apps remove nextcloud"); set by the Python writer, kept by every rewrite here.
    #[serde(default)]
    pub key: Option<String>,
}

impl Record {
    pub(super) fn is_active(&self) -> bool {
        matches!(
            self.state.as_deref(),
            Some("queued" | "running" | "waiting")
        )
    }
}

/// An argument left empty is an absent field.
pub(super) fn non_empty(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_nested_keys_survive_a_round_trip() {
        let json = r#"{"id":"x","error":{"category":"exit","message":"m","hint":"keep me"},"cancel":{"requested_by":null,"at":"t","safe":true,"why":1},"result":{"b":2,"a":[1,2]}}"#;
        let record: Record = serde_json::from_str(json).unwrap();
        let out = serde_json::to_string(&record).unwrap();
        assert!(out.contains(r#""hint":"keep me""#));
        assert!(out.contains(r#""why":1"#));
        assert!(out.contains(r#""a":[1,2]"#));
    }
}
