//! The success push of a long job (ADR 0038 JR23): only `Done` of a change that declares it, last, and a failed push is a problem.

use super::fake::{Action, FakeBook, FakeSignals, Log, ScriptedChange, host, lines};
use super::fake_locker::{FakeLocker, run_with};
use super::*;
use crate::locks::{LockKey, Mode};
use crate::ops::{Change, ChangeDeclaration, Declaration, Field, JobContext, Plan, Target};
use crate::system::Host;
use std::sync::Arc;

/// [`ScriptedChange`] as a long job: it pushes when it ends well (JR23). Here and not in `fake.rs`, which is at its size limit.
struct LongChange;

impl Change for LongChange {
    type Input = Vec<Action>;
    type Facts = bool;
    const DECLARATION: Declaration = Declaration {
        name: "test long change",
        ..ScriptedChange::DECLARATION
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        push_on_success: true,
        ..ScriptedChange::CHANGE
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(input: &Vec<Action>) -> Vec<Target> {
        ScriptedChange::targets(input)
    }

    fn plan(input: &Vec<Action>, host: &Host) -> Result<Plan<bool>> {
        ScriptedChange::plan(input, host)
    }

    fn apply(input: &Vec<Action>, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        ScriptedChange::apply(input, job, host)
    }
}

fn step(text: &str) -> Action {
    Action::Step(text.to_string())
}

/// Runs `C` with `actions`, planned where `hs-test` is active and run where it is `still_active`, with `book`, signals that fail
/// when `failing`, and `locker`.
fn run_in<C: Change<Input = Vec<Action>, Facts = bool>>(
    actions: &[Action],
    book: &FakeBook,
    failing: bool,
    still_active: bool,
    (locker, wait): (&FakeLocker, Wait),
) -> Ended {
    let actions = actions.to_vec();
    let plan = C::plan(&actions, &host(true).0).expect("a plan");
    let signals = FakeSignals {
        log: Arc::clone(&book.log),
        failing,
    };
    let (host, _changes) = host(still_active);
    run_with::<C>(&actions, &plan, &host, (book, &signals), locker, wait).expect("begun")
}

/// Runs `C` with `actions` on a free locker and the facts unchanged; the run and the log.
fn run_plain<C: Change<Input = Vec<Action>, Facts = bool>>(
    actions: &[Action],
) -> (Ended, Vec<String>) {
    let log = Log::default();
    let book = FakeBook::queued(&log);
    let free = FakeLocker::default();
    let ended = run_in::<C>(actions, &book, false, true, (&free, Wait::No));
    (ended, lines(&log))
}

/// The push lines of a log.
fn pushes(log: &[String]) -> Vec<&str> {
    log.iter()
        .map(String::as_str)
        .filter(|line| line.starts_with("push "))
        .collect()
}

#[test]
fn a_long_job_that_ends_well_pushes_once() {
    let (ended, log) = run_plain::<LongChange>(&[step("a")]);
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    assert_eq!(pushes(&log), ["push a"]);
    assert_eq!(
        log,
        [
            "begin",
            "step 1/1 at-safe-point a",
            "end done",
            "refresh instance:*",
            "push a"
        ]
    );
    let (_, without_steps) = run_plain::<LongChange>(&[Action::Emit("x".to_string())]);
    assert_eq!(pushes(&without_steps), ["push A change for tests"]);
}

#[test]
fn a_quick_job_never_pushes() {
    let (ended, log) = run_plain::<ScriptedChange>(&[step("a")]);
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    assert!(pushes(&log).is_empty(), "{log:?}");
}

#[test]
fn failed_cancelled_refused_and_skipped_jobs_do_not_push() {
    let free = FakeLocker::default();
    let (failed, failed_log) = run_plain::<LongChange>(&[step("a"), Action::Fail]);
    assert!(matches!(failed.outcome, Outcome::Failed(_)), "{failed:?}");
    assert!(pushes(&failed_log).is_empty(), "{failed_log:?}");

    let cancel_log = Log::default();
    let cancelling = FakeBook {
        cancel_after_steps: Some(1),
        ..FakeBook::queued(&cancel_log)
    };
    let actions = [step("a"), Action::SafePoint, step("b")];
    let cancelled = run_in::<LongChange>(&actions, &cancelling, false, true, (&free, Wait::No));
    assert!(
        matches!(cancelled.outcome, Outcome::Cancelled),
        "{cancelled:?}"
    );
    assert!(
        pushes(&lines(&cancel_log)).is_empty(),
        "{:?}",
        lines(&cancel_log)
    );

    let refuse_log = Log::default();
    let refusing = FakeBook::queued(&refuse_log);
    let refused = run_in::<LongChange>(&[step("a")], &refusing, false, false, (&free, Wait::No));
    assert!(
        matches!(refused.outcome, Outcome::Refused(_)),
        "{refused:?}"
    );
    assert!(
        pushes(&lines(&refuse_log)).is_empty(),
        "{:?}",
        lines(&refuse_log)
    );

    let skipping = FakeLocker {
        busy: vec![LockKey::AllInstances(Mode::Exclusive)],
        pool_change: true,
        ..FakeLocker::default()
    };
    let skip_book = FakeBook::queued(&skipping.log);
    let wait = Wait::Timer(TIMER_WAIT);
    let skipped = run_in::<LongChange>(&[step("a")], &skip_book, false, true, (&skipping, wait));
    assert!(
        matches!(skipped.outcome, Outcome::Skipped(_)),
        "{skipped:?}"
    );
    assert!(
        pushes(&lines(&skipping.log)).is_empty(),
        "{:?}",
        lines(&skipping.log)
    );
}

#[test]
fn a_failed_push_is_a_problem_not_a_failure() {
    let log = Log::default();
    let book = FakeBook::queued(&log);
    let free = FakeLocker::default();
    let ended = run_in::<LongChange>(&[step("a")], &book, true, true, (&free, Wait::No));
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    assert_eq!(ended.problems.len(), 2, "{:?}", ended.problems);
    assert!(pushes(&lines(&log)).is_empty());
}

#[test]
fn a_failed_end_write_still_pushes() {
    let log = Log::default();
    let book = FakeBook {
        failing_writes: true,
        ..FakeBook::queued(&log)
    };
    let free = FakeLocker::default();
    let ended = run_in::<LongChange>(&[step("a")], &book, false, true, (&free, Wait::No));
    assert!(matches!(ended.outcome, Outcome::Done), "{ended:?}");
    assert!(
        ended
            .problems
            .iter()
            .any(|problem| problem.message() == "the end not written")
    );
    assert_eq!(pushes(&lines(&log)), ["push a"]);
}
