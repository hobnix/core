//! `config apply` against the fake host.

use super::apply::{ApplyFacts, ApplyInput, SEPARATOR};
use super::tests_set::{FILE, Quiet, setup};
use super::{ConfigApply, ConfigRefusal};
use crate::Result;
use crate::ops::{Change, Plan};
use crate::system::Host;

fn input(pairs: &[&str], confirm: Option<&str>) -> ApplyInput {
    ApplyInput {
        pairs: pairs.join(&SEPARATOR.to_string()),
        confirm: confirm.map(str::to_string),
    }
}

fn plan(host: &Host, pairs: &[&str]) -> Result<Plan<ApplyFacts>> {
    ConfigApply::plan(&input(pairs, None), host)
}

fn refusal(result: Result<Plan<ApplyFacts>>) -> (ConfigRefusal, String) {
    let error = result.expect_err("refused");
    (
        ConfigRefusal::of(&error).expect("typed"),
        error.message().to_string(),
    )
}

#[test]
fn the_plan_has_a_step_for_each_option_and_the_sentence_of_the_files() {
    let world = setup(Some(FILE), 0);
    let both = plan(&world.host, &["timeZone=Europe/Vienna", "incusUi=false"]).expect("plan");
    assert_eq!(both.steps.len(), 2);
    assert_eq!(
        both.steps[0],
        "change timeZone in machine.toml from UTC to Europe/Vienna"
    );
    assert_eq!(both.notes.len(), 2);
    assert!(both.notes[0].starts_with("This takes effect with hs rebuild."));
    assert_eq!(both.facts.items.len(), 2);
    assert_eq!(both.facts.lines.len(), 1, "the warning of incusUi");
    let only_settings = plan(&world.host, &["language=de"]).expect("plan");
    assert_eq!(
        only_settings.notes,
        ["This takes effect at once; no rebuild is needed."]
    );
}

#[test]
fn the_first_problem_found_is_the_scripts() {
    let world = setup(Some(FILE), 0);
    for (pairs, expected, text) in [
        (
            &[][..],
            ConfigRefusal::ArgsInvalid,
            "apply needs at least one --set key=value",
        ),
        (
            &["metricsDays=7", "nothing"][..],
            ConfigRefusal::ArgsInvalid,
            "'nothing' is not key=value.",
        ),
        (
            &["metricsDays=7", "metricsDays=8"][..],
            ConfigRefusal::KeyTwice,
            "'metricsDays' is given twice.",
        ),
        (
            &["metricsDays=0", "nothing"][..],
            ConfigRefusal::ValueInvalid,
            "'metricsDays' must be 1 or more.",
        ),
        (
            &["hostId=1"][..],
            ConfigRefusal::NotSettable,
            "'hostId' can not be changed from the interface (edit machine.toml on the server).",
        ),
    ] {
        let (found, said) = refusal(plan(&world.host, pairs));
        assert_eq!((found, said.as_str()), (expected, text), "{pairs:?}");
    }
}

#[test]
fn the_card_needs_its_name_at_the_start_and_nothing_is_written_before() {
    let world = setup(Some(FILE), 0);
    let pairs = ["metricsDays=7", "nic=enp4s0"];
    let error =
        ConfigApply::apply(&input(&pairs, None), &mut Quiet, &world.host).expect_err("no name");
    assert_eq!(
        ConfigRefusal::of(&error),
        Some(ConfigRefusal::ConfirmMissing)
    );
    assert_eq!(*world.machine.written.lock().expect("lock"), None);
    ConfigApply::apply(&input(&pairs, Some("enp4s0")), &mut Quiet, &world.host).expect("done");
    let text = world
        .machine
        .written
        .lock()
        .expect("lock")
        .clone()
        .expect("written");
    assert!(
        text.contains("metricsDays = 7\n") && text.contains("nic = \"enp4s0\"\n"),
        "{text}"
    );
    // the plan promises the file as it was before all of them
    assert_eq!(
        world
            .machine
            .copies
            .lock()
            .expect("lock")
            .last()
            .map(String::as_str),
        Some("kept config")
    );
}

#[test]
fn an_option_that_cannot_be_written_puts_the_file_back_and_names_the_others() {
    let world = setup(Some(FILE), 0);
    let error = ConfigApply::apply(
        &input(&["timeZone=Europe/Vienna", "metricsDays=012"], None),
        &mut Quiet,
        &world.host,
    )
    .expect_err("fails");
    assert_eq!(ConfigRefusal::of(&error), Some(ConfigRefusal::WriteFailed));
    assert_eq!(
        error.message(),
        "machine.toml was not changed (metricsDays failed; written and put back: timeZone); no setting was written."
    );
    assert_eq!(
        world.machine.written.lock().expect("lock").as_deref(),
        Some(FILE)
    );
}

#[test]
fn a_file_that_fails_the_check_is_put_back_and_no_setting_is_written() {
    let world = setup(Some(FILE), 1);
    let error = ConfigApply::apply(
        &input(&["metricsDays=7", "language=de"], None),
        &mut Quiet,
        &world.host,
    )
    .expect_err("refused");
    assert_eq!(ConfigRefusal::of(&error), Some(ConfigRefusal::CheckFailed));
    assert_eq!(
        error.message(),
        "machine.toml would have problems after these changes (hs config check); it was put back, no setting was written."
    );
    assert_eq!(
        world.machine.written.lock().expect("lock").as_deref(),
        Some(FILE)
    );
}

#[test]
fn it_is_an_inline_change_of_machine_toml_alone() {
    let operation = crate::ops::find("config apply").expect("registered");
    assert!(operation.is_inline());
    let targets = ConfigApply::targets(&input(&["metricsDays=7"], None));
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].resource.to_string(), "config:machine.toml");
}
