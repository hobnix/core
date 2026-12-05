//! The `job.*` events of a core job (ADR 0005 rule 9): the kind, subject, text and payload lib/job.sh writes for a shell job at the
//! same transition, each sent after its record write. The level is the kind's (lib/event-kinds.tsv), never set here; the rows go
//! through the same writer as the shell's (lib/event-emit.sh), so trimming, retention and the web's poke are the same too.

use super::Outcome;
use crate::system::Host;
use crate::{Error, Result};
use serde_json::Value;

/// The exit status the record of a failed or refused core job gets (`StoreBook::end`).
const FAILED_EXIT: u8 = 1;

/// One `job.*` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobEvent {
    /// The kind, a row of lib/event-kinds.tsv.
    pub kind: &'static str,
    /// The job id.
    pub subject: String,
    /// The one line the row shows.
    pub text: String,
    /// The JSON object of the row; None writes none.
    pub payload: Option<String>,
}

impl JobEvent {
    fn new(kind: &'static str, job: &str, text: &str, payload: Option<String>) -> Self {
        Self {
            kind,
            subject: job.to_string(),
            text: text.to_string(),
            payload,
        }
    }

    /// The job was claimed (`hs_job_record new`).
    pub fn queued(job: &str) -> Self {
        Self::new("job.queued", job, "job queued", None)
    }

    /// The job began (`hs_job_record run`); `key` is its row key.
    pub fn running(job: &str, key: Option<&str>) -> Self {
        Self::new("job.running", job, "job started", key_payload(key))
    }

    /// The job ended as `outcome` says (`hs_job_record finish` and `skip`): a refused job is `failed`, as its record is.
    pub fn ended(job: &str, key: Option<&str>, outcome: &Outcome) -> Self {
        match outcome {
            Outcome::Done => Self::new("job.ok", job, "job finished", key_payload(key)),
            Outcome::Failed(_) | Outcome::Refused(_) => Self::new(
                "job.failed",
                job,
                &format!("job failed (exit {FAILED_EXIT})"),
                Some(failed_payload(key)),
            ),
            Outcome::Skipped(reason) => Self::new("job.skipped", job, reason, None),
            Outcome::Cancelled => Self::new("job.cancelled", job, "job stopped", None),
        }
    }

    /// The end event of a record that ended in `state` (`JobBook::end`) after `outcome`: the record decides, so a failed job whose
    /// stop was requested is `cancelled` here too, as lib/job.sh's `finish` sends it.
    pub fn ended_in(job: &str, key: Option<&str>, outcome: &Outcome, state: &str) -> Self {
        if state == "cancelled" {
            return Self::ended(job, key, &Outcome::Cancelled);
        }
        Self::ended(job, key, outcome)
    }

    /// The job ended `failed` before it ran: its unit was not started, or its start was cut off. Its record has no exit status, so
    /// the payload has none either.
    pub fn unstarted(job: &str, key: Option<&str>) -> Self {
        Self::new(
            "job.failed",
            job,
            "job could not be started",
            key_payload(key),
        )
    }

    /// The job ended without saying so and its record was ended `interrupted` (reconcile, the job monitor of `hobnixd`): the text of
    /// lib/job.sh's `reconcile`, the description as reconcile's line has it (`-` when there is none), no payload.
    pub fn interrupted(job: &str, description: &str) -> Self {
        Self::new(
            "job.interrupted",
            job,
            &format!("{description} did not finish"),
            None,
        )
    }

    /// `by` stopped the job's unit, and that ended it (the text of jobs-change.sh).
    pub fn stopped_by(job: &str, by: &str) -> Self {
        Self::new("job.cancelled", job, &format!("job stopped by {by}"), None)
    }
}

/// The key as the shell writes it into a payload: only the characters a row key may have; None when none is left.
fn key_part(key: Option<&str>) -> Option<String> {
    let kept: String = key?
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || " ._:/=@,+-".contains(*character))
        .collect();
    (!kept.is_empty()).then_some(kept)
}

/// `{"key":K}`, or None without a key.
fn key_payload(key: Option<&str>) -> Option<String> {
    key_part(key).map(|key| format!("{{\"key\":{}}}", Value::String(key)))
}

/// `{"exit":1,"key":K}` in the shell's order; without a key `{"exit":1}`.
fn failed_payload(key: Option<&str>) -> String {
    let key = key_part(key).map_or_else(String::new, |key| {
        format!(",\"key\":{}", Value::String(key))
    });
    format!("{{\"exit\":{FAILED_EXIT}{key}}}")
}

/// Where a job's events go: the event log ([`LogEvents`]) or a test's fake. An event that cannot be written never changes how the
/// job ended.
pub trait JobEvents {
    /// Change: writes `event`.
    ///
    /// # Errors
    ///
    /// When the event cannot be written.
    fn send(&self, event: &JobEvent) -> Result<()>;
}

