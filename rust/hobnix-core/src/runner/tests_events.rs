//! The `job.*` events of a core job (#1565): which, in what order with the record writes, and that one that cannot be written
//! changes nothing.

use super::fake::{Action, FakeBook, FakeSignals, Log, ScriptedChange, host, lines};
use super::fake_desk::{FakeDesk, JOB, fake_host};
use super::fake_events::FakeEvents;
use super::fake_locker::{FakeLocker, run_told};
use super::tests_start::origin;
use super::*;
use crate::jobs::test_support::TemporaryDirectory;
use crate::locks::{InstanceName, LockKey, Mode, Wait};
use crate::ops::instance::InstanceStop;
use crate::ops::instance::stop::StopInput;
use crate::ops::{Change, Plan};
use crate::system::{Host, SystemErrorKind};
use std::sync::Arc;
use std::time::Duration;

fn step(text: &str) -> Action {
    Action::Step(text.to_string())
}

/// What one run of `C` wrote into one log: the book's records, the events and the signals, in order; and how it ended.
struct Run {
    ended: Ended,
    log: Vec<String>,
}

/// Runs `C` with `input` and its plan on a host where `hs-test` is `active`; the book and the events are made as told.
fn run<C: Change>(
    input: &C::Input,
    plan: &Plan<C::Facts>,
    active: bool,
    book: impl Fn(&Log) -> FakeBook,
    (locker, wait, failing_events): (&FakeLocker, Wait, bool),
) -> Run {
    let log = Log::default();
    let book = book(&log);
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let events = FakeEvents {
        log: Arc::clone(&log),
        fail: failing_events,
    };
    let (host, _) = host(active);
    let ended = run_told::<C>(
        input,
        plan,
        &host,
        (&book, events.with(&signals)),
        locker,
        wait,
    )
    .expect("begun");
    Run {
        ended,
        log: lines(&log),
    }
}

/// Runs the scripted change with `actions`, planned on a host where `hs-test` is active and run where it is `active`.
fn scripted(actions: &[Action], active: bool, book: impl Fn(&Log) -> FakeBook) -> Run {
    let actions = actions.to_vec();
    let plan = ScriptedChange::plan(&actions, &host(true).0).expect("a plan");
    let free = FakeLocker::default();
    run::<ScriptedChange>(&actions, &plan, active, book, (&free, Wait::No, false))
}

/// The event lines of a log.
fn events_of(log: &[String]) -> Vec<&str> {
    log.iter()
        .filter(|line| line.starts_with("event "))
        .map(String::as_str)
        .collect()
}

#[test]
fn a_run_that_ends_well_sends_running_then_ok_each_after_its_record() {
    let done = scripted(&[step("a")], true, FakeBook::queued);
    assert!(matches!(done.ended.outcome, Outcome::Done));
    assert_eq!(
        done.log,
        [
            "begin",
            "event job.running job started -",
            "step 1/1 at-safe-point a",
            "end done",
            "event job.ok job finished -",
            "refresh instance:*",
        ]
    );
    assert!(done.ended.problems.is_empty());
}

#[test]
fn a_failed_or_refused_run_sends_job_failed_with_exit_1() {
    let failed = scripted(&[step("a"), Action::Fail], true, FakeBook::queued);
    assert!(matches!(failed.ended.outcome, Outcome::Failed(_)));
    assert_eq!(
        events_of(&failed.log),
        [
            "event job.running job started -",
            "event job.failed job failed (exit 1) {\"exit\":1}"
        ]
    );
    // the facts changed since the plan
    let refused = scripted(&[step("a")], false, FakeBook::queued);
    assert!(matches!(refused.ended.outcome, Outcome::Refused(_)));
    assert_eq!(
        events_of(&refused.log)[1],
        "event job.failed job failed (exit 1) {\"exit\":1}"
    );
}

