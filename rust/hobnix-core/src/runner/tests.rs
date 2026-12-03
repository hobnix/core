use super::fake::{
    Action, FailingPlanChange, FakeBook, FakeSignals, Log, ReadingChange, ScriptedChange, host,
    lines,
};
use super::*;
use crate::ops::{Access, AfterInterrupt, CancelClass, Change, NoInput, Plan, Target};
use std::sync::Arc;

fn step(text: &str, cancel: Option<CancelClass>) -> Action {
    Action::Step(text.to_string(), cancel)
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

#[test]
fn the_facts_are_read_again_and_a_difference_changes_nothing() {
    // OP10
    let actions = vec![step("a", None), emit("x")];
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
    let actions = vec![step("a", None), emit("x"), step("b", None)];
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
            "step 1/2 a",
            "step 2/2 b",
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
    let now = Some(CancelClass::Now);
    let actions = vec![step("a", now), emit("x"), step("b", now), emit("y")];
    let (ended, calls, log) = run_scripted(&actions, Some(1));
    assert!(
        matches!(ended.outcome, Outcome::Cancelled),
        "{:?}",
        ended.outcome
    );
    assert_eq!(calls, ["emit_event x - info {}"]);
    assert_eq!(
        log,
        ["begin", "step 1/2 a", "end cancelled", "refresh instance:*"]
    );
}

#[test]
fn cancel_at_safe_point_waits_for_it() {
    let actions = vec![
        step("a", None),
        emit("x"),
        step("b", None),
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
            "step 1/2 a",
            "step 2/2 b",
            "end cancelled",
            "refresh instance:*"
        ]
    );
}

#[test]
fn never_runs_to_the_end() {
    let never = Some(CancelClass::Never);
    let actions = vec![
        step("a", never),
        Action::SafePoint,
        emit("x"),
        step("b", never),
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
    let actions = vec![step("a", Some(CancelClass::Now)), Action::Fail];
    let (cancelled, _, _) = run_scripted(&actions, Some(0));
    assert!(
        matches!(cancelled.outcome, Outcome::Cancelled),
        "{:?}",
        cancelled.outcome
    );
}

#[test]
fn a_job_runs_once() {
    // OP12
    let actions = vec![step("a", None), emit("x")];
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
        step("a", None),
        Action::SafePoint,
        step("b", None),
        Action::SafePoint,
        emit("x"),
    ];
    let plan = stored(&actions, true);
    for failing_signal in [false, true] {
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
        let ended = run_change::<ScriptedChange>("job-1", &actions, &plan, &host, &book, &signals)
            .expect("begun");
        assert!(
            matches!(ended.outcome, Outcome::Done),
            "{:?}",
            ended.outcome
        );
        assert_eq!(changes.calls(), ["emit_event x - info {}"]);
        let mut expected = vec![
            "step 1 not written",
            "the cancel request could not be read",
            "the end not written",
        ];
        if failing_signal {
            expected.push("the signal was not sent");
        }
        let problems: Vec<&str> = ended.problems.iter().map(Error::message).collect();
        assert_eq!(problems, expected);
    }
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
