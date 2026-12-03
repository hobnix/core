use super::fake::{
    Action, FailingPlanChange, FakeBook, FakeSignals, Log, ReadingChange, ScriptedChange, host,
    lines,
};
use super::*;
use crate::ops::{Access, AfterInterrupt, CancelClass, Change, NoInput, Plan, Target};
use std::sync::Arc;

fn step(text: &str) -> Action {
    Action::Step(text.to_string())
}

fn step_now(text: &str) -> Action {
    Action::StepNow(text.to_string())
}

fn step_never(text: &str) -> Action {
    Action::StepNever(text.to_string())
}

fn emit(kind: &str) -> Action {
    Action::Emit(kind.to_string())
}

/// The plan of the scripted change on a host where `hs-test` is `active`.
fn stored(actions: &[Action], active: bool) -> Plan<bool> {
    ScriptedChange::plan(&actions.to_vec(), &host(active).0).expect("a plan")
}

/// Runs the scripted change with `actions` on a host where `hs-test` is active; returns the run, the change calls and the log.
fn run_scripted(
    actions: &[Action],
    cancel_after_steps: Option<u32>,
) -> (Ended, Vec<String>, Vec<String>) {
    let actions = actions.to_vec();
    let log = Log::default();
    let book = FakeBook {
        cancel_after_steps,
        ..FakeBook::queued(&log)
    };
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let (host, changes) = host(true);
    let plan = stored(&actions, true);
    let ended = run_change::<ScriptedChange>("job-1", &actions, &plan, &host, &book, &signals)
        .expect("begun");
    (ended, changes.calls(), lines(&log))
}

/// Runs the scripted change with a book whose writes and cancel reads fail; returns the run and the change calls.
fn run_failing(actions: &[Action], failing_signal: bool) -> (Ended, Vec<String>) {
    let actions = actions.to_vec();
    let log = Log::default();
    let book = FakeBook {
        failing_writes: true,
        failing_cancel_read: true,
        ..FakeBook::queued(&log)
    };
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: failing_signal,
    };
    let (host, changes) = host(true);
    let plan = stored(&actions, true);
    let ended = run_change::<ScriptedChange>("job-1", &actions, &plan, &host, &book, &signals)
        .expect("begun");
    (ended, changes.calls())
}

fn messages(problems: &[Error]) -> Vec<&str> {
    problems.iter().map(Error::message).collect()
}

#[test]
fn the_facts_are_read_again_and_a_difference_changes_nothing() {
    // OP10
    let actions = vec![step("a"), emit("x")];
    let plan = stored(&actions, true);
    let log = Log::default();
    let book = FakeBook::queued(&log);
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let (host, changes) = host(false);
    let ended = run_change::<ScriptedChange>("job-1", &actions, &plan, &host, &book, &signals)
        .expect("begun");
    let Outcome::Refused(error) = ended.outcome else {
        panic!("refused, not {:?}", ended.outcome);
    };
    assert_eq!(
        error.message(),
        "test scripted change: the system changed since the plan, so nothing was changed; start it again to see the new plan"
    );
    assert_eq!(changes.calls(), Vec::<String>::new());
    assert_eq!(lines(&log), ["begin", "end refused", "refresh instance:*"]);
    assert!(ended.problems.is_empty());
}

#[test]
fn same_facts_apply_and_end_done() {
    let actions = vec![step("a"), emit("x"), step("b")];
    let (ended, calls, log) = run_scripted(&actions, None);
    assert!(
        matches!(ended.outcome, Outcome::Done),
        "{:?}",
        ended.outcome
    );
    assert_eq!(calls, ["emit_event x - info {}"]);
    assert_eq!(
        log,
        [
            "begin",
            "step 1/2 at-safe-point a",
            "step 2/2 at-safe-point b",
            "end done",
            "refresh instance:*"
        ]
    );
}

