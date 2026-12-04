//! A stop request for a core job (JR18, OP11): by the class of the running step.

use super::fake::{Action, ScriptedChange};
use super::fake_desk::JOB;
use super::*;
use super::{fake_events::FakeEvents, fake_locker::FakeLocker};
use crate::jobs::Store;
use crate::jobs::test_support::TemporaryDirectory;
use crate::ops::Change;
use crate::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd};
use crate::system::{Host, SystemErrorKind};

/// A stop book whose job runs a step of the class `word` (None: no step yet) of the scripted change. Its calls go to `log`, which
/// the host's systemd shares, so the order of record writes and unit stops shows.
struct FakeStopBook {
    word: Option<&'static str>,
    ended: bool,
    log: Changes,
}

impl FakeStopBook {
    fn new(word: Option<&'static str>, log: &Changes) -> FakeStopBook {
        FakeStopBook {
            word,
            ended: false,
            log: log.clone(),
        }
    }

    fn push(&self, call: String) {
        self.log.record(call);
    }
}

impl StopBook for FakeStopBook {
    fn class(&self, job: &str) -> Result<Option<(String, Option<String>, UnitName)>> {
        if self.ended {
            return Ok(None);
        }
        let operation = ScriptedChange::DECLARATION.name.to_string();
        Ok(Some((
            operation,
            self.word.map(str::to_string),
            UnitName::for_job(job)?,
        )))
    }

    fn core_jobs(&self) -> Result<Vec<String>> {
        Ok(vec![JOB.to_string()])
    }

    fn request(&self, job: &str, by: &str, safe: bool) -> Result<()> {
        self.push(format!("request {job} {by} {safe}"));
        Ok(())
    }

    fn withdraw(&self, job: &str) -> Result<()> {
        self.push(format!("withdraw {job}"));
        Ok(())
    }

    fn stopped(&self, job: &str) -> Result<bool> {
        self.push(format!("stopped {job}"));
        Ok(true)
    }
}

/// A host whose systemd records its stops; a stop fails as `stop_failure` says.
fn host_with(stop_failure: Option<SystemErrorKind>) -> (Host, Changes) {
    let systemd = FakeSystemd {
        stop_failure,
        ..FakeSystemd::default()
    };
    let units = systemd.changes.clone();
    let host = Host::with(
        Box::new(systemd),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    );
    (host, units)
}

fn stop_unit() -> String {
    format!("stop_unit hs-job-{JOB}")
}

#[test]
fn a_stop_writes_one_job_cancelled_after_the_record_and_a_plan_none() {
    let (host, log) = host_with(None);
    let book = FakeStopBook::new(Some("now"), &log);
    let events = FakeEvents::default();
    stop_job(JOB, "bob", false, &host, &book, &events).expect("answered");
    assert!(events.sent().is_empty());
    stop_job(JOB, "bob", true, &host, &book, &events).expect("stopped");
    assert_eq!(events.sent(), ["event job.cancelled job stopped by bob -"]);
    // an event that cannot be written changes nothing of the stop
    let failing = FakeEvents {
        fail: true,
        ..FakeEvents::default()
    };
    let stopped = stop_job(JOB, "bob", true, &host, &book, &failing).expect("stopped");
    assert_eq!(stopped, Stopping::Stopped);
}

#[test]
fn a_now_step_stops_the_unit_then_marks_cancelled() {
    let (host, log) = host_with(None);
    let book = FakeStopBook::new(Some("now"), &log);
    assert_eq!(
        stop_job(JOB, "bob", true, &host, &book, &FakeEvents::default()).expect("stopped"),
        Stopping::Stopped
    );
    assert_eq!(
        log.calls(),
        [
            format!("request {JOB} bob false"),
            stop_unit(),
            format!("stopped {JOB}")
        ]
    );
}

#[test]
fn a_safe_point_step_only_requests() {
    let (host, log) = host_with(None);
    let book = FakeStopBook::new(Some("at-safe-point"), &log);
    assert_eq!(
        stop_job(JOB, "bob", true, &host, &book, &FakeEvents::default()).expect("asked"),
        Stopping::AtNextSafePoint
    );
    assert_eq!(log.calls(), [format!("request {JOB} bob true")]);
}

#[test]
fn a_never_step_is_refused_with_the_reason_and_writes_nothing() {
    let (host, log) = host_with(None);
    let book = FakeStopBook::new(Some("never"), &log);
    let error =
        stop_job(JOB, "bob", true, &host, &book, &FakeEvents::default()).expect_err("refused");
    assert!(matches!(error, Error::Refused(_)), "{error:?}");
    assert_eq!(
        error.message(),
        "test scripted change cannot be stopped in this step; it ends by itself"
    );
    assert!(log.calls().is_empty());
}

#[test]
fn before_the_first_step_the_declared_class_counts() {
    let (host, log) = host_with(None);
    let book = FakeStopBook::new(None, &log);
    assert_eq!(
        stop_job(JOB, "bob", true, &host, &book, &FakeEvents::default()).expect("asked"),
        Stopping::AtNextSafePoint
    );
    assert_eq!(log.calls(), [format!("request {JOB} bob true")]);
    assert_eq!(
        declared_cancel(ScriptedChange::DECLARATION.name),
        Some(ScriptedChange::CHANGE.cancel)
    );
    assert_eq!(declared_cancel("no such change"), None);
}

