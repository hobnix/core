use super::*;
use crate::ops::{FrontEnd, Requester, find};
use crate::system::fake::{FakeJournal, FakeKernel, FakeMachine, FakeScripts, FakeSystemd};

fn lines(built: Option<&str>, now: Option<&str>) -> String {
    let machine = FakeMachine {
        built: built.map(str::to_string),
        current: now.map(str::to_string),
        ..FakeMachine::default()
    };
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_journal(Box::new(FakeJournal::default()))
    .with_machine(Box::new(machine));
    let requester = Requester::person("root", Role::Admin, FrontEnd::Cli);
    let operation = find("rebuild pending").expect("the operation");
    let answer = operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines");
    answer.sys_lines().to_string()
}

const BUILT: &str = "hostName = \"hs\"\nsyncEveryHours = 12\ngpu = \"nvidia\"\n";

#[test]
fn a_changed_a_new_and_a_removed_option_are_listed_sorted() {
    let now = "hostName = \"hs\"\nsyncEveryHours = 6\nsmbAllow = [\"10.0.0.0/24\"]\n";
    assert_eq!(
        lines(Some(BUILT), Some(now)),
        "gpu\t\"nvidia\"\t-\nsmbAllow\t-\t[\"10.0.0.0/24\"]\nsyncEveryHours\t12\t6\n"
    );
}

#[test]
fn nothing_waits_without_a_copy_a_file_or_a_file_that_parses() {
    assert_eq!(lines(None, Some(BUILT)), "");
    assert_eq!(lines(Some(BUILT), None), "");
    assert_eq!(lines(Some(BUILT), Some("not toml [[[\n")), "");
    assert_eq!(lines(Some(BUILT), Some(BUILT)), "");
}

#[test]
fn a_nested_table_keeps_the_order_of_the_file() {
    // the feature `preserve_order` of the toml crate: without it the keys come out sorted and the line differs from the one of tomllib
    let now = "adDomain = { realm = \"B.LAN\", workgroup = \"B\", alpha = 1 }\n";
    assert_eq!(
        lines(
            Some("hostName = \"hs\"\n"),
            Some(&format!("hostName = \"hs\"\n{now}"))
        ),
        "adDomain\t-\t{\"realm\":\"B.LAN\",\"workgroup\":\"B\",\"alpha\":1}\n"
    );
}

#[test]
fn a_long_value_is_cut_at_sixty_characters_and_text_is_escaped() {
    let long = "x".repeat(80);
    let found = lines(Some(""), Some(&format!("a = \"{long}\"\n")));
    let value = found.split('\t').nth(2).expect("a column").trim_end();
    assert_eq!(value.chars().count(), 60);
    assert!(value.ends_with("..."));
    let escaped = lines(Some(""), Some("b = \"tab\\there \\\"q\\\" \\\\ ä\"\n"));
    assert_eq!(escaped, "b\t-\t\"tab\\there \\\"q\\\" \\\\ ä\"\n");
}

#[test]
fn a_date_or_time_is_a_text_as_python_writes_it() {
    for (toml, shown) in [
        ("2026-12-27", "2026-12-27"),
        ("07:32:00", "07:32:00"),
        ("2026-12-27 07:32:00", "2026-12-27T07:32:00"),
        ("2026-12-27T07:32:00Z", "2026-12-27T07:32:00+00:00"),
        ("2026-12-27T07:32:00-00:00", "2026-12-27T07:32:00+00:00"),
        (
            "2026-12-27T07:32:00.5+01:00",
            "2026-12-27T07:32:00.500000+01:00",
        ),
        ("07:32:00.000", "07:32:00"),
    ] {
        assert_eq!(
            lines(Some(""), Some(&format!("d = {toml}\n"))),
            format!("d\t-\t\"{shown}\"\n"),
            "{toml}"
        );
    }
}
