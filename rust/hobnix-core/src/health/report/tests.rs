use super::*;
use crate::system::fake::{
    FakeAccess, FakeHealthState, FakeKernel, FakeNotifyChannels, FakeScripts, FakeSystemd,
};

fn host(state: FakeHealthState) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_health_state(Box::new(state))
    .with_notify_channels(Box::new(FakeNotifyChannels::default()))
}

fn state(message_state: Option<&str>, access: FakeAccess) -> FakeHealthState {
    FakeHealthState {
        now: 1000,
        message_state: message_state.map(str::to_string),
        message_state_access: access,
        ..FakeHealthState::default()
    }
}

fn run(keys: &[&str]) -> ReportRun {
    ReportRun {
        open: keys.iter().map(|key| Problem::new(*key, "text")).collect(),
        acked: 0,
        with_heartbeat: false,
    }
}

#[test]
fn a_state_that_cannot_be_written_is_refused_before_anything() {
    let fake = state(None, FakeAccess::ReadOnly);
    let changes = fake.changes.clone();
    let host = host(fake);
    assert!(report(&host, &host, &run(&["a"]), false).is_err());
    assert!(changes.calls().is_empty());
}

#[test]
fn the_same_set_in_another_order_sends_nothing_and_keeps_the_state() {
    let fake = state(Some("999\nb\nA\n"), FakeAccess::Writable);
    let changes = fake.changes.clone();
    let host = host(fake);
    let lines = report(&host, &host, &run(&["b", "A"]), false).expect("reported");
    assert_eq!(
        lines,
        "\nNothing to send: unchanged since the last message.\n"
    );
    assert!(changes.calls().is_empty());
}
