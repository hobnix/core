use super::*;
use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::fake::{FakeJournal, FakeKernel, FakeScripts, FakeSystemd};
use serde_json::{Value, json};

fn host(journal: &FakeJournal) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_journal(Box::new(journal.clone()))
}

fn show(input: &Value, journal: &FakeJournal) -> Result<String> {
    let operation = find("logs show").expect("the operation");
    let admin = Requester::person("root", Role::Admin, FrontEnd::Cli);
    operation
        .call(&admin, input, &host(journal))
        .map(|answer| answer.sys_lines().to_string())
}

fn asked_with(input: &Value) -> String {
    let journal = FakeJournal::default();
    show(input, &journal).expect("shown");
    journal.asked().first().expect("a call").join(" ")
}

#[test]
fn the_defaults_are_today_everything_and_300_lines() {
    assert_eq!(
        asked_with(&json!({})),
        "--since today -n 300 --no-pager -o short-iso"
    );
}

#[test]
fn unit_level_time_and_count_become_arguments_in_the_order_of_the_script() {
    let input = json!({"unit": "jobs", "level": "err", "since": "1h", "lines": "50"});
    assert_eq!(
        asked_with(&input),
        "-u hs-* -p err --since 1 hour ago -n 50 --no-pager -o short-iso"
    );
    let kernel = json!({"unit": "kernel", "level": "warning", "since": "boot"});
    assert_eq!(
        asked_with(&kernel),
        "-k -p warning -b -n 300 --no-pager -o short-iso"
    );
    assert_eq!(
        asked_with(&json!({"unit": "zfs"})),
        "-u zfs-* -u zfs-zed --since today -n 300 --no-pager -o short-iso"
    );
}

#[test]
fn the_count_is_at_most_2000_at_least_1_and_otherwise_as_written() {
    assert_eq!(count("99999").expect("a number"), "2000");
    assert_eq!(count(&"9".repeat(500)).expect("a number"), "2000");
    assert_eq!(count("2001").expect("a number"), "2000");
    assert_eq!(count("2000").expect("a number"), "2000");
    assert_eq!(count("0").expect("a number"), "1");
    assert_eq!(count("000").expect("a number"), "1");
    assert_eq!(count("007").expect("a number"), "007");
}

#[test]
fn what_the_script_refuses_is_refused() {
    for input in [
        json!({"unit": "sshd"}),
        json!({"unit": ""}),
        json!({"level": "debug"}),
        json!({"since": "yesterday"}),
        json!({"lines": "many"}),
        json!({"lines": ""}),
        json!({"lines": "-5"}),
        json!({"bogus": "x"}),
    ] {
        let journal = FakeJournal::default();
        assert!(
            matches!(show(&input, &journal), Err(Error::Refused(_))),
            "{input}"
        );
        assert!(journal.asked().is_empty(), "{input}");
    }
}

#[test]
fn the_boot_markers_are_dropped_and_every_line_ends_with_a_newline() {
    let journal = FakeJournal::printing("-- Boot abcdef --\nline one\n-- x\nline two");
    assert_eq!(
        show(&json!({}), &journal).expect("shown"),
        "line one\nline two\n"
    );
    // `--x` is a line, not a marker
    let dashes = FakeJournal::printing("--x\n");
    assert_eq!(show(&json!({}), &dashes).expect("shown"), "--x\n");
}

#[test]
fn the_units_are_seven_rows_of_key_and_label() {
    let operation = find("logs units").expect("the operation");
    let admin = Requester::person("root", Role::Admin, FrontEnd::Cli);
    let answer = operation
        .call(&admin, &json!({}), &host(&FakeJournal::default()))
        .expect("units");
    let text = answer.sys_lines().to_string();
    assert_eq!(text.lines().count(), 7);
    assert!(text.starts_with("all\tEverything\n"));
    assert!(text.contains("\njobs\tThe hs jobs (backup, sync, health check ...)\n"));
}
