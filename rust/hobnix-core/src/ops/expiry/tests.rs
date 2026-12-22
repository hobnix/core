use super::*;
use crate::ops::{FrontEnd, Requester, find};
use crate::system::fake::FakeExpiry;

fn answer(text: Option<&str>, today: Option<&str>) -> Result<String> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_expiry(Box::new(FakeExpiry {
        text: text.map(str::to_string),
        today: today.map(str::to_string),
        ..FakeExpiry::default()
    }));
    let requester = Requester::person("viewer", Role::Viewer, FrontEnd::Cli);
    let operation = find("expiry list").expect("the operation");
    operation
        .call(&requester, &serde_json::json!({}), &host)
        .map(|rows| rows.sys_lines().to_string())
}

#[test]
fn the_days_decide_the_state_at_the_edges() {
    let list = "far\t2026-12-01\tx\nsoon\t2026-11-10\ty\nedge\t2026-11-11\t\nday\t2026-10-11\t\npast\t2026-10-10\tz\n";
    let rows = answer(Some(list), Some("2026-10-11")).expect("rows");
    assert_eq!(
        rows,
        "far\t2026-12-01\t51\tok\tx\nsoon\t2026-11-10\t30\tsoon\ty\nedge\t2026-11-11\t31\tok\t\nday\t2026-10-11\t0\tdue\t\npast\t2026-10-10\t-1\texpired\tz\n"
    );
    let edge = answer(Some("a\t2026-10-18\t\n"), Some("2026-10-11")).expect("rows");
    assert_eq!(edge, "a\t2026-10-18\t7\tdue\t\n");
}

#[test]
fn a_date_that_is_not_one_is_invalid_with_a_dash() {
    let list = "bad\t2026-13-45\tw\nwords\ttomorrow\t\nleap\t2028-02-29\t\nnotleap\t2026-02-29\t\nold\t1900-02-29\t\nshort\t2026-1-1\t\n";
    let rows = answer(Some(list), Some("2026-10-11")).expect("rows");
    let states: Vec<_> = rows
        .lines()
        .filter_map(|line| line.split('\t').nth(3))
        .collect();
    assert_eq!(
        states,
        ["invalid", "invalid", "ok", "invalid", "invalid", "invalid"]
    );
}

#[test]
fn the_list_is_read_as_the_shell_loop_reads_it() {
    // a comment, a leading tab (the date becomes the name), tabs in front, a run of tabs as one separator, a last line without a newline
    let list = "# note\t2026-12-01\t\n\t2026-12-01\tnoname\n\tlead\t2026-12-01\thow\tto\t\nrun\t\t2026-12-01\n\nlast\t2026-12-01\tno newline";
    let rows = answer(Some(list), Some("2026-12-01")).expect("rows");
    assert_eq!(
        rows,
        "2026-12-01\tnoname\t-\tinvalid\t\nlead\t2026-12-01\t0\tdue\thow\tto\nrun\t2026-12-01\t0\tdue\t\n"
    );
}

#[test]
fn a_missing_list_is_nothing_and_an_unknown_today_is_a_failure() {
    assert_eq!(answer(None, Some("2026-10-11")).expect("rows"), "");
    assert_eq!(answer(None, None).expect("rows"), "");
    assert!(answer(Some("a\t2026-12-01\t\n"), None).is_err());
    assert!(answer(Some("a\t2026-12-01\t\n"), Some("soon")).is_err());
}
