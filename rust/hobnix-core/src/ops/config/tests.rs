use super::*;
use crate::ops::{FrontEnd, Requester, find};
use crate::system::fake::{FakeMachine, FakeParts};
use std::collections::BTreeMap;

const ITEMS: &str = r##"{"items": [
 {"section": "Server", "key": "hostName", "value": "hostName = \"homeserver\"", "doc": "# Name of the server.\n#   an indented example\n# At most 15.\n# ═══ rule ═══", "settable": false, "secret": false, "store": "machine", "legacy": ""},
 {"section": "Server", "key": "sshKeys", "value": "sshKeys = []", "doc": "# Keys.", "settable": false, "secret": true, "store": "machine", "legacy": ""},
 {"section": "Messages", "key": "language", "value": "language = \"en\"", "doc": "# The language.", "settable": true, "secret": false, "store": "settings", "legacy": "language"},
 {"section": "Messages", "key": "notifyUrl", "value": "notifyUrl = \"\"", "doc": "# Where.", "settable": true, "secret": true, "store": "settings", "legacy": "notify-url"},
 {"section": "Network", "key": "vlans", "value": "vlans = { iot = 20 }", "doc": "# Vlans.", "settable": false, "secret": false, "store": "machine", "legacy": ""}
]}"##;

fn lines(
    machine: Option<&str>,
    overlay: Option<&str>,
    settings: &[(&str, &str)],
) -> Result<String> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_machine(Box::new(FakeMachine {
        current: machine.map(str::to_string),
        items: Some(ITEMS.to_string()),
        overlay: overlay.map(str::to_string),
        ..FakeMachine::default()
    }))
    .with_parts(Box::new(FakeParts {
        settings: settings
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect::<BTreeMap<_, _>>(),
        ..FakeParts::default()
    }));
    let requester = Requester::person("root", Role::Admin, FrontEnd::Cli);
    let operation = find("config list").expect("the operation");
    operation
        .call(&requester, &serde_json::json!({}), &host)
        .map(|answer| answer.sys_lines().to_string())
}

#[test]
fn an_option_is_a_line_of_section_key_value_default_kind_help_settable_and_store() {
    let found = lines(
        Some("hostName = \"nas\"\nvlans = { guest = 30, iot = 20 }\n"),
        None,
        &[("language", "de")],
    )
    .expect("lines");
    let rows: Vec<&str> = found.lines().collect();
    assert_eq!(rows.len(), 5);
    assert_eq!(
        rows[0],
        "Server\thostName\tnas\thomeserver\tstring\tName of the server. At most 15.\tno\tmachine"
    );
    assert_eq!(
        rows[1],
        "Server\tsshKeys\t(not set)\t\tlist\tKeys.\tno\tmachine"
    );
    assert_eq!(
        rows[2],
        "Messages\tlanguage\tde\ten\tstring\tThe language.\tyes\tsettings"
    );
    assert_eq!(
        rows[3],
        "Messages\tnotifyUrl\t(not set)\t\tstring\tWhere.\tyes\tsettings"
    );
    assert_eq!(
        rows[4],
        "Network\tvlans\t{ guest = 30, iot = 20 }\t{ iot = 20 }\ttable\tVlans.\tno\tmachine"
    );
}

#[test]
fn a_secret_shows_only_whether_it_is_set_and_a_setting_in_machine_toml_is_not_the_setting() {
    let machine = "sshKeys = [\"ssh-ed25519 AAAA\"]\nlanguage = \"fr\"\n";
    let found = lines(Some(machine), None, &[("notifyUrl", "https://x")]).expect("lines");
    assert!(found.contains("sshKeys\t(set)\t\tlist"));
    assert!(found.contains("language\t\ten\tstring"));
    assert!(found.contains("notifyUrl\t(set)\t\tstring"));
    assert!(!found.contains("ssh-ed25519"));
    assert!(!found.contains("https://x"));
}

#[test]
fn a_machine_toml_that_does_not_parse_is_exit_code_two_and_none_is_no_values() {
    let error = lines(Some("hostName = [[["), None, &[]).expect_err("an error");
    assert_eq!(error.exit_code(), 2);
    assert!(
        lines(None, None, &[])
            .expect("lines")
            .contains("Server\thostName\t\thomeserver")
    );
}

#[test]
fn the_options_of_installed_packages_follow_the_core_and_unusable_overlays_end_with_exit_code_one()
{
    let overlay = r##"{"items": [
      {"capability": "demo", "key": "demoName", "default": "\"abc\"", "doc": "# Words.", "settable": true},
      {"capability": "demo", "key": "skipped"},
      {"capability": "demo", "key": "inSettings", "store": "settings", "description": "A  d"}]}"##;
    let found = lines(None, Some(overlay), &[]).expect("lines");
    let rows: Vec<&str> = found.lines().skip(5).collect();
    assert_eq!(
        rows,
        [
            "Package demo\tdemoName\t\t\"abc\"\tstring\tWords.\tyes\tmachine",
            "Package demo\tinSettings\t\t\tstring\tA d\tno\tsettings"
        ]
    );
    assert_eq!(
        lines(None, Some("not json"), &[])
            .expect("lines")
            .lines()
            .count(),
        5
    );
    for unusable in [r#"{"items": "x"}"#, r#"{"items": [5]}"#, "[]", "null"] {
        let error = lines(None, Some(unusable), &[]).expect_err(unusable);
        assert_eq!(error.exit_code(), 1, "{unusable}");
    }
}

#[test]
fn the_help_is_the_prose_of_the_comment_without_examples_and_rules_cut_at_400_characters() {
    assert_eq!(
        help_text("# One.\n#   example\n\n# Two.\n# ═══ x"),
        "One. Two."
    );
    assert_eq!(
        help_text(&format!("# {}", "w ".repeat(300)))
            .chars()
            .count(),
        400
    );
    assert_eq!(help_text(""), "");
}
