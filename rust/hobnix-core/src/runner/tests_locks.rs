//! The locks of a core job (ADR 0038 JR6, JR10, N3; ADR 0036 OP5; owner answers 1 and 3 of #1339): taken after the begin, held
//! through apply and the end, given back before the signal; a lock that is held ends the job before anything changed.

use super::fake::{Action, FakeBook, FakeSignals, Log, ReadingChange, ScriptedChange, host, lines};
use super::tests_start::origin;
use super::*;
use super::{
    fake_events::NoEvents,
    fake_locker::{FakeLocker, run_with},
};
use crate::db::tests::TempDir;
use crate::jobs::test_support::TemporaryDirectory;
use crate::locks::{self, LockKey, LockPaths, Mode, PoolChange};
use crate::ops::{Access, Change, NoInput, Plan, Target};
use std::error::Error as _;
use std::sync::Arc;

const ALL: LockKey = LockKey::AllInstances(Mode::Exclusive);

fn stored(actions: &[Action]) -> Plan<bool> {
    ScriptedChange::plan(&actions.to_vec(), &host(true).0).expect("a plan")
}

/// Runs the scripted change with `actions`, `locker` writing into the same log as the book and the signals.
fn run_locked(actions: &[Action], locker: &FakeLocker, wait: Wait) -> (Ended, Vec<String>) {
    let actions = actions.to_vec();
    let book = FakeBook::queued(&locker.log);
    let signals = FakeSignals {
        log: Arc::clone(&locker.log),
        failing: false,
    };
    let (host, changes) = host(true);
    let plan = stored(&actions);
    let ended = run_with::<ScriptedChange>(&actions, &plan, &host, (&book, &signals), locker, wait)
        .expect("begun");
    (ended, changes.calls())
}

