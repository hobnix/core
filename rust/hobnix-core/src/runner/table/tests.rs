//! The instance changes run as jobs: the refresh names the one instance after success, failure and cancel.

use super::*;
use crate::locks::InstanceName;
use crate::ops::instance::start::StartInput;
use crate::ops::instance::stop::StopInput;
use crate::ops::instance::tests::host;
use crate::runner::fake::{self, FakeBook, FakeSignals, Log};
use crate::system::SystemErrorKind;
use std::sync::Arc;

fn web() -> InstanceName {
    InstanceName::try_from("web".to_string()).expect("a name")
}

fn stop_input(keep_off: bool) -> StopInput {
    StopInput {
        instance: web(),
        keep_off,
    }
}

/// Runs a stop of `web` on a host whose Incus changes fail as told; the book and signal lines and the Incus calls.
fn run_stop(
    keep_off: bool,
    change_failure: Option<SystemErrorKind>,
    cancel_after_steps: Option<u32>,
) -> (Vec<String>, Vec<String>) {
    let (host, calls) = host(change_failure);
    let input = stop_input(keep_off);
    let plan = InstanceStop::plan(&input, &host).expect("a plan");
    let log = Log::default();
    let book = FakeBook {
        cancel_after_steps,
        ..FakeBook::queued(&log)
    };
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    fake::run::<InstanceStop>(&input, &plan, &host, &book, &signals).expect("ran");
    (fake::lines(&log), calls.calls())
}

#[test]
fn start_and_stop_are_changes_a_job_can_run() {
    for name in [
        "instance start",
        "instance stop",
        "users lock",
        "users unlock",
        "users flush",
        "users membership",
        "users user-edit",
        "users group-edit",
        "users password",
        "users user-add",
        "users group-add",
    ] {
        assert!(runner_of(name).is_some(), "{name}");
    }
}

#[test]
fn a_start_ends_done_and_refreshes_the_instance() {
    let (host, calls) = host(None);
    let input = StartInput { instance: web() };
    let plan = InstanceStart::plan(&input, &host).expect("a plan");
    let log = Log::default();
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let book = FakeBook::queued(&log);
    fake::run::<InstanceStart>(&input, &plan, &host, &book, &signals).expect("ran");
    assert_eq!(
        fake::lines(&log),
        [
            "begin",
            "step 1/1 at-safe-point start the instance",
            "end done",
            "refresh instance:web",
            "push Start an instance: web",
        ]
    );
    assert_eq!(calls.calls(), ["incus start web"]);
}

#[test]
fn a_stop_that_keeps_it_off_ends_done_and_refreshes_the_instance() {
    let (lines, calls) = run_stop(true, None, None);
    assert_eq!(
        lines,
        [
            "begin",
            "step 1/2 at-safe-point stop the instance",
            "step 2/2 at-safe-point keep it off at boot",
            "end done",
            "refresh instance:web",
            "push Stop an instance: web",
        ]
    );
    assert_eq!(calls, ["incus stop web", "incus unset boot.autostart web"]);
}

#[test]
fn a_failed_stop_ends_failed_and_still_refreshes() {
    let (lines, calls) = run_stop(true, Some(SystemErrorKind::Exited(Some(1))), None);
    assert_eq!(
        lines,
        [
            "begin",
            "step 1/2 at-safe-point stop the instance",
            "end failed",
            "refresh instance:web",
        ]
    );
    assert_eq!(calls, ["incus stop web"]);
}

#[test]
fn a_cancel_stops_at_the_safe_point_and_still_refreshes() {
    let (lines, calls) = run_stop(true, None, Some(1));
    assert_eq!(
        lines,
        [
            "begin",
            "step 1/2 at-safe-point stop the instance",
            "end cancelled",
            "refresh instance:web",
        ]
    );
    assert_eq!(calls, ["incus stop web"]);
}

#[test]
fn changed_facts_are_refused_before_anything_changes() {
    let (host, calls) = host(None);
    let input = stop_input(false);
    let mut plan = InstanceStop::plan(&input, &host).expect("a plan");
    plan.facts.kind = "virtual-machine".to_string();
    let log = Log::default();
    let signals = FakeSignals {
        log: Arc::clone(&log),
        failing: false,
    };
    let book = FakeBook::queued(&log);
    fake::run::<InstanceStop>(&input, &plan, &host, &book, &signals).expect("ran");
    assert_eq!(
        fake::lines(&log),
        ["begin", "end refused", "refresh instance:web"]
    );
    assert_eq!(calls.calls(), Vec::<String>::new());
}