#[test]
fn a_plan_that_fails_ends_failed_and_signals() {
    let log = Log::default();
    let book = FakeBook::queued(&log);
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let (host, changes) = host(true);
    let plan = Plan {
        steps: Vec::new(),
        confirm: None,
        facts: true,
    };
    let ended = run_change::<FailingPlanChange>("job-1", &NoInput, &plan, &host, &book, &signals)
        .expect("begun");
    let Outcome::Failed(error) = ended.outcome else {
        panic!("failed, not {:?}", ended.outcome);
    };
    assert_eq!(error.message(), "no read");
    assert_eq!(changes.calls(), Vec::<String>::new());
    assert_eq!(lines(&log), ["begin", "end failed", "refresh instance:*"]);
}

#[test]
fn cancel_now_stops_at_the_next_step() {
    // OP11
    let actions = vec![step_now("a"), emit("x"), step_now("b"), emit("y")];
    let (ended, calls, log) = run_scripted(&actions, Some(1));
    assert!(
        matches!(ended.outcome, Outcome::Cancelled),
        "{:?}",
        ended.outcome
    );
    assert_eq!(calls, ["emit_event x - info {}"]);
    assert_eq!(
        log,
        [
            "begin",
            "step 1/2 now a",
            "end cancelled",
            "refresh instance:*"
        ]
    );
}

#[test]
fn the_running_now_step_decides_and_not_the_next_one() {
    // OP11: a request during a `now` step ends the job at its end, also when a `never` step follows.
    let actions = vec![step_now("a"), emit("x"), step_never("b"), emit("y")];
    let (ended, calls, log) = run_scripted(&actions, Some(1));
    assert!(
        matches!(ended.outcome, Outcome::Cancelled),
        "{:?}",
        ended.outcome
    );
    assert_eq!(calls, ["emit_event x - info {}"]);
    assert_eq!(
        log,
        [
            "begin",
            "step 1/2 now a",
            "end cancelled",
            "refresh instance:*"
        ]
    );
}

#[test]
fn cancel_at_safe_point_waits_for_it() {
    let actions = vec![
        step("a"),
        emit("x"),
        step("b"),
        emit("y"),
        Action::SafePoint,
        emit("z"),
    ];
    let (ended, calls, log) = run_scripted(&actions, Some(1));
    assert!(
        matches!(ended.outcome, Outcome::Cancelled),
        "{:?}",
        ended.outcome
    );
    assert_eq!(calls, ["emit_event x - info {}", "emit_event y - info {}"]);
    assert_eq!(
        log,
        [
            "begin",
            "step 1/2 at-safe-point a",
            "step 2/2 at-safe-point b",
            "end cancelled",
            "refresh instance:*"
        ]
    );
}

#[test]
fn never_runs_to_the_end() {
    let actions = vec![
        step_never("a"),
        Action::SafePoint,
        emit("x"),
        step_never("b"),
        Action::SafePoint,
    ];
    let (ended, calls, _) = run_scripted(&actions, Some(0));
    assert!(
        matches!(ended.outcome, Outcome::Done),
        "{:?}",
        ended.outcome
    );
    assert_eq!(calls, ["emit_event x - info {}"]);
}

#[test]
fn an_error_after_a_cancel_is_cancelled_and_one_without_is_failed() {
    let (ended, _, _) = run_scripted(&[Action::Fail], None);
    let Outcome::Failed(error) = ended.outcome else {
        panic!("failed, not {:?}", ended.outcome);
    };
    assert_eq!(error.message(), "told to fail");
    let actions = vec![step_now("a"), Action::Fail];
    let (cancelled, _, _) = run_scripted(&actions, Some(0));
    assert!(
        matches!(cancelled.outcome, Outcome::Cancelled),
        "{:?}",
        cancelled.outcome
    );
    // The change drops the stop and fails on its own: the flag decides, not the error it returns.
    let ignoring = vec![step("a"), Action::SafePointIgnored, emit("x"), Action::Fail];
    let (flagged, calls, _) = run_scripted(&ignoring, Some(1));
    assert!(
        matches!(flagged.outcome, Outcome::Cancelled),
        "{:?}",
        flagged.outcome
    );
    assert_eq!(calls, ["emit_event x - info {}"]);
}