#[test]
fn an_unknown_class_word_fails() {
    let (host, log) = host_with(None);
    let book = FakeStopBook::new(Some("later"), &log);
    let error =
        stop_job(JOB, "bob", true, &host, &book, &FakeEvents::default()).expect_err("unknown");
    assert_eq!(
        error.message(),
        format!("job {JOB}: unknown stop class later")
    );
    assert!(log.calls().is_empty());
}

#[test]
fn a_failed_stop_takes_the_request_back() {
    let (host, log) = host_with(Some(SystemErrorKind::Exited(Some(1))));
    let book = FakeStopBook::new(Some("now"), &log);
    let error =
        stop_job(JOB, "bob", true, &host, &book, &FakeEvents::default()).expect_err("not stopped");
    assert_eq!(error.message(), "the job did not stop");
    assert_eq!(
        log.calls(),
        [
            format!("request {JOB} bob false"),
            stop_unit(),
            format!("withdraw {JOB}")
        ]
    );
}

#[test]
fn the_plan_writes_nothing() {
    for (word, answer) in [
        ("now", Stopping::Stopped),
        ("at-safe-point", Stopping::AtNextSafePoint),
    ] {
        let (host, log) = host_with(None);
        let book = FakeStopBook::new(Some(word), &log);
        assert_eq!(
            stop_job(JOB, "bob", false, &host, &book, &FakeEvents::default()).expect("answered"),
            answer
        );
        assert!(log.calls().is_empty());
    }
}

#[test]
fn an_ended_job_is_refused() {
    let (host, log) = host_with(None);
    let mut book = FakeStopBook::new(Some("now"), &log);
    book.ended = true;
    let error =
        stop_job(JOB, "bob", true, &host, &book, &FakeEvents::default()).expect_err("ended");
    assert!(matches!(error, Error::Refused(_)), "{error:?}");
    assert!(log.calls().is_empty());
}

/// A queued core job of the scripted change that does `input`.
fn queued_job(store: &Store, host: &Host, input: &[Action]) -> String {
    let free = FakeLocker::default();
    let origin = Origin {
        request: None,
        source: "cli",
        initiator: "alice",
    };
    let book = StoreBook { store, host };
    match start_change::<ScriptedChange>(
        &input.to_vec(),
        origin,
        &[],
        host,
        &book,
        &free,
        &FakeEvents::default(),
    )
    .expect("started")
    {
        Started::New { job, .. } => job,
        Started::Existing { .. } => panic!("a new job was expected"),
    }
}

fn run_it(store: &Store, host: &Host, job: &str) -> Ended {
    let free = FakeLocker::default();
    let locking = Locking {
        locker: &free,
        wait: Wait::No,
    };
    let details = store.load_details(job).expect("read").expect("details");
    let signals = LiveSignals { host };
    let book = StoreBook { store, host };
    run_stored(
        job,
        &details,
        host,
        &book,
        FakeEvents::default().with(&signals),
        None,
        locking,
    )
    .expect("begun")
}

#[test]
fn a_request_before_a_safe_point_ends_the_record_cancelled() {
    let temporary = TemporaryDirectory::new();
    let mut store = temporary.store();
    store.rate = 0.0;
    let (host, units) = host_with(None);
    let input = [
        Action::Step("one".to_string()),
        Action::SafePoint,
        Action::Step("two".to_string()),
    ];
    let job = queued_job(&store, &host, &input);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    assert_eq!(
        stop_job(&job, "bob", true, &host, &book, &FakeEvents::default()).expect("asked"),
        Stopping::AtNextSafePoint
    );
    assert_eq!(
        store.load(&job).expect("the record").state.as_deref(),
        Some("queued")
    );
    let ended = run_it(&store, &host, &job);
    assert!(matches!(ended.outcome, Outcome::Cancelled), "{ended:?}");
    let record = store.load(&job).expect("the record");
    assert_eq!(record.state.as_deref(), Some("cancelled"));
    assert!(record.error.is_none());
    let request = record.cancel.expect("the request");
    assert_eq!(request.requested_by.as_deref(), Some("bob"));
    assert!(
        !units
            .calls()
            .iter()
            .any(|call| call.starts_with("stop_unit")),
        "{:?}",
        units.calls()
    );
}

#[test]
fn a_job_that_ends_done_after_a_request_stays_ok_with_the_request() {
    let temporary = TemporaryDirectory::new();
    let mut store = temporary.store();
    store.rate = 0.0;
    let (host, _) = host_with(None);
    let job = queued_job(&store, &host, &[Action::Step("one".to_string())]);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    stop_job(&job, "bob", true, &host, &book, &FakeEvents::default()).expect("asked");
    let ended = run_it(&store, &host, &job);
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    let record = store.load(&job).expect("the record");
    assert_eq!(record.state.as_deref(), Some("ok"));
    assert!(record.cancel.is_some());
}