#[test]
fn a_cancel_sends_job_stopped_and_a_skip_its_reason() {
    let cancelled = scripted(&[step("a"), Action::SafePoint, step("b")], true, |log| {
        FakeBook {
            cancel_after_steps: Some(1),
            ..FakeBook::queued(log)
        }
    });
    assert!(matches!(cancelled.ended.outcome, Outcome::Cancelled));
    assert_eq!(
        events_of(&cancelled.log)[1],
        "event job.cancelled job stopped -"
    );
    let actions = vec![step("a")];
    let plan = ScriptedChange::plan(&actions, &host(true).0).expect("a plan");
    let pool_change = FakeLocker {
        busy: vec![LockKey::AllInstances(Mode::Exclusive)],
        pool_change: true,
        ..FakeLocker::default()
    };
    let timer = (&pool_change, Wait::Timer(Duration::ZERO), false);
    let skipped = run::<ScriptedChange>(&actions, &plan, true, FakeBook::queued, timer);
    let Outcome::Skipped(reason) = &skipped.ended.outcome else {
        panic!("skipped, not {:?}", skipped.ended.outcome);
    };
    assert_eq!(
        events_of(&skipped.log)[1],
        format!("event job.skipped {reason} -")
    );
}

#[test]
fn a_failed_run_with_a_stop_request_sends_the_cancel_its_record_says() {
    // the request comes during step a; the job fails before it reaches a safe point
    let failed = scripted(&[step("a"), Action::Fail], true, |log| FakeBook {
        cancel_after_steps: Some(1),
        ..FakeBook::queued(log)
    });
    assert!(matches!(failed.ended.outcome, Outcome::Failed(_)));
    assert_eq!(
        events_of(&failed.log),
        [
            "event job.running job started -",
            "event job.cancelled job stopped -"
        ]
    );
    // the record files: `finish` with exit 1 honours the request
    let temporary = TemporaryDirectory::new();
    let store = temporary.store();
    let (host, _, _) = fake_host(None);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let (started, _) = start(&book, &host);
    let Started::New { job, .. } = started.expect("started") else {
        panic!("a new job was expected");
    };
    book.begin(&job).expect("begun");
    store.request_cancel(&job, "alice", true).expect("asked");
    let outcome = Outcome::Failed(Error::failed("x"));
    assert_eq!(book.end(&job, &outcome).expect("ended"), "cancelled");
}

