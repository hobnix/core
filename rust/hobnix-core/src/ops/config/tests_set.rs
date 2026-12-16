//! `config set` against the fake host.

use super::set::{SetFacts, SetInput};
use super::{ConfigRefusal, ConfigSet};
use crate::ops::{CancelClass, Change, CredentialName, JobContext, Plan};
use crate::system::Host;
use crate::system::fake::{
    FakeKernel, FakeMachine, FakeNetCards, FakeParts, FakeScripts, FakeSystemd,
};
use crate::{Error, Result, Secret};
use serde_json::{Value, json};

/// The options of `config/items.gen.json` these tests need.
pub(super) fn items() -> String {
    let item = |key: &str, value: &str, extra: Value| {
        let mut row = json!({
            "section": "Test", "key": key, "value": value, "doc": "# A test option.",
            "settable": true, "secret": false, "store": "machine", "legacy": ""
        });
        if let (Some(row), Some(extra)) = (row.as_object_mut(), extra.as_object()) {
            row.extend(extra.clone());
        }
        row
    };
    json!({"items": [
        item("timeZone", "timeZone = \"Europe/Vienna\"", json!({"pattern": "^[A-Za-z0-9_+/-]{1,64}$", "hint": "a time zone such as Europe/Vienna"})),
        item("nic", "nic = \"enp3s0\"", json!({"pattern": "^[A-Za-z0-9_.-]{1,15}$", "hint": "a network card name such as enp3s0"})),
        item("smbAllow", "smbAllow = \"10.10.10.0/24 127.0.0.1\"", json!({"pattern": "^[0-9./ ]{7,80}$", "hint": "networks"})),
        item("dhcpRange", "dhcpRange = [100, 199]", json!({})),
        item("siteName", "siteName = \"home\"", json!({"pattern": "^[a-z0-9]([a-z0-9-]{0,30}[a-z0-9])?$", "hint": "lower case letters, digits and hyphens, such as home"})),
        item("incusUi", "incusUi = true", json!({})),
        item("webTerminal", "webTerminal = false", json!({})),
        item("shareSnapshots", "shareSnapshots = true", json!({})),
        item("syncEveryHours", "syncEveryHours = 6", json!({"choices": [1, 2, 3, 4, 6, 8, 12, 24]})),
        item("metricsDays", "metricsDays = 14", json!({"min": 1})),
        item("sshKeys", "sshKeys = [\"ssh-ed25519 AAAA\"]", json!({})),
        item("language", "language = \"en\"", json!({"store": "settings", "choices": ["en", "de"]})),
        item("webAccent", "webAccent = \"#9184d9\"", json!({"store": "settings", "pattern": "^#[0-9a-fA-F]{6}$", "hint": "a colour such as #9184d9"})),
        item("loginMessage", "loginMessage = true", json!({"store": "settings", "legacy": "login-message"})),
        item("hostId", "hostId = \"deadbeef\"", json!({"settable": false})),
    ]})
    .to_string()
}

pub(super) const FILE: &str = "# the file\ntimeZone = \"UTC\"\nnic = \"enp3s0\"\ndhcpRange = [100, 199]\nsyncEveryHours = 6\nsshKeys = [\"k\"]\n";

pub(super) struct Setup {
    pub(super) host: Host,
    pub(super) machine: FakeMachine,
}

pub(super) fn setup(file: Option<&str>, check: i32) -> Setup {
    let machine = FakeMachine {
        current: file.map(str::to_string),
        items: Some(items()),
        zones: vec!["Europe/Vienna".to_string(), "UTC".to_string()],
        ..FakeMachine::default()
    };
    let scripts = FakeScripts {
        sys_reads: vec![("config check", check, "")],
        ..FakeScripts::default()
    };
    let mut cards = FakeNetCards::with(&["enp3s0", "enp4s0"], &["br0"]);
    cards.cabled.remove("enp4s0");
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    )
    .with_machine(Box::new(machine.clone()))
    .with_net_cards(Box::new(cards))
    .with_parts(Box::new(FakeParts::default()));
    Setup { host, machine }
}

pub(super) fn input(key: &str, value: &str) -> SetInput {
    SetInput {
        key: key.to_string(),
        value: value.to_string(),
        confirm: None,
    }
}

pub(super) fn plan(setup: &Setup, key: &str, value: &str) -> Result<Plan<SetFacts>> {
    ConfigSet::plan(&input(key, value), &setup.host)
}

pub(super) fn refused(result: Result<Plan<SetFacts>>) -> (ConfigRefusal, String) {
    let error = result.expect_err("refused");
    assert!(matches!(error, Error::Refused(_)), "{error}");
    (
        ConfigRefusal::of(&error).expect("typed"),
        error.message().to_string(),
    )
}

pub(super) fn lines(plan: &Plan<SetFacts>) -> Vec<(String, String)> {
    plan.facts
        .lines
        .iter()
        .map(|line| (line.kind.clone(), line.text.clone()))
        .collect()
}

pub(super) struct Quiet;

impl JobContext for Quiet {
    fn step(&mut self, _text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        Ok(())
    }

    fn credential(&mut self, _name: CredentialName) -> Result<Secret> {
        Err(Error::failed("no password"))
    }
}

