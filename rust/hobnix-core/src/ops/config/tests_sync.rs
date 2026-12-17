//! `config sync` against the fake host.

use super::tests_set::{Quiet, setup};
use super::{ConfigRefusal, ConfigSync};
use crate::ops::{Change, NoInput};

const EXAMPLE: &str = "# The name.\nhostName = \"box\"\n\n# The card.\nnic = \"enp3s0\"\n\n# Optional\n# gpu = \"nvidia\"\n";

fn host_with(file: Option<&str>, example: Option<&str>) -> super::tests_set::Setup {
    let world = setup(file, 0);
    let machine = crate::system::fake::FakeMachine {
        example: example.map(str::to_string),
        ..world.machine.clone()
    };
    super::tests_set::Setup {
        host: world.host.with_machine(Box::new(machine.clone())),
        machine,
    }
}

fn refusal(file: Option<&str>, example: Option<&str>) -> (ConfigRefusal, String) {
    let world = host_with(file, example);
    let error = ConfigSync::plan(&NoInput, &world.host).expect_err("refused");
    (
        ConfigRefusal::of(&error).expect("typed"),
        error.message().to_string(),
    )
}

#[test]
fn the_plan_lists_the_new_options_with_what_they_are() {
    let world = host_with(Some("hostName = \"mine\"\n"), Some(EXAMPLE));
    let plan = ConfigSync::plan(&NoInput, &world.host).expect("plan");
    assert_eq!(
        plan.steps,
        ["new option nic: The card.", "new option gpu: Optional"]
    );
    assert_eq!(plan.notes.len(), 1);
    assert_eq!(plan.facts.new.len(), 2);
}

#[test]
fn a_file_in_the_layout_a_missing_file_and_a_missing_example_have_nothing_new() {
    let full = "# The name.\nhostName = \"box\"\n\n# The card.\nnic = \"enp3s0\"\n\n# Optional\n# gpu = \"nvidia\"\n";
    assert_eq!(
        refusal(Some(full), Some(EXAMPLE)).0,
        ConfigRefusal::NothingNew
    );
    assert_eq!(refusal(None, Some(EXAMPLE)).0, ConfigRefusal::NoMachineToml);
    assert_eq!(refusal(Some("a = 1\n"), None).0, ConfigRefusal::NothingNew);
    // a file that does not parse is not listed by the script either
    assert_eq!(
        refusal(Some("a = \n"), Some(EXAMPLE)).0,
        ConfigRefusal::NothingNew
    );
    assert_eq!(
        refusal(Some(full), Some(EXAMPLE)).1,
        "Nothing is new: machine.toml is in the layout of the example already."
    );
}

#[test]
fn a_start_writes_the_layout_and_keeps_the_old_file() {
    let world = host_with(Some("hostName = \"mine\"\nbogus = 1\n"), Some(EXAMPLE));
    ConfigSync::apply(&NoInput, &mut Quiet, &world.host).expect("done");
    let written = world
        .machine
        .written
        .lock()
        .expect("lock")
        .clone()
        .expect("written");
    assert!(
        written.starts_with("# The name.\nhostName = \"mine\"\n"),
        "{written}"
    );
    assert!(
        written.contains("# These keys are not in machine.toml.example"),
        "{written}"
    );
    assert!(written.ends_with("bogus = 1\n"), "{written}");
    assert_eq!(
        world.machine.copies.lock().expect("lock").as_slice(),
        ["sync"]
    );
}

#[test]
fn it_is_an_inline_change_of_machine_toml_alone() {
    let operation = crate::ops::find("config sync").expect("registered");
    assert!(operation.is_inline());
    let targets = ConfigSync::targets(&NoInput);
    assert_eq!(targets[0].resource.to_string(), "config:machine.toml");
}
