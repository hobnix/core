use super::{PresetPlan, PresetPlanInput, PresetRefusal};
use crate::ops::{Read, SysLines};
use crate::system::fake::{
    FakeKernel, FakeMachine, FakeParts, FakePresets, FakeScripts, FakeSystemd,
};
use crate::system::{Host, PresetFile};
use std::collections::BTreeMap;

const ITEMS: &str = r#"{"items": [
  {"key": "role", "store": "machine"}, {"key": "gpu", "store": "machine"},
  {"key": "capabilities", "store": "machine"}, {"key": "adDomain", "store": "machine"},
  {"key": "dashboard", "store": "settings"}, {"key": "backupNewShares", "store": "settings"}
]}"#;

const PRESET: &str = "title = \"Example\"\n[machine]\nrole = \"edge\"\ncapabilities = [\"a\", \"b\"]\nadDomain = { realm = \"X\", workgroup = \"Y\" }\n[settings]\ndashboard = \"web\"\nbackupNewShares = false\n";

fn host(preset: &str, machine: Option<&str>, settings: &[(&str, &str)]) -> Host {
    let files = vec![PresetFile {
        name: "example".to_string(),
        text: preset.to_string(),
    }];
    let machine = FakeMachine {
        current: machine.map(str::to_string),
        items: Some(ITEMS.to_string()),
        ..FakeMachine::default()
    };
    let parts = FakeParts {
        settings: settings
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect::<BTreeMap<_, _>>(),
        ..FakeParts::default()
    };
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_machine(Box::new(machine))
    .with_parts(Box::new(parts))
    .with_presets(Box::new(FakePresets { files }))
}

fn plan(host: &Host, action: &str, name: &str) -> crate::Result<String> {
    let input = PresetPlanInput {
        action: action.to_string(),
        name: name.to_string(),
    };
    PresetPlan::read(&input, host).map(|lines| lines.sys_lines())
}

fn code(error: &crate::Error) -> Option<&'static str> {
    std::error::Error::source(error)
        .and_then(|cause| cause.downcast_ref::<PresetRefusal>())
        .map(|refusal| refusal.code())
}

#[test]
fn everything_unset_is_a_step_each_in_the_order_of_the_file_and_the_machine_notes() {
    let answer = plan(&host(PRESET, Some(""), &[]), "apply", "example").unwrap();
    assert_eq!(
        answer,
        "status\tok\nheading\tapply the preset Example\n\
         step\tset role = \"edge\"\nstep\tset capabilities = [\"a\", \"b\"]\n\
         step\tset adDomain = { realm = \"X\", workgroup = \"Y\" }\n\
         step\tset dashboard = web\nstep\tset backupNewShares = false\n\
         note\tmachine.toml changes; hs rebuild applies them\nlong\tno\n"
    );
}

#[test]
fn a_key_that_is_set_is_kept_and_a_plan_of_settings_only_has_no_rebuild_note() {
    let machine = "role = \"x\"\ncapabilities = []\nadDomain = {}\n";
    let answer = plan(
        &host(PRESET, Some(machine), &[("dashboard", "old")]),
        "apply",
        "example",
    )
    .unwrap();
    assert_eq!(
        answer,
        "status\tok\nheading\tapply the preset Example\n\
         note\trole is set already and is kept\nnote\tcapabilities is set already and is kept\n\
         note\tadDomain is set already and is kept\nnote\tdashboard is set already and is kept\n\
         step\tset backupNewShares = false\nlong\tno\n"
    );
}

#[test]
fn when_everything_is_set_the_plan_says_so() {
    let machine = "role = 1\ncapabilities = 1\nadDomain = 1\n";
    let settings = [("dashboard", "a"), ("backupNewShares", "false")];
    let answer = plan(&host(PRESET, Some(machine), &settings), "apply", "example").unwrap();
    assert!(answer.ends_with("note\teverything in this preset is set already\nlong\tno\n"));
    assert!(!answer.contains("step\t"));
}

