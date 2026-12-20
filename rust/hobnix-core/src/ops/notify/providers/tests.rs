use super::*;
use crate::ops::notify::tab_fields;
use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::fake::FakeNotifyProviders;

fn info(name: &str, fields: &str, caps: Option<&str>) -> ProviderInfo {
    ProviderInfo {
        name: name.to_string(),
        fields: fields.to_string(),
        caps: caps.map(str::to_string),
    }
}

fn lines(providers: Vec<ProviderInfo>) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_notify_providers(Box::new(FakeNotifyProviders { providers }));
    let requester = Requester::person("viewer", Role::Viewer, FrontEnd::Cli);
    let operation = find("notify providers").expect("the operation");
    operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines")
        .sys_lines()
        .to_string()
}

#[test]
fn a_setting_is_a_line_with_the_classes_the_provider_carries() {
    let answer = lines(vec![info(
        "ntfy",
        "url\tAddress\tsecret\trequired\t^https?://[^ ]+$\n",
        Some("alarm status heartbeat digest"),
    )]);
    assert_eq!(
        answer,
        "ntfy\turl\tAddress\tsecret\trequired\t^https?://[^ ]+$\talarm,status,heartbeat,digest\n"
    );
}

#[test]
fn keys_are_sorted_a_key_twice_keeps_the_last_and_a_missing_pattern_is_a_dash() {
    let fields = "to\tTo\ttext\trequired\t-\nfrom\tFrom\ttext\trequired\t\nto\tTo again\ttext\toptional\t-\n";
    let answer = lines(vec![info("mail", fields, None)]);
    assert_eq!(
        answer,
        "mail\tfrom\tFrom\ttext\trequired\t-\talarm,status,digest\nmail\tto\tTo again\ttext\toptional\t-\talarm,status,digest\n"
    );
}

#[test]
fn tabs_collapse_as_read_splits_them_and_a_last_line_without_a_newline_is_not_read() {
    let answer = lines(vec![info(
        "odd",
        "\tkey\t\tLabel\ttext\trequired\tpat\t\t\n\n\tlast\tno newline",
        Some(""),
    )]);
    assert_eq!(
        answer,
        "odd\tkey\tLabel\ttext\trequired\tpat\talarm,status,digest\n"
    );
}

#[test]
fn a_provider_without_settings_has_no_line() {
    assert_eq!(lines(vec![info("none", "", None)]), "");
}

#[test]
fn tab_fields_gives_empty_names_the_rest_of_the_line_to_the_last() {
    assert_eq!(tab_fields::<3>("a\tb\tc\td\t"), ["a", "b", "c\td"]);
    assert_eq!(tab_fields::<3>("a"), ["a", "", ""]);
    assert_eq!(tab_fields::<2>("\t\ta\t\tb c"), ["a", "b c"]);
}
