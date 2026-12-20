use super::*;
use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::fake::FakeUps;

fn lines(settings: Option<&str>, variables: Option<&str>) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_ups(Box::new(FakeUps {
        settings: settings.map(str::to_string),
        variables: variables.map(str::to_string),
    }));
    let requester = Requester::person("viewer", Role::Viewer, FrontEnd::Cli);
    let operation = find("ups status").expect("the operation");
    operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines")
        .sys_lines()
        .to_string()
}

#[test]
fn no_settings_file_is_not_configured() {
    assert_eq!(lines(None, Some("ups.status: OL\n")), "configured\tno\n");
}

#[test]
fn a_reading_gives_state_charge_runtime_load_voltage_model_and_replace() {
    let text = "battery.charge: 100\nbattery.runtime: 1800\nups.status: OL RB\nups.load: 12\ninput.voltage: 230.4\ndevice.model: First\nups.model: Second\n";
    assert_eq!(
        lines(Some("name=eaton\nshutdownMinutes=5\n"), Some(text)),
        "configured\tyes\nname\teaton\nreachable\tyes\nstatus\tOL RB\nstate\tonline\ncharge\t100\nruntime\t1800\nload\t12\ninput_voltage\t230.4\nmodel\tFirst\nreplace\tyes\n"
    );
}

#[test]
fn an_unreadable_ups_is_reachable_no_with_empty_values() {
    let expected = "configured\tyes\nname\tups\nreachable\tno\nstatus\t\nstate\tunknown\ncharge\t\nruntime\t\nload\t\ninput_voltage\t\nmodel\t\nreplace\tno\n";
    assert_eq!(lines(Some(""), None), expected);
    assert_eq!(lines(Some("name=\n"), Some("")), expected);
}

#[test]
fn the_flags_decide_the_state_with_low_battery_first() {
    for (flags, state) in [
        ("OL", "online"),
        ("OB", "battery"),
        ("OL DISCHRG", "battery"),
        ("DISCHRG", "battery"),
        ("OB LB", "low"),
        ("LB", "low"),
        ("OLX", "unknown"),
        ("", "unknown"),
    ] {
        assert_eq!(state_of(flags), state, "{flags}");
    }
}

#[test]
fn a_line_is_split_as_read_splits_it() {
    assert_eq!(split_line("k: v:"), ("k", "v"));
    assert_eq!(split_line("k: a b:"), ("k", "a b:"));
    assert_eq!(split_line("k:  v  w "), ("k", "v  w"));
    assert_eq!(split_line("k:: v"), ("k", ": v"));
    assert_eq!(split_line(": v"), ("", "v"));
    assert_eq!(split_line("k: ::"), ("k", "::"));
    assert_eq!(split_line("k:v"), ("k", "v"));
    assert_eq!(split_line("k"), ("k", ""));
}