#[test]
fn a_plan_says_what_changes_how_and_when_it_takes_effect() {
    let host = setup(Some(FILE), 0);
    let change = plan(&host, "timeZone", "Europe/Vienna").expect("plan");
    assert_eq!(
        change.steps,
        [
            "change timeZone in machine.toml from UTC to Europe/Vienna",
            "check machine.toml afterwards and put the old file back if the check fails"
        ]
    );
    assert_eq!(
        change.notes[1],
        "The old file is kept as machine.toml.before-config."
    );
    assert!(change.notes[0].starts_with("This takes effect with hs rebuild."));
    assert_eq!(change.confirm, None);
    let new = plan(&host, "incusUi", "true").expect("plan");
    assert_eq!(
        new.steps[0],
        "switch incusUi on in machine.toml with the value true"
    );
    let off = plan(&host, "timeZone", "").expect("plan");
    assert_eq!(
        off.steps[0],
        "comment timeZone out in machine.toml (it was UTC); the default applies again"
    );
}

#[test]
fn an_option_that_cannot_be_changed_here_is_refused_by_kind() {
    let host = setup(Some(FILE), 0);
    let cases = [
        ("hostId", "x", ConfigRefusal::NotSettable),
        ("nothing", "x", ConfigRefusal::NotSettable),
        ("sshKeys", "x", ConfigRefusal::NotScalar),
        ("timeZone", "a\tb", ConfigRefusal::ValueInvalid),
        ("incusUi", "yes", ConfigRefusal::ValueInvalid),
        ("syncEveryHours", "5", ConfigRefusal::ValueInvalid),
        ("syncEveryHours", "-1", ConfigRefusal::ValueInvalid),
        ("metricsDays", "0", ConfigRefusal::ValueInvalid),
        ("timeZone", "a\"b", ConfigRefusal::ValueInvalid),
        ("timeZone", "a b", ConfigRefusal::ValueInvalid),
        ("timeZone", "Europe/Nowhere", ConfigRefusal::ValueInvalid),
        ("timeZone", "UTC", ConfigRefusal::Unchanged),
        ("incusUi", "", ConfigRefusal::NotSet),
        ("smbAllow", "", ConfigRefusal::NotSet),
    ];
    for (key, value, expected) in cases {
        let (found, _) = refused(plan(&host, key, value));
        assert_eq!(found, expected, "{key}={value:?}");
    }
    assert_eq!(
        refused(plan(&host, "syncEveryHours", "5")).1,
        "'syncEveryHours' must be one of: 1 2 3 4 6 8 12 24."
    );
    assert_eq!(
        refused(plan(&host, "metricsDays", "0")).1,
        "'metricsDays' must be 1 or more."
    );
    let (_, text) = refused(plan(&host, "timeZone", "a b"));
    assert_eq!(
        text,
        "'timeZone' must be a time zone such as Europe/Vienna."
    );
    assert_eq!(
        refused(plan(&host, "timeZone", "UTC")).1,
        "'timeZone' is UTC already."
    );
    let none = setup(None, 0);
    assert_eq!(
        refused(plan(&none, "timeZone", "UTC")).0,
        ConfigRefusal::NoMachineToml
    );
}

#[test]
fn a_zone_that_is_not_one_is_refused_by_the_pattern_or_by_the_check_of_the_script() {
    let host = setup(Some(FILE), 0);
    // the pattern of the schema has no dot: it refuses first
    assert_eq!(
        refused(plan(&host, "timeZone", "../x")).1,
        "'timeZone' must be a time zone such as Europe/Vienna."
    );
    // a slash at the start passes the pattern, the check of the script does not
    let (found, text) = refused(plan(&host, "timeZone", "/etc/passwd"));
    assert_eq!(found, ConfigRefusal::ValueInvalid);
    assert_eq!(
        text,
        "'/etc/passwd' is not a time zone such as Europe/Vienna."
    );
}

#[test]
fn the_network_card_is_checked_against_the_server_and_asks_for_its_name() {
    let host = setup(Some(FILE), 0);
    let change = plan(&host, "nic", "enp4s0").expect("plan");
    let kinds: Vec<&str> = change
        .facts
        .lines
        .iter()
        .map(|line| line.kind.as_str())
        .collect();
    assert_eq!(kinds, ["danger", "confirm_name", "warn"]);
    assert_eq!(change.confirm.as_deref(), Some("enp4s0"));
    assert_eq!(
        change.facts.lines[2].text,
        "No cable is connected to enp4s0 right now."
    );
    let cabled = plan(&host, "nic", "enp3s0");
    assert_eq!(refused(cabled).0, ConfigRefusal::Unchanged);
    let (found, text) = refused(plan(&host, "nic", "enp9s0"));
    assert_eq!(found, ConfigRefusal::ValueInvalid);
    assert_eq!(
        text,
        "There is no network card called enp9s0 on this server (see ip link)."
    );
    assert_eq!(
        refused(plan(&host, "nic", "br0")).1,
        "br0 is not a physical network card (a bridge, VLAN or tunnel)."
    );
    assert_eq!(
        refused(plan(&host, "nic", "")).0,
        ConfigRefusal::CannotSwitchOff
    );
}
