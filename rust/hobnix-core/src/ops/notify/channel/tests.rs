use super::*;
use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::fake::{FakeNotifyChannels, FakeNotifyProviders};
use crate::system::{ProviderAnswer, ProviderInfo};

fn show(text: &str, fields: &str) -> Result<String> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_notify_providers(Box::new(FakeNotifyProviders {
        providers: vec![ProviderInfo {
            name: "mail".to_string(),
            fields: fields.to_string(),
            caps: None,
        }],
    }))
    .with_notify_channels(Box::new(FakeNotifyChannels {
        channels: vec![("office".to_string(), false, text.to_string())],
        answers: [(
            ("mail".to_string(), "check".to_string()),
            ProviderAnswer {
                text: String::new(),
                is_good: true,
            },
        )]
        .into(),
        ..FakeNotifyChannels::default()
    }));
    let requester = Requester::person("viewer", Role::Viewer, FrontEnd::Cli);
    let operation = find("notify channel").expect("the operation");
    operation
        .call(&requester, &serde_json::json!({"name": "office"}), &host)
        .map(|rows| rows.sys_lines().to_string())
}

#[test]
fn a_secret_is_set_or_a_dash_and_never_its_value() {
    let fields = "host\tServer\ttext\trequired\t-\npassword\tPassword\tsecret\toptional\t-\nuser\tUser\ttext\toptional\t-\n";
    let rows = show(
        "provider=mail\nhost=smtp.example\npassword=hunter2\n",
        fields,
    )
    .expect("rows");
    assert_eq!(
        rows,
        "name\toffice\nprovider\tmail\nenabled\tyes\nminprio\tmin\nquiet\trespect\nsource\tfile\noutside\tinside\nready\tok\ncategories\talarm,status,digest\nhost\tsmtp.example\npassword\tset\nuser\t-\n"
    );
    assert!(!rows.contains("hunter2"));
}

#[test]
fn an_empty_secret_is_a_dash_and_a_setting_the_provider_does_not_know_is_not_shown() {
    let rows = show(
        "provider=mail\npassword=\nstray=x\n",
        "password\tP\tsecret\toptional\t-\n",
    )
    .expect("rows");
    assert!(rows.ends_with("password\t-\n"));
    assert!(!rows.contains("stray"));
}

#[test]
fn an_unknown_channel_is_refused_with_exit_code_1() {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    );
    let requester = Requester::person("viewer", Role::Viewer, FrontEnd::Cli);
    let operation = find("notify channel").expect("the operation");
    let error = operation
        .call(&requester, &serde_json::json!({"name": "nope"}), &host)
        .map(|rows| rows.sys_lines().to_string())
        .expect_err("refused");
    assert_eq!(error.exit_code(), 1);
    assert_eq!(error.to_string(), "There is no channel called nope.");
}
