use super::*;
use crate::system::fake::{
    Changes, FakeKernel, FakeNotifyChannels, FakeNotifyProviders, FakeScripts, FakeSystemd,
};

const STORED: &str =
    "provider=fake\nenabled=yes\nminprio=min\nquiet=respect\ncategories=alarm\nhost=a.b\n";

fn request(action: NotifyAction, sets: &[&str]) -> NotifyRequest {
    NotifyRequest {
        action,
        name: "lan".to_string(),
        provider: String::new(),
        min_priority: String::new(),
        quiet: String::new(),
        enabled: String::new(),
        categories: String::new(),
        sets: sets.iter().map(|pair| (*pair).to_string()).collect(),
        secrets: Vec::new(),
        secret: None,
    }
}

fn host(channels: FakeNotifyChannels) -> (Host, Changes) {
    let changes = channels.changes.clone();
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_notify_channels(Box::new(channels))
    .with_notify_providers(Box::new(FakeNotifyProviders::default()));
    (host, changes)
}

#[test]
fn a_set_of_a_channel_whose_provider_is_gone_writes_the_list_and_nothing_else() {
    let (host, changes) = host(FakeNotifyChannels {
        channels: vec![("lan".to_string(), false, STORED.to_string())],
        ..FakeNotifyChannels::default()
    });
    let failed = start_notify(&host, &request(NotifyAction::Set, &[])).expect_err("refused");
    assert_eq!(failed.to_string(), "There is no provider called fake.");
    assert_eq!(changes.calls(), ["migrate"]);
}

#[test]
fn the_file_holds_the_fixed_keys_first_and_leaves_odd_keys_out() {
    let mut values = stored_values(STORED);
    put(&mut values, "Upper", "x");
    put(&mut values, "also", "y");
    let text = file_text(&values).expect("text");
    assert_eq!(
        text.expose(),
        "provider=fake\nenabled=yes\nminprio=min\nquiet=respect\ncategories=alarm\nalso=y\nhost=a.b\n"
    );
}

#[test]
fn a_file_without_a_fixed_key_is_not_written_again() {
    let values = stored_values("provider=fake\ncategories=alarm\n");
    assert_eq!(
        file_text(&values).map(|_| ()),
        Err(NotifyStartError::NotWritten)
    );
}

#[test]
fn the_classes_of_a_new_channel_are_those_it_can_carry() {
    let mut values = Values::new();
    categories(
        &mut values,
        &request(NotifyAction::Add, &[]),
        "alarm,heartbeat",
    );
    assert_eq!(get(&values, "categories"), "alarm");
    let mut given = request(NotifyAction::Set, &[]);
    given.categories = "digest,alarm,alarm".to_string();
    categories(&mut values, &given, "alarm,digest");
    assert_eq!(get(&values, "categories"), "alarm,digest");
}
