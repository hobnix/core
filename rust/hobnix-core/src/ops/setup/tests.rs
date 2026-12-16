//! `setup wizard-done` against the fake first-run file.

use super::*;
use crate::Secret;
use crate::ops::{CancelClass, CredentialName, JobContext};
use crate::system::fake::{FakeFirstRun, FakeKernel, FakeScripts, FakeSystemd};

fn host(first_run: &FakeFirstRun) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_first_run(Box::new(first_run.clone()))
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

#[test]
fn an_open_wizard_has_the_plan_of_the_script() {
    let first_run = FakeFirstRun::in_state(Wizard::Open);
    let plan = SetupWizardDone::plan(&NoInput, &host(&first_run)).expect("a plan");
    assert_eq!(plan.steps, [STEP]);
    assert_eq!(plan.facts, "open");
    assert_eq!(plan.confirm, None);
}

#[test]
fn a_wizard_that_is_not_open_is_refused_with_the_sentence_of_the_script() {
    for state in [Wizard::None, Wizard::Done] {
        let first_run = FakeFirstRun::in_state(state);
        let refusal = SetupWizardDone::plan(&NoInput, &host(&first_run)).expect_err("refused");
        assert!(matches!(refusal, Error::Refused(_)), "{state:?}");
        assert_eq!(refusal.message(), NOT_OPEN);
    }
}

#[test]
fn apply_closes_the_wizard_and_a_second_apply_changes_nothing() {
    let first_run = FakeFirstRun::in_state(Wizard::Open);
    let host = host(&first_run);
    SetupWizardDone::apply(&NoInput, &mut Quiet, &host).expect("closed");
    assert_eq!(first_run.now(), Wizard::Done);
    SetupWizardDone::apply(&NoInput, &mut Quiet, &host).expect("still fine");
    assert_eq!(first_run.now(), Wizard::Done);
}

#[test]
fn a_file_that_cannot_be_written_fails_the_change() {
    let first_run = FakeFirstRun::in_state(Wizard::Open).failing();
    let error = SetupWizardDone::apply(&NoInput, &mut Quiet, &host(&first_run)).expect_err("fails");
    assert!(error.to_string().contains("first-run"));
}

#[test]
fn the_change_touches_the_first_run_file_alone() {
    let targets = SetupWizardDone::targets(&NoInput);
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].resource.to_string(), "config:first-run");
}