#[test]
fn a_job_runs_once() {
    // OP12
    let actions = vec![step("a"), emit("x")];
    let plan = stored(&actions, true);
    let log = Log::default();
    let book = FakeBook::queued(&log);
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let (host, changes) = host(true);
    run_change::<ScriptedChange>("job-1", &actions, &plan, &host, &book, &signals).expect("begun");
    let first_log = lines(&log);
    let first_calls = changes.calls();
    let again = run_change::<ScriptedChange>("job-1", &actions, &plan, &host, &book, &signals);
    let Err(Error::Refused(reason)) = again else {
        panic!("refused, not {again:?}");
    };
    assert_eq!(reason.message(), "job job-1 is not queued");
    assert_eq!(lines(&log), first_log);
    assert_eq!(changes.calls(), first_calls);
}

#[test]
fn failed_writes_stop_no_job() {
    // JR20
    let actions = vec![
        step("a"),
        Action::SafePoint,
        step("b"),
        Action::SafePoint,
        emit("x"),
    ];
    for failing_signal in [false, true] {
        let (ended, calls) = run_failing(&actions, failing_signal);
        assert!(
            matches!(ended.outcome, Outcome::Done),
            "{:?}",
            ended.outcome
        );
        assert_eq!(calls, ["emit_event x - info {}"]);
        let mut expected = vec![
            "step 1 not written",
            "the cancel request could not be read",
            "the end not written",
        ];
        if failing_signal {
            expected.push("the signal was not sent");
        }
        assert_eq!(messages(&ended.problems), expected);
    }
}

#[test]
fn problems_keep_the_order_they_came_in() {
    // A `now` step reads the cancel request before its step is written.
    let (ended, _) = run_failing(&[step_now("a")], false);
    assert_eq!(
        messages(&ended.problems),
        [
            "the cancel request could not be read",
            "step 1 not written",
            "the end not written"
        ]
    );
}

#[test]
fn signals_are_the_changed_targets_once() {
    let target = |access| Target {
        resource: Resource::Instances,
        access,
    };
    let mixed = [
        target(Access::Changes),
        target(Access::Changes),
        target(Access::Reads),
    ];
    assert_eq!(refresh_resources(&mixed), [Resource::Instances]);
    assert_eq!(refresh_resources(&[target(Access::Reads)]), []);
    let log = Log::default();
    let book = FakeBook::queued(&log);
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let (host, _) = host(true);
    let plan = ReadingChange::plan(&NoInput, &host).expect("a plan");
    let ended = run_change::<ReadingChange>("job-1", &NoInput, &plan, &host, &book, &signals)
        .expect("begun");
    assert!(
        matches!(ended.outcome, Outcome::Done),
        "{:?}",
        ended.outcome
    );
    assert_eq!(lines(&log), ["begin", "end done"]);
}

#[test]
fn never_is_refused_with_the_reason() {
    // OP11, JR18
    assert!(matches!(
        verdict(CancelClass::Now, "pool grow"),
        CancelVerdict::StopNow
    ));
    assert!(matches!(
        verdict(CancelClass::AtSafePoint, "pool grow"),
        CancelVerdict::AtNextSafePoint
    ));
    let CancelVerdict::Refused(error) = verdict(CancelClass::Never, "pool grow") else {
        panic!("refused");
    };
    assert_eq!(
        error.message(),
        "pool grow cannot be stopped in this step; it ends by itself"
    );
}

#[test]
fn after_interrupt_lines() {
    // OP12
    assert_eq!(
        after_interrupt_line(AfterInterrupt::SafeToRepeat),
        "You can start it again with the same input."
    );
    assert_eq!(
        after_interrupt_line(AfterInterrupt::InspectFirst {
            how: "Look at the pool."
        }),
        "Check this before you start it again: Look at the pool."
    );
}
