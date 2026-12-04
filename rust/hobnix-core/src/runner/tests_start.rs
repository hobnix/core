//! The start of a core job and its run from the stored details.

use super::fake::{Action, FailingPlanChange, ScriptedChange};
use super::fake_desk::{FakeDesk, JOB, fake_host};
use super::fake_locker::FakeLocker;
use super::*;
use crate::jobs::test_support::TemporaryDirectory;
use crate::jobs::{NewJob, RequestId, Store};
use crate::locks::InstanceName;
use crate::ops::instance::InstanceStop;
use crate::ops::instance::stop::StopInput;
use crate::ops::{Change, NoInput, Plan};
use crate::system::{Host, SystemErrorKind};
use serde::Deserialize;

pub(super) fn step(text: &str) -> Action {
    Action::Step(text.to_string())
}

pub(super) fn origin<'a>(source: &'a str, initiator: &'a str) -> Origin<'a> {
    Origin {
        request: None,
        source,
        initiator,
    }
}

/// Locks that are all free, as the runs here take them.
fn free() -> Locking<'static> {
    static FREE: std::sync::LazyLock<FakeLocker> = std::sync::LazyLock::new(FakeLocker::default);
    Locking {
        locker: &*FREE,
        wait: Wait::No,
    }
}

fn start(input: &[Action], host: &Host, desk: &dyn JobDesk) -> Result<Started> {
    let free = FakeLocker::default();
    let origin = origin("cli", "alice");
    start_change::<ScriptedChange>(&input.to_vec(), origin, &[], host, desk, &free)
}

#[test]
fn a_start_asks_systemd_for_hs_job_id_and_runs_no_script() {
    let (host, units, scripts) = fake_host(None);
    let desk = FakeDesk::default();
    let started = start(&[step("one"), step("two")], &host, &desk).expect("started");
    assert_eq!(
        started,
        Started::New {
            job: JOB.to_string(),
            problems: Vec::new()
        }
    );
    assert_eq!(
        units.calls(),
        [format!("start_job_unit hs-job-{JOB} job run {JOB}")]
    );
    assert!(scripts.calls().is_empty());
    assert_eq!(
        *desk.calls.borrow(),
        [
            "existing".to_string(),
            "claim test-scripted-change - cli one".to_string(),
            format!("set_unit {JOB} hs-job-{JOB}"),
        ]
    );
}

#[test]
fn the_same_request_id_starts_no_second_unit() {
    let (host, units, _) = fake_host(None);
    let desk = FakeDesk {
        existing: true,
        ..FakeDesk::default()
    };
    let request = RequestId::try_from("click-1".to_string()).expect("a request id");
    let origin = Origin {
        request: Some(request),
        ..origin("web", "")
    };
    let free = FakeLocker::default();
    let started =
        start_change::<ScriptedChange>(&vec![step("one")], origin, &[], &host, &desk, &free)
            .expect("started");
    assert_eq!(
        started,
        Started::Existing {
            job: JOB.to_string()
        }
    );
    assert!(units.calls().is_empty());
    assert_eq!(
        *desk.calls.borrow(),
        [
            "existing".to_string(),
            format!("end_if_cut_off {JOB} false")
        ]
    );
}

#[test]
fn a_plan_that_fails_records_nothing() {
    let (host, units, scripts) = fake_host(None);
    let desk = FakeDesk::default();
    let free = FakeLocker::default();
    let error =
        start_change::<FailingPlanChange>(&NoInput, origin("cli", ""), &[], &host, &desk, &free)
            .expect_err("no plan");
    assert_eq!(error.message(), "no read");
    assert!(desk.calls.borrow().is_empty() && desk.details.borrow().is_none());
    assert!(units.calls().is_empty() && scripts.calls().is_empty());
}

#[test]
fn a_refused_unit_ends_the_job_failed() {
    let (host, units, _) = fake_host(Some(SystemErrorKind::Exited(Some(1))));
    let desk = FakeDesk::default();
    let error = start(&[step("one")], &host, &desk).expect_err("refused by systemd");
    assert!(matches!(error, Error::Failed(_)), "{error:?}");
    assert_eq!(error.message(), "the job could not be started");
    assert_eq!(units.calls().len(), 1);
    assert_eq!(
        desk.calls.borrow().last().map(String::as_str),
        Some(format!("end_unstarted {JOB} the job could not be started").as_str())
    );
}