/// [`JobEvents`] through the scripts of `host`: lib/event-emit.sh, the writer of the shell jobs.
#[derive(Debug, Clone, Copy)]
pub struct LogEvents<'a> {
    /// The machine whose scripts write the event.
    pub host: &'a Host,
}

impl JobEvents for LogEvents<'_> {
    fn send(&self, event: &JobEvent) -> Result<()> {
        self.host
            .scripts()
            .emit_event(
                event.kind,
                &event.subject,
                &event.text,
                None,
                event.payload.as_deref(),
            )
            .map_err(Error::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::fake::{FakeKernel, FakeScripts, FakeSystemd};

    const JOB: &str = "20261204-120000-ct-web-stop-abcd";
    const KEY: &str = "ct web stop";

    fn built(transition: &str) -> JobEvent {
        match transition {
            "queued" => JobEvent::queued(JOB),
            "running" => JobEvent::running(JOB, Some(KEY)),
            "running-no-key" => JobEvent::running(JOB, None),
            "ok" => JobEvent::ended(JOB, Some(KEY), &Outcome::Done),
            "failed" => JobEvent::ended(JOB, Some(KEY), &Outcome::Failed(Error::failed("x"))),
            "skipped" => JobEvent::ended(
                JOB,
                Some(KEY),
                &Outcome::Skipped("Already running".to_string()),
            ),
            "cancelled" => JobEvent::ended(JOB, Some(KEY), &Outcome::Cancelled),
            "interrupted" => JobEvent::interrupted(JOB, "shape interrupted"),
            other => panic!("no transition {other}"),
        }
    }

    #[test]
    fn each_row_of_the_shared_fixture_is_built_as_the_shell_writes_it() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/job-events.tsv");
        let table = std::fs::read_to_string(path).expect("job-events.tsv");
        let mut rows = 0;
        for line in table.lines().filter(|line| !line.starts_with('#')) {
            let fields: Vec<&str> = line.split('\t').collect();
            let [transition, kind, text, payload] = fields[..] else {
                panic!("a row has four fields: {line}");
            };
            let event = built(transition);
            assert_eq!(event.kind, kind, "{transition}");
            assert_eq!(event.subject, JOB, "{transition}");
            assert_eq!(event.text, text, "{transition}");
            let expected = (payload != "-").then(|| payload.to_string());
            assert_eq!(event.payload, expected, "{transition}");
            rows += 1;
        }
        assert_eq!(rows, 8);
    }

    #[test]
    fn a_refused_job_is_failed_and_a_failure_without_a_key_has_the_exit_only() {
        let refused = JobEvent::ended(JOB, Some(KEY), &Outcome::Refused(Error::refused("x")));
        assert_eq!(refused.kind, "job.failed");
        assert_eq!(refused.text, "job failed (exit 1)");
        assert_eq!(
            refused.payload.as_deref(),
            Some("{\"exit\":1,\"key\":\"ct web stop\"}")
        );
        let failed = JobEvent::ended(JOB, None, &Outcome::Failed(Error::failed("x")));
        assert_eq!(failed.payload.as_deref(), Some("{\"exit\":1}"));
    }

    #[test]
    fn a_key_keeps_only_the_characters_of_a_row_key() {
        let event = JobEvent::running(JOB, Some("ct \"web\"\nstop;$x"));
        assert_eq!(event.payload.as_deref(), Some("{\"key\":\"ct webstopx\"}"));
        // nothing left, as no key: no payload
        assert_eq!(JobEvent::running(JOB, Some("\"\n;")).payload, None);
        assert_eq!(JobEvent::ended(JOB, Some(""), &Outcome::Done).payload, None);
    }

    #[test]
    fn an_unstarted_job_fails_without_an_exit_and_a_stop_names_who() {
        let unstarted = JobEvent::unstarted(JOB, Some(KEY));
        assert_eq!(
            (
                unstarted.kind,
                unstarted.text.as_str(),
                unstarted.payload.as_deref()
            ),
            (
                "job.failed",
                "job could not be started",
                Some("{\"key\":\"ct web stop\"}")
            )
        );
        assert_eq!(JobEvent::unstarted(JOB, None).payload, None);
        let stopped = JobEvent::stopped_by(JOB, "bob");
        assert_eq!(
            (stopped.kind, stopped.text.as_str(), stopped.payload),
            ("job.cancelled", "job stopped by bob", None)
        );
    }

    #[test]
    fn the_log_writes_through_the_scripts_without_a_level() {
        let scripts = FakeScripts::default();
        let changes = scripts.changes.clone();
        let host = Host::with(
            Box::new(FakeSystemd::default()),
            Box::new(FakeKernel::default()),
            Box::new(scripts),
        );
        let log = LogEvents { host: &host };
        log.send(&JobEvent::queued(JOB)).expect("written");
        log.send(&JobEvent::running(JOB, Some(KEY)))
            .expect("written");
        assert_eq!(
            changes.calls(),
            [
                format!("emit_event job.queued {JOB} job queued - -"),
                format!("emit_event job.running {JOB} job started - {{\"key\":\"ct web stop\"}}"),
            ]
        );
    }
}
