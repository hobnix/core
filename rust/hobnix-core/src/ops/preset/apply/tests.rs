use super::{ApplyFacts, PresetApply};
use crate::ops::preset::plan::PresetPlanInput;
use crate::ops::{CancelClass, Change, CredentialName, JobContext};
use crate::system::fake::{
    FakeKernel, FakeMachine, FakeParts, FakePresets, FakeScripts, FakeSystemd,
};
use crate::system::{Host, PresetFile};
use crate::{Error, Result, Secret};

const ITEMS: &str = r#"{"items": [
  {"key": "role", "store": "machine"}, {"key": "gpu", "store": "machine"},
  {"key": "adDomain", "store": "machine"},
  {"key": "dashboard", "store": "settings"}, {"key": "backupNewShares", "store": "settings"}
]}"#;

const PRESET: &str = "[machine]\nrole = \"edge\"\ngpu = \"nvidia\"\n[settings]\ndashboard = \"web\"\nbackupNewShares = false\n";

struct Quiet;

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

struct Setup {
    host: Host,
    machine: FakeMachine,
    parts: FakeParts,
}

fn setup(preset: &str, file: Option<&str>, settings: &[(&str, &str)]) -> Setup {
    let machine = FakeMachine {
        current: file.map(str::to_string),
        items: Some(ITEMS.to_string()),
        ..FakeMachine::default()
    };
    let parts = FakeParts {
        settings: settings
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect(),
        ..FakeParts::default()
    };
    let files = vec![PresetFile {
        name: "p".to_string(),
        text: preset.to_string(),
    }];
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_machine(Box::new(machine.clone()))
    .with_parts(Box::new(parts.clone()))
    .with_presets(Box::new(FakePresets { files }));
    Setup {
        host,
        machine,
        parts,
    }
}

fn input() -> PresetPlanInput {
    PresetPlanInput {
        action: "apply".to_string(),
        name: "p".to_string(),
    }
}

fn written(setup: &Setup) -> Option<String> {
    setup.machine.written.lock().expect("lock").clone()
}

fn keys(facts: &ApplyFacts) -> Vec<&str> {
    facts.to_set.iter().map(|one| one.key.as_str()).collect()
}

#[test]
fn the_plan_lists_what_is_not_set_in_the_order_it_is_written_and_says_a_rebuild_follows() {
    let setup = setup(PRESET, Some("gpu = \"amd\"\n"), &[]);
    let plan = PresetApply::plan(&input(), &setup.host).expect("plan");
    assert_eq!(keys(&plan.facts), ["role", "dashboard", "backupNewShares"]);
    assert_eq!(
        plan.steps,
        [
            "set role = \"edge\"",
            "set dashboard = web",
            "set backupNewShares = false"
        ]
    );
    assert_eq!(plan.notes.len(), 1);
}

#[test]
fn a_plan_of_settings_only_has_no_rebuild_note_and_a_set_preset_has_no_step() {
    let preset = "[settings]\ndashboard = \"web\"\n";
    let only = setup(preset, Some(""), &[]);
    let settings_only = PresetApply::plan(&input(), &only.host).expect("plan");
    assert!(settings_only.notes.is_empty());
    let set = setup(preset, Some(""), &[("dashboard", "old")]);
    let nothing = PresetApply::plan(&input(), &set.host).expect("plan");
    assert!(nothing.steps.is_empty() && nothing.facts.to_set.is_empty());
}

#[test]
fn a_start_writes_what_is_not_set_and_never_overwrites_what_is() {
    let setup = setup(
        PRESET,
        Some("# keep\ngpu = \"amd\"\n"),
        &[("dashboard", "old")],
    );
    PresetApply::apply(&input(), &mut Quiet, &setup.host).expect("apply");
    let text = written(&setup).expect("machine.toml written");
    assert_eq!(text, "# keep\ngpu = \"amd\"\n\nrole = \"edge\"\n");
    let settings = setup.parts.written.lock().expect("lock").clone();
    assert_eq!(
        settings.get("dashboard"),
        None,
        "a set setting is not touched"
    );
    assert_eq!(
        settings.get("backupNewShares"),
        Some(&Some("false".to_string()))
    );
    assert_eq!(
        setup.machine.copies.lock().expect("lock").as_slice(),
        ["preset"]
    );
}

#[test]
fn a_start_of_a_preset_that_is_set_changes_nothing() {
    let setup = setup(
        PRESET,
        Some("role = 1\ngpu = 2\n"),
        &[("dashboard", "a"), ("backupNewShares", "b")],
    );
    PresetApply::apply(&input(), &mut Quiet, &setup.host).expect("apply");
    assert_eq!(written(&setup), None);
    assert!(setup.parts.written.lock().expect("lock").is_empty());
}

#[test]
fn a_write_that_fails_in_the_middle_keeps_the_options_before_it_and_names_both() {
    // the second machine option is no valid line of machine.toml: the edit refuses it after the first was written
    let preset =
        "[machine]\nrole = \"edge\"\nadDomain = { \"a b\" = 1 }\n[settings]\ndashboard = \"web\"\n";
    let setup = setup(preset, Some(""), &[]);
    let error = PresetApply::apply(&input(), &mut Quiet, &setup.host).expect_err("refused");
    assert_eq!(
        error.message(),
        "the preset could not be applied: adDomain could not be written (set before it: role)"
    );
    let cause = std::error::Error::source(&error)
        .and_then(|cause| cause.downcast_ref::<crate::ops::PresetRefusal>())
        .map(|refusal| refusal.code());
    assert_eq!(cause, Some("preset.apply-failed"));
    assert_eq!(written(&setup).as_deref(), Some("\nrole = \"edge\"\n"));
    assert!(
        setup.parts.written.lock().expect("lock").is_empty(),
        "the settings after the failure are not written"
    );
}

#[test]
fn a_missing_machine_toml_fails_at_the_first_machine_option_with_nothing_set() {
    let setup = setup(PRESET, None, &[]);
    let error = PresetApply::apply(&input(), &mut Quiet, &setup.host).expect_err("refused");
    assert_eq!(
        error.message(),
        "the preset could not be applied: role could not be written (nothing was set before it)"
    );
}

#[test]
fn a_preset_that_cannot_be_read_is_refused_before_any_write() {
    let setup = setup(
        "[machine]\nnonsense = 1\n[settings]\ndashboard = \"web\"\n",
        Some(""),
        &[],
    );
    assert!(PresetApply::apply(&input(), &mut Quiet, &setup.host).is_err());
    assert!(setup.parts.written.lock().expect("lock").is_empty());
    assert_eq!(written(&setup), None);
}
