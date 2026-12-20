//! `config set` of a runtime setting: a file of its own, written at once, with no copy and no check of machine.toml.

use super::tests_set::{FILE, Quiet, input, lines, plan, refused};
use super::{ConfigRefusal, ConfigSet};
use crate::ops::Change;
use crate::system::Host;
use crate::system::fake::{
    FakeKernel, FakeMachine, FakeNetCards, FakeParts, FakeScripts, FakeSystemd,
};
use std::collections::BTreeMap;

struct World {
    host: Host,
    machine: FakeMachine,
    parts: FakeParts,
    scripts_changes: crate::system::fake::Changes,
}

/// A host whose `language` is `de` in its own file and `loginMessage` only in the old file of `/etc/hs`.
fn world() -> World {
    let base = super::tests_set::setup(Some(FILE), 0);
    let machine = base.machine.clone();
    let parts = FakeParts {
        settings: BTreeMap::from([
            ("language".to_string(), "de".to_string()),
            ("loginMessage".to_string(), "true".to_string()),
        ]),
        legacy_only: ["loginMessage".to_string()].into_iter().collect(),
        ..FakeParts::default()
    };
    let scripts = FakeScripts::default();
    let scripts_changes = scripts.changes.clone();
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    )
    .with_machine(Box::new(machine.clone()))
    .with_net_cards(Box::new(FakeNetCards::default()))
    .with_parts(Box::new(parts.clone()));
    World {
        host,
        machine,
        parts,
        scripts_changes,
    }
}

/// What the changes did to the setting: `wrote <value>`, `removed` or `untouched`.
fn done_to(world: &World, key: &str) -> String {
    match world.parts.written.lock().expect("lock").get(key) {
        Some(Some(value)) => format!("wrote {value}"),
        Some(None) => "removed".to_string(),
        None => "untouched".to_string(),
    }
}

#[test]
fn the_plan_of_a_setting_is_one_step_that_takes_effect_at_once() {
    let world = world();
    let change = ConfigSet::plan(&input("language", "en"), &world.host).expect("plan");
    assert_eq!(
        change.steps,
        ["write language = en to /var/lib/hs/settings/language"]
    );
    assert_eq!(
        change.notes,
        ["This takes effect at once; no rebuild is needed."]
    );
    assert!(change.facts.is_setting && change.facts.lines.is_empty());
    let off = ConfigSet::plan(&input("language", ""), &world.host).expect("plan");
    assert_eq!(
        off.steps,
        ["remove the setting language; the default applies again"]
    );
}

#[test]
fn a_setting_that_is_set_already_or_not_set_is_refused() {
    let world = world();
    let same = plan_of(&world, "language", "de");
    assert_eq!(same.0, ConfigRefusal::Unchanged);
    assert_eq!(same.1, "'language' is de already.");
    let missing = plan_of(&world, "webAccent", "");
    assert_eq!(missing.0, ConfigRefusal::NotSet);
    // a value that only the old file has is not "set already" with the same text, and cannot be switched off
    let legacy = ConfigSet::plan(&input("loginMessage", "true"), &world.host);
    assert!(legacy.is_ok(), "{legacy:?}");
    assert_eq!(plan_of(&world, "loginMessage", "").0, ConfigRefusal::NotSet);
    assert_eq!(
        plan_of(&world, "language", "fr").0,
        ConfigRefusal::ValueInvalid
    );
}

fn plan_of(world: &World, key: &str, value: &str) -> (ConfigRefusal, String) {
    refused(ConfigSet::plan(&input(key, value), &world.host))
}

#[test]
fn a_start_writes_or_removes_the_file_and_leaves_machine_toml_alone() {
    let world = world();
    ConfigSet::apply(&input("language", "en"), &mut Quiet, &world.host).expect("written");
    assert_eq!(done_to(&world, "language"), "wrote en");
    ConfigSet::apply(&input("language", ""), &mut Quiet, &world.host).expect("removed");
    assert_eq!(done_to(&world, "language"), "removed");
    assert_eq!(*world.machine.written.lock().expect("lock"), None);
    assert!(world.machine.copies.lock().expect("lock").is_empty());
    assert!(
        world.scripts_changes.calls().is_empty(),
        "the check of machine.toml does not run: {:?}",
        world.scripts_changes.calls()
    );
}

#[test]
fn the_lines_of_the_option_are_those_of_a_machine_option() {
    let world = world();
    let change = plan(&super::tests_set::setup(Some(FILE), 0), "timeZone", "UTC").map(|_| ());
    assert!(change.is_err());
    assert!(
        lines(&ConfigSet::plan(&input("language", "en"), &world.host).expect("plan")).is_empty()
    );
}
