//! `parts switch` against the fake host.

use super::switch::{PartsSwitch, SwitchAction, SwitchFacts, SwitchInput, SwitchRefusal};
use crate::ops::{CancelClass, Change, CredentialName, JobContext, find};
use crate::system::fake::{FakeKernel, FakeMachine, FakeParts, FakeScripts, FakeSystemd};
use crate::system::{Host, PartFolder};
use crate::{Error, Result, Secret};

fn folder(name: &str, module: bool, capability: &str) -> PartFolder {
    PartFolder {
        name: name.to_string(),
        has_module_file: module,
        capability_toml: Some(capability.to_string()),
        package_toml: None,
    }
}

/// A host with a part with a module (`metrics`), one without (`games`), an extension (`mail`) and an edge part (`edge-mail`).
fn host(machine: &str, built: &str, seconds: Option<&str>) -> (Host, FakeMachine) {
    let fake = FakeMachine {
        current: Some(machine.to_string()),
        seconds: seconds.map(str::to_string),
        ..FakeMachine::default()
    };
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_machine(Box::new(fake.clone()))
    .with_parts(Box::new(FakeParts {
        folders: vec![
            folder("metrics", true, ""),
            folder("games", false, ""),
            folder("mail", false, "extension = true\n"),
            folder("edge-mail", true, ""),
        ],
        built: Some(built.to_string()),
        ..FakeParts::default()
    }));
    (host, fake)
}

fn input(action: SwitchAction, part: &str) -> SwitchInput {
    SwitchInput {
        action: action.word().to_string(),
        part: part.to_string(),
    }
}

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

fn refusal(result: Result<crate::ops::Plan<SwitchFacts>>) -> SwitchRefusal {
    let error = result.expect_err("refused");
    assert!(matches!(error, Error::Refused(_)), "{error}");
    SwitchRefusal::of(&error).expect("a typed reason")
}

const NOT_TIMED: &str = "A rebuild takes several minutes; none has been timed on this server yet.";
const REBUILD: &str = "This takes effect with hs rebuild. A rebuild takes several minutes; none has been timed on this server yet.";

#[test]
fn a_part_with_a_module_that_is_on_asks_for_its_name_to_be_switched_off() {
    let (host, _) = host("capabilities = [\"metrics\"]\n", "metrics\n", None);
    let plan = PartsSwitch::plan(&input(SwitchAction::Disable, "metrics"), &host).expect("plan");
    assert_eq!(
        plan.steps,
        ["take metrics out of the list capabilities of machine.toml"]
    );
    assert_eq!(plan.notes, [REBUILD]);
    assert_eq!(plan.confirm.as_deref(), Some("metrics"));
    assert!(plan.facts.is_on && !plan.facts.is_pending && plan.facts.brings_module);
    assert_eq!(plan.facts.capabilities, ["metrics"]);
}

#[test]
fn switching_a_part_on_asks_for_nothing_and_says_when_it_takes_effect() {
    let (host, _) = host("", "", Some("125\n"));
    let plan = PartsSwitch::plan(&input(SwitchAction::Enable, "metrics"), &host).expect("plan");
    assert_eq!(
        plan.steps,
        ["put metrics into the list capabilities of machine.toml"]
    );
    assert_eq!(
        plan.notes,
        ["This takes effect with hs rebuild. The last rebuild took about 3 min."]
    );
    assert_eq!(plan.confirm, None);
}

#[test]
fn a_part_without_a_module_takes_effect_at_once() {
    let (host, _) = host("", "", None);
    let plan = PartsSwitch::plan(&input(SwitchAction::Enable, "games"), &host).expect("plan");
    assert_eq!(
        plan.notes,
        [
            "This takes effect at once; no rebuild is needed. The pages and commands of games appear or go away at once."
        ]
    );
    assert!(!plan.facts.brings_module);
}

#[test]
fn a_part_that_waits_for_the_rebuild_is_taken_out_again_without_a_question() {
    let (host, _) = host("capabilities = [\"metrics\"]\n", "", None);
    let enable = refusal(PartsSwitch::plan(
        &input(SwitchAction::Enable, "metrics"),
        &host,
    ));
    assert_eq!(enable, SwitchRefusal::Pending);
    let plan = PartsSwitch::plan(&input(SwitchAction::Disable, "metrics"), &host).expect("plan");
    assert_eq!(
        plan.notes,
        ["It was not built yet: nothing stops.", REBUILD]
    );
    assert_eq!(plan.confirm, None);
    assert!(plan.facts.is_pending);
}