#[test]
fn a_missing_or_unparsable_machine_file_has_nothing_set_and_an_empty_setting_is_not_set() {
    let preset = "[machine]\nrole = \"edge\"\n[settings]\ndashboard = \"web\"\n";
    for machine in [None, Some("this is not toml")] {
        let answer = plan(
            &host(preset, machine, &[("dashboard", "")]),
            "apply",
            "example",
        );
        assert_eq!(
            answer.unwrap(),
            "status\tok\nheading\tapply the preset example\nstep\tset role = \"edge\"\nstep\tset dashboard = web\nnote\tmachine.toml changes; hs rebuild applies them\nlong\tno\n"
        );
    }
}

#[test]
fn the_title_is_the_english_one_then_the_plain_one_then_the_name() {
    let host = |text: &str| host(text, Some(""), &[]);
    let heading = |text: &str| {
        let answer = plan(&host(text), "apply", "example").unwrap();
        answer.lines().nth(1).unwrap().to_string()
    };
    assert_eq!(
        heading("title_en = \"E\"\ntitle = \"T\""),
        "heading\tapply the preset E"
    );
    assert_eq!(
        heading("title_en = \"\"\ntitle = \"T\""),
        "heading\tapply the preset T"
    );
    assert_eq!(heading("title = \"\""), "heading\tapply the preset ");
    assert_eq!(heading(""), "heading\tapply the preset example");
    assert!(plan(&host("title = 5"), "apply", "example").is_err());
}

#[test]
fn an_unknown_action_name_or_file_is_refused_with_its_code_and_text() {
    let host = host(PRESET, Some(""), &[]);
    let action = plan(&host, "frobnicate", "example").unwrap_err();
    assert_eq!(code(&action), Some("action.unknown"));
    assert_eq!(action.message(), "unknown action (apply)");
    for name in [
        "",
        "Example",
        "-x",
        "a/b",
        "../x",
        "nothere",
        &"a".repeat(42),
    ] {
        let named = plan(&host, "apply", name).unwrap_err();
        assert_eq!(code(&named), Some("preset.unknown"), "{name}");
        assert_eq!(named.message(), format!("No preset called '{name}'."));
    }
    let broken = self::host("this is not toml", Some(""), &[]);
    let parsed = plan(&broken, "apply", "example").unwrap_err();
    assert_eq!(code(&parsed), Some("preset.unknown"));
}

#[test]
fn a_name_of_forty_one_letters_is_taken_and_one_of_forty_two_is_not() {
    let name = "a".repeat(41);
    let files = vec![PresetFile {
        name: name.clone(),
        text: String::new(),
    }];
    let host = host("", Some(""), &[]).with_presets(Box::new(FakePresets { files }));
    assert!(plan(&host, "apply", &name).is_ok());
}

#[test]
fn an_option_that_is_unknown_or_in_the_wrong_table_makes_the_whole_preset_unreadable() {
    for text in [
        "[machine]\nrole = \"edge\"\nnonsense = 1\n",
        "[machine]\ndashboard = \"web\"\n",
        "[settings]\nrole = \"edge\"\n",
        "machine = 5\n",
        "[machine]\nrole = 2026-01-01\n",
        "[machine]\ngpu = 1e20\n",
        "[settings]\ndashboard = [\"a\"]\n",
        "[settings]\ndashboard = \"a\\nb\"\n",
        "recipes = [1]\n",
    ] {
        let refused = plan(&host(text, Some(""), &[]), "apply", "example").unwrap_err();
        assert_eq!(code(&refused), Some("preset.unreadable"), "{text}");
    }
}

#[test]
fn values_are_written_as_python_does() {
    let preset = "[machine]\nrole = \"a\\\"b\\\\c\\nd é\"\ngpu = 1.5\ncapabilities = [true, 2, []]\nadDomain = {}\n";
    let answer = plan(&host(preset, Some(""), &[]), "apply", "example").unwrap();
    assert!(
        answer.contains("step\tset role = \"a\\\"b\\\\c\\nd é\"\n"),
        "{answer}"
    );
    assert!(answer.contains("step\tset gpu = 1.5\n"));
    assert!(answer.contains("step\tset capabilities = [true, 2, []]\n"));
    assert!(answer.contains("step\tset adDomain = {  }\n"));
}