#[test]
fn a_job_that_does_not_begin_or_whose_end_is_not_written_sends_no_such_event() {
    let log = Log::default();
    let book = FakeBook::queued(&log);
    book.begin("job-1").expect("begun once");
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let events = FakeEvents {
        log: Arc::clone(&log),
        fail: false,
    };
    let actions = vec![step("a")];
    let (host, _) = host(true);
    let plan = ScriptedChange::plan(&actions, &host).expect("a plan");
    let free = FakeLocker::default();
    let parts: (&dyn JobBook, Tell<'_>) = (&book, events.with(&signals));
    run_told::<ScriptedChange>(&actions, &plan, &host, parts, &free, Wait::No)
        .expect_err("runs once");
    assert!(events_of(&lines(&log)).is_empty());
    // the end cannot be written: the running event went out, no end event, and the failed write is a problem
    let unwritten = scripted(&[step("a")], true, |shared| FakeBook {
        failing_writes: true,
        ..FakeBook::queued(shared)
    });
    assert_eq!(
        events_of(&unwritten.log),
        ["event job.running job started -"]
    );
    let messages: Vec<&str> = unwritten
        .ended
        .problems
        .iter()
        .map(Error::message)
        .collect();
    assert!(messages.contains(&"the end not written"), "{messages:?}");
}

#[test]
fn an_event_that_cannot_be_written_changes_no_outcome_and_is_a_problem() {
    let actions = vec![step("a")];
    let plan = ScriptedChange::plan(&actions, &host(true).0).expect("a plan");
    let free = FakeLocker::default();
    let failing = (&free, Wait::No, true);
    let done = run::<ScriptedChange>(&actions, &plan, true, FakeBook::queued, failing);
    assert!(matches!(done.ended.outcome, Outcome::Done));
    let messages: Vec<&str> = done.ended.problems.iter().map(Error::message).collect();
    assert_eq!(messages, ["job.running not written", "job.ok not written"]);
}

#[test]
fn an_instance_stop_names_its_row_key() {
    let (host, _) = crate::ops::instance::tests::host(None);
    let input = StopInput {
        instance: InstanceName::try_from("web".to_string()).expect("a name"),
        keep_off: false,
    };
    let plan = InstanceStop::plan(&input, &host).expect("a plan");
    let log = Log::default();
    let book = FakeBook::queued(&log);
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let events = FakeEvents {
        log: Arc::clone(&log),
        fail: false,
    };
    let free = FakeLocker::default();
    let parts: (&dyn JobBook, Tell<'_>) = (&book, events.with(&signals));
    run_told::<InstanceStop>(&input, &plan, &host, parts, &free, Wait::No).expect("ran");
    assert_eq!(
        events_of(&lines(&log)),
        [
            "event job.running job started {\"key\":\"ct web stop\"}",
            "event job.ok job finished {\"key\":\"ct web stop\"}"
        ]
    );
}

/// Starts the scripted change at `desk` on `host`; the start and the events it sent.
fn start(desk: &dyn JobDesk, host: &Host) -> (Result<Started>, Vec<String>) {
    let events = FakeEvents::default();
    let free = FakeLocker::default();
    let input = vec![step("one")];
    let by_cli = origin("cli", "alice");
    let started = start_change::<ScriptedChange>(&input, by_cli, &[], host, desk, &free, &events);
    (started, events.sent())
}

#[test]
fn a_new_claim_sends_queued_and_one_found_again_nothing() {
    let (host, _, _) = fake_host(None);
    let (started, sent) = start(&FakeDesk::default(), &host);
    started.expect("started");
    assert_eq!(sent, ["event job.queued job queued -"]);
    let existing = FakeDesk {
        existing: true,
        ..FakeDesk::default()
    };
    let (again, sent_again) = start(&existing, &host);
    assert_eq!(
        again.expect("the same job"),
        Started::Existing {
            job: JOB.to_string()
        }
    );
    assert!(sent_again.is_empty());
}

#[test]
fn a_unit_systemd_refuses_sends_queued_then_failed_without_an_exit() {
    let (host, _, _) = fake_host(Some(SystemErrorKind::Exited(Some(1))));
    let (started, sent) = start(&FakeDesk::default(), &host);
    started.expect_err("not started");
    assert_eq!(
        sent,
        [
            "event job.queued job queued -",
            "event job.failed job could not be started -"
        ]
    );
}

#[test]
fn a_start_cut_off_earlier_is_ended_with_its_event() {
    // the unit of the cut-off job does not run: `hs-test` is the only active unit
    let (host, _, _) = fake_host(None);
    let desk = FakeDesk {
        cut_off: true,
        overdue: vec!["20261203-110000-old-abcd".to_string()],
        ..FakeDesk::default()
    };
    let (_, sent) = start(&desk, &host);
    assert_eq!(
        sent,
        [
            "event job.failed job could not be started -",
            "event job.queued job queued -"
        ]
    );
}

#[test]
fn an_instance_stop_job_carries_the_row_key_of_the_script_from_queued_to_its_end() {
    let temporary = TemporaryDirectory::new();
    let mut store = temporary.store();
    store.rate = 0.0;
    let (host, _) = crate::ops::instance::tests::host(None);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let input = StopInput {
        instance: InstanceName::try_from("web".to_string()).expect("a name"),
        keep_off: true,
    };
    let free = FakeLocker::default();
    let events = FakeEvents::default();
    let asked = origin("web", "bob");
    let started = start_change::<InstanceStop>(&input, asked, &[], &host, &book, &free, &events);
    let Started::New { job, .. } = started.expect("started") else {
        panic!("a new job was expected");
    };
    // the key `hs_job` gives `hs ct web stop`, also with --autostart off (scripts/ct-change.sh)
    let queued = store.load(&job).expect("the record");
    assert_eq!(queued.key.as_deref(), Some("ct web stop"));
    let details = store.load_details(&job).expect("read").expect("details");
    let signals = LiveSignals { host: &host };
    let locking = Locking {
        locker: &free,
        wait: Wait::No,
    };
    let tell = events.with(&signals);
    let ended = run_stored(&job, &details, &host, &book, tell, None, locking).expect("begun");
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    let record = store.load(&job).expect("the record");
    assert_eq!(record.state.as_deref(), Some("ok"));
    assert_eq!(record.key.as_deref(), Some("ct web stop"));
    assert_eq!(
        events.sent(),
        [
            "event job.queued job queued -",
            "event job.running job started {\"key\":\"ct web stop\"}",
            "event job.ok job finished {\"key\":\"ct web stop\"}"
        ]
    );
}