#[test]
fn a_part_that_is_in_the_state_asked_for_is_refused() {
    let (host, _) = host("capabilities = [\"metrics\"]\n", "metrics\n", None);
    assert_eq!(
        refusal(PartsSwitch::plan(
            &input(SwitchAction::Enable, "metrics"),
            &host
        )),
        SwitchRefusal::Already
    );
    assert_eq!(
        refusal(PartsSwitch::plan(
            &input(SwitchAction::Disable, "games"),
            &host
        )),
        SwitchRefusal::Already
    );
}

#[test]
fn a_part_that_cannot_be_switched_here_says_why() {
    let (host, _) = host("", "", None);
    for (part, expected) in [
        ("nothing", SwitchRefusal::Unknown),
        ("Bad Name", SwitchRefusal::BadName),
        ("edge-mail", SwitchRefusal::NotSwitchable),
        ("mail", SwitchRefusal::Extension),
    ] {
        let result = PartsSwitch::plan(&input(SwitchAction::Enable, part), &host);
        assert_eq!(refusal(result), expected, "{part}");
    }
    let unknown =
        PartsSwitch::plan(&input(SwitchAction::Enable, "nothing"), &host).expect_err("no");
    assert_eq!(unknown.message(), "There is no part called nothing.");
}

#[test]
fn an_action_that_is_not_enable_or_disable_is_refused() {
    let (host, _) = host("", "", None);
    let bad = SwitchInput {
        action: "toggle".to_string(),
        part: "metrics".to_string(),
    };
    assert_eq!(
        refusal(PartsSwitch::plan(&bad, &host)),
        SwitchRefusal::BadAction
    );
}

#[test]
fn the_time_of_the_last_rebuild_is_read_as_the_script_reads_it() {
    for (text, expected) in [
        (None, NOT_TIMED),
        (Some(""), NOT_TIMED),
        (Some("abc"), NOT_TIMED),
        (Some("1 2"), NOT_TIMED),
        (Some("0\n"), "The last rebuild took about 0 min."),
        (Some("60"), "The last rebuild took about 1 min."),
        (Some("61"), "The last rebuild took about 2 min."),
    ] {
        let (host, _) = host("", "", text);
        let plan = PartsSwitch::plan(&input(SwitchAction::Enable, "metrics"), &host).expect("plan");
        assert_eq!(
            plan.notes,
            [format!("This takes effect with hs rebuild. {expected}")],
            "{text:?}"
        );
    }
}

fn apply(action: SwitchAction, part: &str, machine: &str) -> (Option<String>, Vec<String>) {
    let (host, fake) = host(machine, "", None);
    PartsSwitch::apply(&input(action, part), &mut Quiet, &host).expect("applied");
    let text = fake.written.lock().expect("lock").clone();
    let copies = fake.copies.lock().expect("lock").clone();
    (text, copies)
}

#[test]
fn the_list_keeps_its_order_and_the_others_when_a_part_is_added_or_taken_out() {
    let file = "# parts\nhostName = \"box\"\ncapabilities = [\"a\", \"metrics\", \"b\"]\n";
    let (text, copies) = apply(SwitchAction::Disable, "metrics", file);
    assert_eq!(
        text.as_deref(),
        Some("# parts\nhostName = \"box\"\ncapabilities = [\"a\", \"b\"]\n")
    );
    assert_eq!(copies, ["ext"]);
    let (added, _) = apply(SwitchAction::Enable, "games", file);
    assert_eq!(
        added.as_deref(),
        Some(
            "# parts\nhostName = \"box\"\ncapabilities = [\"a\", \"metrics\", \"b\", \"games\"]\n"
        )
    );
}

#[test]
fn a_file_without_the_list_gets_one_and_the_last_part_leaves_an_empty_list() {
    let (text, _) = apply(SwitchAction::Enable, "metrics", "hostName = \"box\"\n");
    assert_eq!(
        text.as_deref(),
        Some("hostName = \"box\"\n\ncapabilities = [\"metrics\"]\n")
    );
    let (emptied, _) = apply(
        SwitchAction::Disable,
        "metrics",
        "capabilities = [\"metrics\"]\n",
    );
    assert_eq!(emptied.as_deref(), Some("capabilities = []\n"));
}

#[test]
fn a_file_that_cannot_be_changed_fails_the_change() {
    let (host, _) = host("capabilities = [\n", "", None);
    let error = PartsSwitch::apply(&input(SwitchAction::Enable, "metrics"), &mut Quiet, &host)
        .expect_err("fails");
    assert_eq!(SwitchRefusal::of(&error), None);
}

#[test]
fn it_is_an_inline_change_of_machine_toml_alone() {
    let operation = find("parts switch").expect("registered");
    assert!(operation.is_inline());
    let targets = PartsSwitch::targets(&input(SwitchAction::Enable, "metrics"));
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].resource.to_string(), "config:machine.toml");
}
