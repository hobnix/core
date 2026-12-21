use super::*;
use crate::system::fake::{FakeHealthState, FakeNotifyChannels, FakeScripts};

fn problems(keys: &[&str]) -> Vec<Problem> {
    keys.iter().map(|key| Problem::new(*key, "text")).collect()
}

/// The change calls of a run: those on the files of the times, on the channels and the events, in the order they were made.
fn run(since: Option<&str>, writable: bool, keys: &[&str]) -> Vec<String> {
    let scripts = FakeScripts::default();
    let state = FakeHealthState {
        since: since.map(str::to_string),
        since_is_writable: writable,
        ..FakeHealthState::default()
    };
    let channels = FakeNotifyChannels::default();
    let (state_calls, channel_calls, script_calls) = (
        state.changes.clone(),
        channels.changes.clone(),
        scripts.changes.clone(),
    );
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(scripts),
    )
    .with_health_state(Box::new(state))
    .with_notify_channels(Box::new(channels));
    record_run(&host, &problems(keys), 500).expect("recorded");
    let mut calls = script_calls.calls();
    calls.extend(state_calls.calls());
    calls.extend(channel_calls.calls());
    calls
}

#[test]
fn the_first_run_writes_the_baseline_and_tells_no_event() {
    assert_eq!(
        run(None, true, &["a", "b"]),
        [
            "since_writable",
            "write_since a\t500|b\t500|",
            "prune_told a,b"
        ]
    );
}

#[test]
fn a_later_run_tells_new_and_resolved_problems_and_keeps_the_times() {
    let calls = run(
        Some("a\t100\nold\t50\nb\t7\n"),
        true,
        &["a", "new", "b", "new"],
    );
    assert_eq!(
        calls,
        [
            "emit_event health.new new  - -",
            "emit_event health.new new  - -",
            "emit_event health.resolved old  - -",
            "since_writable",
            "write_since a\t100|new\t500|b\t7|new\t500|",
            "prune_told a,new,b,new",
        ]
    );
}

#[test]
fn nothing_is_touched_where_the_file_of_the_times_cannot_be_written() {
    assert_eq!(run(Some("a\t1\n"), false, &["a"]), ["since_writable"]);
}

#[test]
fn no_problem_empties_the_file_and_resolves_everything() {
    let calls = run(Some("a\t1\n"), true, &[]);
    assert_eq!(
        calls,
        [
            "emit_event health.resolved a  - -",
            "since_writable",
            "write_since ",
            "prune_told ",
        ]
    );
}
