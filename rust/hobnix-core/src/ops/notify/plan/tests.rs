use super::*;
use crate::system::fake::{FakeNotifyChannels, FakeNotifyProviders, FakeScripts, FakeSystemd};
use crate::system::{ProviderInfo, SettingsCheck};

const FIELDS: &str =
    "url\tAddress\tsecret\trequired\t^https://[^ ]+$\nname\tName\ttext\toptional\t-\n";

fn request(action: NotifyAction, name: &str) -> NotifyRequest {
    NotifyRequest {
        action,
        name: name.to_string(),
        provider: String::new(),
        min_priority: String::new(),
        quiet: String::new(),
        enabled: String::new(),
        categories: String::new(),
        sets: Vec::new(),
        secrets: Vec::new(),
        secret: None,
    }
}

fn host(channels: FakeNotifyChannels) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_notify_providers(Box::new(FakeNotifyProviders {
        providers: vec![ProviderInfo {
            name: "hook".to_string(),
            fields: FIELDS.to_string(),
            caps: Some("alarm status".to_string()),
        }],
    }))
    .with_notify_channels(Box::new(channels))
}

fn channels() -> FakeNotifyChannels {
    FakeNotifyChannels {
        channels: vec![(
            "office".to_string(),
            false,
            "provider=hook\nurl=https://example.org/x\n".to_string(),
        )],
        checks: [(
            "hook".to_string(),
            SettingsCheck {
                is_good: true,
                said: String::new(),
            },
        )]
        .into(),
        ..FakeNotifyChannels::default()
    }
}

#[test]
fn an_add_without_a_provider_needs_one() {
    let stop = plan_notify(&host(channels()), &request(NotifyAction::Add, "new"));
    assert_eq!(stop.expect_err("stop"), PlanStop::Needs("provider".into()));
}

#[test]
fn a_taken_name_is_refused_with_its_code() {
    let mut asked = request(NotifyAction::Add, "office");
    asked.provider = "hook".to_string();
    let stop = plan_notify(&host(channels()), &asked).expect_err("stop");
    assert!(matches!(
        stop,
        PlanStop::Refused {
            code: "notify.exists",
            ..
        }
    ));
}

#[test]
fn an_unknown_channel_cannot_be_removed() {
    let stop = plan_notify(&host(channels()), &request(NotifyAction::Remove, "nosuch"));
    assert!(matches!(
        stop.expect_err("stop"),
        PlanStop::Refused {
            code: "notify.unknown",
            ..
        }
    ));
}

#[test]
fn a_remove_asks_for_the_name() {
    let plan =
        plan_notify(&host(channels()), &request(NotifyAction::Remove, "office")).expect("plan");
    assert_eq!(plan.confirm_name.as_deref(), Some("office"));
    assert!(plan.danger.is_some());
}

#[test]
fn the_secret_reaches_the_check_by_key_and_never_the_plan() {
    let fake = channels();
    let checked = std::sync::Arc::clone(&fake.checked);
    let mut asked = request(NotifyAction::Add, "new");
    asked.provider = "hook".to_string();
    asked.secrets = vec!["url".to_string()];
    asked.secret = Some(Secret::new("https://canary.example/CANARY".to_string()));
    let plan = plan_notify(&host(fake), &asked).expect("plan");
    let shown = format!("{plan:?}");
    assert!(!shown.contains("CANARY"));
    let calls = checked.lock().expect("lock").clone();
    assert_eq!(
        calls,
        vec![("hook".to_string(), vec!["url (secret)".to_string()])]
    );
}

#[test]
fn a_secret_that_does_not_fit_its_pattern_is_refused_without_repeating_it() {
    let mut asked = request(NotifyAction::Add, "new");
    asked.provider = "hook".to_string();
    asked.secrets = vec!["url".to_string()];
    asked.secret = Some(Secret::new("ftp://CANARY".to_string()));
    let stop = plan_notify(&host(channels()), &asked).expect_err("stop");
    assert!(!format!("{stop:?}").contains("CANARY"));
}

#[test]
fn a_secret_named_without_a_line_needs_it() {
    let mut asked = request(NotifyAction::Add, "new");
    asked.provider = "hook".to_string();
    asked.secrets = vec!["url".to_string()];
    let stop = plan_notify(&host(channels()), &asked).expect_err("stop");
    assert!(matches!(stop, PlanStop::Needs(_)));
}

#[test]
fn options_are_refused_on_remove() {
    let mut asked = request(NotifyAction::Remove, "office");
    asked.enabled = "no".to_string();
    assert!(matches!(
        check_options(&asked),
        Some(PlanStop::Refused {
            code: "notify.options-misplaced",
            ..
        })
    ));
}

#[test]
fn channel_names_follow_the_rule() {
    assert!(is_channel_name("a-1"));
    assert!(!is_channel_name("A"));
    assert!(!is_channel_name(&"a".repeat(32)));
    assert!(is_channel_name(&"a".repeat(31)));
}