/// Whether the cause of `error` is a lock that is held.
fn is_busy(error: &Error) -> bool {
    error
        .source()
        .is_some_and(<dyn std::error::Error + 'static>::is::<locks::Busy>)
}

fn busy_on(keys: Vec<LockKey>) -> FakeLocker {
    FakeLocker {
        busy: keys,
        ..FakeLocker::default()
    }
}

#[test]
fn locks_and_refresh_signals_equal_the_targets() {
    // OP5: what a job locks is what it changes, and that is what it asks to be read again
    let targets = [
        Target {
            resource: Resource::Instances,
            access: Access::Changes,
        },
        Target {
            resource: Resource::Instances,
            access: Access::Reads,
        },
    ];
    assert_eq!(lock_set(&targets).keys(), [ALL]);
    assert_eq!(refresh_resources(&targets), [Resource::Instances]);
    assert!(lock_set(&targets[1..]).keys().is_empty());
    assert!(refresh_resources(&targets[1..]).is_empty());
}

#[test]
fn the_locks_are_held_through_apply_and_the_end() {
    let locker = FakeLocker::default();
    let (ended, calls) = run_locked(&[Action::Step("a".to_string())], &locker, Wait::No);
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    assert!(calls.is_empty());
    assert_eq!(
        lines(&locker.log),
        [
            "begin",
            "lock instance-all",
            "step 1/1 at-safe-point a",
            "end done",
            "unlock instance-all",
            "refresh instance:*"
        ]
    );
}

#[test]
fn the_locks_go_back_after_a_failed_apply() {
    let locker = FakeLocker::default();
    let (ended, _) = run_locked(&[Action::Fail], &locker, Wait::No);
    assert!(matches!(ended.outcome, Outcome::Failed(_)), "{ended:?}");
    assert_eq!(
        lines(&locker.log),
        [
            "begin",
            "lock instance-all",
            "end failed",
            "unlock instance-all",
            "refresh instance:*"
        ]
    );
}

#[test]
fn a_reading_job_takes_no_lock() {
    let locker = FakeLocker::default();
    let book = FakeBook::queued(&locker.log);
    let signals = FakeSignals {
        log: Arc::clone(&locker.log),
        failing: false,
    };
    let (host, _) = host(true);
    let plan = ReadingChange::plan(&NoInput, &host).expect("a plan");
    let ended =
        run_with::<ReadingChange>(&NoInput, &plan, &host, (&book, &signals), &locker, Wait::No)
            .expect("begun");
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    assert_eq!(lines(&locker.log), ["begin", "end done"]);
}

#[test]
fn a_lock_taken_after_the_start_refuses_the_job_and_changes_nothing() {
    // N3: the lock was free at the start and is held when the job begins
    let locker = busy_on(vec![ALL]);
    let actions = [Action::Emit("x".to_string())];
    let (ended, calls) = run_locked(&actions, &locker, Wait::No);
    let Outcome::Refused(error) = &ended.outcome else {
        panic!("refused, not {ended:?}");
    };
    assert!(is_busy(error));
    assert_eq!(
        error.message(),
        "an instance is being changed by another command; try again when it is done."
    );
    assert!(calls.is_empty());
    assert_eq!(
        lines(&locker.log),
        ["begin", "end refused", "refresh instance:*"]
    );
}

#[test]
fn a_timer_job_skips_while_a_pool_change_runs_and_fails_after_its_wait() {
    let actions = [Action::Emit("x".to_string())];
    let skipping = FakeLocker {
        pool_change: true,
        ..busy_on(vec![ALL])
    };
    let (ended, calls) = run_locked(&actions, &skipping, Wait::Timer(TIMER_WAIT));
    let Outcome::Skipped(reason) = &ended.outcome else {
        panic!("skipped, not {ended:?}");
    };
    assert_eq!(reason, &PoolChange.to_string());
    assert!(calls.is_empty());
    assert_eq!(lines(&skipping.log)[1], "end skipped");
    let waiting = busy_on(vec![ALL]);
    let (gave_up, gave_up_calls) = run_locked(&actions, &waiting, Wait::Timer(TIMER_WAIT));
    assert!(matches!(gave_up.outcome, Outcome::Failed(_)), "{gave_up:?}");
    assert!(gave_up_calls.is_empty());
}

#[test]
fn a_person_waits_for_nothing_and_a_timer_for_half_an_hour() {
    assert_eq!(wait_for(Some("cli")), Wait::No);
    assert_eq!(wait_for(Some("web")), Wait::No);
    assert_eq!(wait_for(None), Wait::No);
    assert_eq!(
        wait_for(Some("timer")),
        Wait::Timer(std::time::Duration::from_mins(30))
    );
}

/// A desk that knows no job and must not be written to.
struct NoDesk;

impl JobDesk for NoDesk {
    fn existing(&self, _details: &Details) -> Result<Option<String>> {
        Ok(None)
    }

    fn claim(&self, _job: &NewJob<'_>, _details: &Details) -> Result<Claimed> {
        panic!("nothing is claimed")
    }

    fn set_unit(&self, _job: &str, _unit: &UnitName) -> Result<()> {
        panic!("no unit")
    }

    fn end_unstarted(&self, _job: &str, _error: &Error) -> Result<()> {
        panic!("no record")
    }

    fn end_if_cut_off(&self, _job: &str, _unit_alive: bool) -> Result<bool> {
        panic!("no job")
    }

    fn overdue_starts(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
}

#[test]
fn a_start_with_a_held_lock_makes_no_record() {
    let (host, _) = host(true);
    let locker = busy_on(vec![ALL]);
    let input = vec![Action::Step("a".to_string())];
    let by_web = origin("web", "anna");
    let error =
        start_change::<ScriptedChange>(&input, by_web, &[], &host, &NoDesk, &locker, &NoEvents)
            .expect_err("refused");
    assert!(matches!(error, Error::Refused(_)), "{error:?}");
    assert!(is_busy(&error));
    assert!(lines(&locker.log).is_empty());
}

#[test]
fn a_start_takes_and_gives_back_at_once_and_a_timer_start_waits_in_its_unit() {
    let temporary = TemporaryDirectory::new();
    let store = temporary.store();
    let (host, _) = host(true);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let input = vec![Action::Step("a".to_string())];
    let free = FakeLocker::default();
    let by_cli = origin("cli", "anna");
    start_change::<ScriptedChange>(&input, by_cli, &[], &host, &book, &free, &NoEvents)
        .expect("started");
    assert_eq!(
        lines(&free.log),
        ["lock instance-all", "unlock instance-all"]
    );
    let held = busy_on(vec![ALL]);
    let by_timer = origin("timer", "");
    start_change::<ScriptedChange>(&input, by_timer, &[], &host, &book, &held, &NoEvents)
        .expect("started");
    assert!(lines(&held.log).is_empty());
}

#[test]
fn a_repeated_request_gets_its_job_while_that_job_holds_the_lock() {
    // JR5 before N3: the job of the first request may be the holder; the second request is the same request, not a new one
    let temporary = TemporaryDirectory::new();
    let store = temporary.store();
    let (host, _) = host(true);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let input = vec![Action::Step("a".to_string())];
    let request = crate::jobs::RequestId::try_from("click-7".to_string()).expect("a request id");
    let asked = || Origin {
        request: Some(request.clone()),
        ..origin("web", "anna")
    };
    let free = FakeLocker::default();
    let first = match start_change::<ScriptedChange>(
        &input,
        asked(),
        &[],
        &host,
        &book,
        &free,
        &NoEvents,
    ) {
        Ok(Started::New { job, .. }) => job,
        other => panic!("a new job was expected: {other:?}"),
    };
    let held = busy_on(vec![ALL]);
    let again =
        start_change::<ScriptedChange>(&input, asked(), &[], &host, &book, &held, &NoEvents)
            .expect("the same job");
    assert_eq!(again, Started::Existing { job: first });
    let other = origin("web", "anna");
    let refused =
        start_change::<ScriptedChange>(&input, other, &[], &host, &book, &held, &NoEvents)
            .expect_err("a new request is refused");
    assert!(matches!(refused, Error::Refused(_)), "{refused:?}");
}

#[test]
fn no_file_of_the_job_stays_after_a_skip_or_a_cancel() {
    let temporary = TemporaryDirectory::new();
    let store = temporary.store();
    let (host, _) = host(true);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let input = vec![Action::Step("a".to_string())];
    let free = FakeLocker::default();
    let outcomes = [
        (Outcome::Skipped(PoolChange.to_string()), "skipped"),
        (Outcome::Cancelled, "cancelled"),
    ];
    for (outcome, state) in outcomes {
        let by_timer = origin("timer", "");
        let job = match start_change::<ScriptedChange>(
            &input,
            by_timer,
            &[],
            &host,
            &book,
            &free,
            &NoEvents,
        ) {
            Ok(Started::New { job, .. }) => job,
            other => panic!("a new job was expected: {other:?}"),
        };
        book.begin(&job).expect("begun");
        book.step(&job, 1, 1, CancelClass::AtSafePoint, "a")
            .expect("a step");
        book.end(&job, &outcome).expect("ended");
        let record = store.load(&job).expect("the record");
        assert_eq!(record.state.as_deref(), Some(state));
        let mut left: Vec<String> = store
            .dir
            .read_dir()
            .expect("the directory")
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.starts_with(&job))
            .collect();
        left.sort();
        assert_eq!(left, [format!("{job}.details"), format!("{job}.json")]);
    }
}

fn paths_in(folder: &TempDir) -> LockPaths {
    LockPaths {
        storage: folder.0.join("bulk.lock"),
        storage_admin: folder.0.join("bulk.admin"),
        dir: folder.0.join("lock"),
    }
}

#[test]
fn the_kernel_locker_refuses_a_job_while_another_holds_all_instances() {
    let folder = TempDir::new("runner-kernel-locker");
    let paths = paths_in(&folder);
    let (host, changes) = host(true);
    let label = Label {
        unit: Some("hs-job-shell-1".to_string()),
        job: None,
        what: "update all".to_string(),
    };
    let set = LockSet::new([ALL]);
    let other = locks::take(&paths, &set, &label, Wait::No, host.kernel()).expect("held elsewhere");
    let locker = KernelLocker {
        paths: paths.clone(),
        host: &host,
    };
    let log = Log::default();
    let book = FakeBook::queued(&log);
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let actions = vec![Action::Emit("x".to_string())];
    let plan = stored(&actions);
    let ended =
        run_with::<ScriptedChange>(&actions, &plan, &host, (&book, &signals), &locker, Wait::No)
            .expect("begun");
    assert!(matches!(ended.outcome, Outcome::Refused(_)), "{ended:?}");
    assert!(changes.calls().is_empty());
    drop(other);
    let again = FakeBook::queued(&log);
    let freed = run_with::<ScriptedChange>(
        &actions,
        &plan,
        &host,
        (&again, &signals),
        &locker,
        Wait::No,
    )
    .expect("begun");
    assert!(matches!(freed.outcome, Outcome::Done), "{freed:?}");
    let label_file = folder.0.join("lock/instance-all.holder");
    assert!(!label_file.exists(), "the label goes with the lock");
}
