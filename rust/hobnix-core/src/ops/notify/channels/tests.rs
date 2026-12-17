use super::*;
use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::ProviderAnswer;
use crate::system::ProviderInfo;
use crate::system::fake::{FakeNotifyChannels, FakeNotifyProviders};

fn providers() -> FakeNotifyProviders {
    FakeNotifyProviders {
        providers: vec![ProviderInfo {
            name: "ntfy".to_string(),
            fields: "url\tAddress\tsecret\trequired\t-\n".to_string(),
            caps: Some("alarm status heartbeat digest".to_string()),
        }],
    }
}

fn good(text: &str) -> ProviderAnswer {
    ProviderAnswer {
        text: text.to_string(),
        is_good: true,
    }
}

fn lines(channels: FakeNotifyChannels) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_notify_providers(Box::new(providers()))
    .with_notify_channels(Box::new(channels));
    let requester = Requester::person("viewer", Role::Viewer, FrontEnd::Cli);
    let operation = find("notify channels").expect("the operation");
    operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines")
        .sys_lines()
        .to_string()
}

#[test]
fn a_channel_is_a_line_with_the_defaults_filled_in_and_dashes_while_nothing_was_sent() {
    let channels = FakeNotifyChannels {
        channels: vec![("main".to_string(), true, "url=https://x\n".to_string())],
        answers: [
            (("ntfy".to_string(), "check".to_string()), good("")),
            (("ntfy".to_string(), "where".to_string()), good("outside\n")),
        ]
        .into(),
        ..FakeNotifyChannels::default()
    };
    assert_eq!(
        lines(channels),
        "main\tntfy\tyes\tmin\trespect\toutside\tderived\tok\talarm,status,digest\talarm,status,heartbeat,digest\t-\t-\t-\n"
    );
}

#[test]
fn a_provider_that_fails_or_is_missing_means_inside_and_incomplete() {
    let channels = FakeNotifyChannels {
        channels: vec![(
            "gone".to_string(),
            false,
            "provider=nothing\ncategories=\n".to_string(),
        )],
        results: [(
            "gone".to_string(),
            vec!["1700\tfailed\tHTTP 429".to_string()],
        )]
        .into(),
        ..FakeNotifyChannels::default()
    };
    assert_eq!(
        lines(channels),
        "gone\tnothing\tyes\tmin\trespect\tinside\tfile\tincomplete\talarm,status,digest\talarm,status,digest\t1700\tfailed\tHTTP 429\n"
    );
}

#[test]
fn only_a_where_that_ends_well_and_says_outside_counts() {
    let say = |text: &str, is_good: bool| FakeNotifyChannels {
        channels: vec![("a".to_string(), false, "url=x\n".to_string())],
        answers: [(
            ("ntfy".to_string(), "where".to_string()),
            ProviderAnswer {
                text: text.to_string(),
                is_good,
            },
        )]
        .into(),
        ..FakeNotifyChannels::default()
    };
    assert!(lines(say("outside\n\n", true)).contains("\toutside\t"));
    assert!(lines(say("outside\n", false)).contains("\tinside\t"));
    assert!(lines(say("outside now\n", true)).contains("\tinside\t"));
}

#[test]
fn the_settings_go_to_the_provider_as_lines_and_a_name_line_does_not_change_the_name() {
    let channels = FakeNotifyChannels {
        channels: vec![(
            "real".to_string(),
            false,
            "name=other\nurl=https://secret.example/topic\n".to_string(),
        )],
        ..FakeNotifyChannels::default()
    };
    let asked = std::sync::Arc::clone(&channels.asked);
    lines(channels);
    let asked = asked.lock().expect("lock");
    let (provider, word, input) = asked.first().expect("a call");
    assert_eq!((provider.as_str(), word.as_str()), ("ntfy", "where"));
    assert!(input.contains("name=real\n"));
    assert!(!input.contains("name=other"));
    assert!(input.contains("url=https://secret.example/topic\n"));
}