#[test]
fn details_hold_input_plan_targets_and_after_interrupt() {
    let (host, _, _) = fake_host(None);
    let desk = FakeDesk::default();
    let input = vec![
        step("one"),
        Action::StepNow("two".to_string()),
        Action::Fail,
    ];
    let request = RequestId::try_from("click-2".to_string()).expect("a request id");
    let origin = Origin {
        request: Some(request.clone()),
        ..origin("web", "bob")
    };
    let free = FakeLocker::default();
    start_change::<ScriptedChange>(&input, origin, &[], &host, &desk, &free).expect("started");
    let details = desk.details.borrow().clone().expect("claimed with details");
    assert_eq!(details.version, 1);
    assert_eq!(details.operation, "test scripted change");
    assert_eq!(details.request_id, Some(request));
    let stored = Vec::<Action>::deserialize(&details.input).expect("the input");
    assert_eq!(format!("{stored:?}"), format!("{input:?}"));
    let plan = Plan::<bool>::deserialize(&details.plan).expect("the plan");
    assert_eq!(plan, ScriptedChange::plan(&input, &host).expect("a plan"));
    let targets: Vec<(&str, &str)> = details
        .targets
        .iter()
        .map(|target| (target.resource.as_str(), target.access.as_str()))
        .collect();
    assert_eq!(
        targets,
        [
            ("instance:*", "changes"),
            ("instance:*", "changes"),
            ("instance:*", "reads")
        ]
    );
    assert_eq!(details.after_interrupt.word, "safe-to-repeat");
    assert!(details.after_interrupt.how.is_none() && details.extra.is_empty());
}

/// A store without a rate limit, so that every step is written.
fn store_of(temporary: &TemporaryDirectory) -> Store {
    let mut store = temporary.store();
    store.rate = 0.0;
    store
}

fn started_job(started: Started) -> String {
    match started {
        Started::New { job, .. } => job,
        Started::Existing { .. } => panic!("a new job was expected"),
    }
}

#[test]
fn run_stored_runs_the_stored_plan() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, units, scripts) = fake_host(None);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let input = [step("one"), Action::StepNow("two".to_string())];
    let job = started_job(start(&input, &host, &book).expect("started"));
    let queued = store.load(&job).expect("the record");
    assert_eq!(queued.unit, Some(format!("hs-job-{job}")));
    assert_eq!(queued.state.as_deref(), Some("queued"));
    // a change without a row key leaves the record's key empty
    assert_eq!(queued.key, None);
    assert_eq!(
        units.calls(),
        [format!("start_job_unit hs-job-{job} job run {job}")]
    );
    // each record write counts `reads:jobs-records` up: the claim and the unit
    assert_eq!(scripts.calls(), ["bump_job_records"; 2]);
    let details = store.load_details(&job).expect("read").expect("details");
    let signals = LiveSignals { host: &host };
    let ended = run_stored(&job, &details, &host, &book, &signals, None, free()).expect("begun");
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    assert!(ended.problems.is_empty(), "{ended:?}");
    let record = store.load(&job).expect("the record");
    assert_eq!(record.state.as_deref(), Some("ok"));
    let last = record.step.expect("a step");
    assert_eq!((last.n, last.of, last.text.as_str()), (2, 2, "two"));
    assert_eq!(last.extra.get("cancel"), Some(&serde_json::json!("now")));
    // then the begin, the two steps and the end, each before the refresh signal
    let mut wanted = vec!["bump_job_records"; 6];
    wanted.push("refresh_live instance:*");
    assert_eq!(scripts.calls(), wanted);
    let again =
        run_stored(&job, &details, &host, &book, &signals, None, free()).expect_err("ran once");
    assert_eq!(again.message(), format!("job {job} is not queued"));
}

#[test]
fn a_stored_input_that_does_not_fit_fails_the_job() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, _, scripts) = fake_host(None);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let job = started_job(start(&[step("one")], &host, &book).expect("started"));
    let mut details = store.load_details(&job).expect("read").expect("details");
    details.input = serde_json::json!({"not": "a list"});
    let signals = LiveSignals { host: &host };
    let ended = run_stored(&job, &details, &host, &book, &signals, None, free()).expect("begun");
    let Outcome::Failed(error) = &ended.outcome else {
        panic!("{ended:?}");
    };
    let text = format!("job {job}: the stored input does not fit test scripted change");
    assert_eq!(error.message(), text);
    let record = store.load(&job).expect("the record");
    assert_eq!(record.state.as_deref(), Some("failed"));
    assert_eq!(record.error.map(|written| written.message), Some(text));
    // the record writes of the start, the begin and the end; no refresh signal
    assert_eq!(scripts.calls(), ["bump_job_records"; 4]);
}

