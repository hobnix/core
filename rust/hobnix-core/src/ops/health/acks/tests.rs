use super::*;
use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::fake::FakeHealthState;

fn lines(text: Option<&str>, now: u64) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_health_state(Box::new(FakeHealthState {
        acknowledgements: text.map(str::to_string),
        now,
        ..FakeHealthState::default()
    }));
    let requester = Requester::person("admin", Role::Admin, FrontEnd::Cli);
    let operation = find("health acks").expect("the operation");
    operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines")
        .sys_lines()
        .to_string()
}

#[test]
fn an_acknowledgement_is_a_line_with_dashes_for_what_is_empty() {
    let text = "disk:sda:smart\t100\t-\troot\tswapped\nbackup:stale\t200\t\t\t\nold\t300\n";
    assert_eq!(
        lines(Some(text), 1000),
        "disk:sda:smart\t100\t-\troot\tswapped\nbackup:stale\t200\t-\t-\t-\nold\t300\t-\t-\t-\n"
    );
}

#[test]
fn an_acknowledgement_whose_time_has_passed_is_not_listed_and_one_that_has_not_is() {
    let text = "ended\t1\t999\tme\tn\nsame-second\t1\t1000\tme\tn\nlater\t1\t1001\tme\tn\ntext-time\t1\tsoon\tme\tn\n";
    assert_eq!(
        lines(Some(text), 1000),
        "same-second\t1\t1000\tme\tn\nlater\t1\t1001\tme\tn\ntext-time\t1\tsoon\tme\tn\n"
    );
}

#[test]
fn empty_lines_and_lines_without_an_id_are_skipped_and_a_missing_file_is_nothing() {
    assert_eq!(lines(Some("\n\t1\t2\n"), 0), "");
    assert_eq!(lines(None, 0), "");
    assert_eq!(
        lines(Some("last\t1\t2\t3\t4\t5\t6"), 0),
        "last\t1\t2\t3\t4\n"
    );
}