#[test]
fn an_unknown_operation_is_refused() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, _, _) = fake_host(None);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let job = started_job(start(&[step("one")], &host, &book).expect("started"));
    let mut details = store.load_details(&job).expect("read").expect("details");
    details.operation = "pool destroy".to_string();
    store.save_details(&job, &details).expect("written");
    let error = run_job(&job, book, &host, None, free().locker).expect_err("no such change");
    assert!(matches!(error, Error::Refused(_)), "{error:?}");
    assert_eq!(error.message(), "no change is called pool destroy");
    let record = store.load(&job).expect("the record");
    assert_eq!(record.state.as_deref(), Some("failed"));
    let category = record.error.map(|written| written.category);
    assert_eq!(category.as_deref(), Some("start"));
}

#[test]
fn job_run_of_a_shell_job_changes_nothing() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, units, scripts) = fake_host(None);
    let shell = NewJob {
        slug: "pool sync",
        description: "hs pool sync",
        unit: "hs-job-pool-sync-1",
        source: "cli",
        ..NewJob::default()
    };
    let queued = store.new_record(&shell).expect("a record");
    let running = store.new_record(&shell).expect("a record");
    store.run(&running).expect("running");
    for job in [queued, running] {
        let path = store.dir.join(format!("{job}.json"));
        let before = std::fs::read(&path).expect("the record");
        let book = StoreBook {
            store: &store,
            host: &host,
        };
        let error = run_job(&job, book, &host, None, free().locker).expect_err("no details");
        assert_eq!(error.message(), format!("job {job} has no details"));
        assert_eq!(std::fs::read(&path).expect("the record"), before);
    }
    assert!(units.calls().is_empty() && scripts.calls().is_empty());
}

#[test]
fn store_book_ends_each_outcome() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, _, _) = fake_host(None);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let outcomes = [
        (Outcome::Done, "ok", None),
        (
            Outcome::Failed(Error::failed("broke")),
            "failed",
            Some(("failed", "broke")),
        ),
        (
            Outcome::Refused(Error::refused("changed")),
            "failed",
            Some(("refused", "changed")),
        ),
        (Outcome::Cancelled, "cancelled", None),
    ];
    for (outcome, state, wanted) in outcomes {
        let job = started_job(start(&[step("one")], &host, &book).expect("started"));
        book.begin(&job).expect("begun");
        assert!(!book.cancel_requested(&job).expect("read"));
        book.end(&job, &outcome).expect("ended");
        let record = store.load(&job).expect("the record");
        assert_eq!(record.state.as_deref(), Some(state), "{outcome:?}");
        let found = record
            .error
            .as_ref()
            .map(|written| (written.category.as_str(), written.message.as_str()));
        assert_eq!(found, wanted, "{outcome:?}");
        assert!(record.ended.is_some());
    }
}

#[test]
fn a_job_that_is_not_queued_does_not_begin() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, _, _) = fake_host(Some(SystemErrorKind::TimedOut));
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let error = start(&[step("one")], &host, &book).expect_err("not started");
    assert_eq!(error.message(), "the job could not be started");
    let names = store.dir.read_dir().expect("the directory");
    let job = names
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .find_map(|name| name.strip_suffix(".json").map(str::to_string))
        .expect("a record");
    let record = store.load(&job).expect("the record");
    assert_eq!(record.state.as_deref(), Some("failed"));
    assert_eq!(
        record.error.map(|written| written.category),
        Some("start".to_string())
    );
    assert!(book.begin(&job).is_err());
}

#[test]
fn an_instance_stop_job_carries_the_row_key_of_the_script_from_queued_to_its_end() {
    let temporary = TemporaryDirectory::new();
    let store = store_of(&temporary);
    let (host, _) = crate::ops::instance::tests::host(None);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let input = StopInput {
        instance: InstanceName::try_from("web".to_string()).expect("a name"),
        keep_off: true,
    };
    let unlocked = FakeLocker::default();
    let asked = origin("web", "bob");
    let started = start_change::<InstanceStop>(&input, asked, &[], &host, &book, &unlocked);
    let job = started_job(started.expect("started"));
    // the key `hs_job` gives `hs ct web stop`, also with --autostart off (scripts/ct-change.sh)
    let queued = store.load(&job).expect("the record");
    assert_eq!(queued.key.as_deref(), Some("ct web stop"));
    let details = store.load_details(&job).expect("read").expect("details");
    let signals = LiveSignals { host: &host };
    let ended = run_stored(&job, &details, &host, &book, &signals, None, free()).expect("begun");
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    let record = store.load(&job).expect("the record");
    assert_eq!(record.state.as_deref(), Some("ok"));
    assert_eq!(record.key.as_deref(), Some("ct web stop"));
}
