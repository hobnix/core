//! `setup wizard-done`: closes the first-run wizard of the web interface (`hs sys setup plan|start wizard-done`, scripts/setup-change.sh).
//! A quick change of a file of settings, so it runs inline (ADR 0046 C5) under the lock of `first-run.json`.

use super::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, JobContext, NoInput, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::locks::ConfigFile;
use crate::system::{Host, Wizard};
use crate::{Error, Result};

#[cfg(test)]
mod tests;

/// The operation `setup wizard-done`.
pub(crate) struct SetupWizardDone;

/// What the person sees when the wizard is not open (the text of `setup.not-open`).
pub(crate) const NOT_OPEN: &str = "The first-run wizard is not open.";

/// The one step of the plan, as the script says it.
const STEP: &str =
    "the wizard is not shown again; the Setup page keeps the checklist of what is open";

impl Change for SetupWizardDone {
    type Input = NoInput;
    /// The word of the wizard state the plan saw.
    type Facts = String;
    const DECLARATION: Declaration = Declaration {
        name: "setup wizard-done",
        summary: "Close the first-run wizard",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Inline,
        danger: Danger::Normal,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 10 },
        after_interrupt: AfterInterrupt::SafeToRepeat,
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Config(ConfigFile::FirstRun),
            access: Access::Changes,
        }]
    }

    fn plan(_input: &NoInput, host: &Host) -> Result<Plan<String>> {
        let wizard = host.first_run().wizard()?;
        if wizard != Wizard::Open {
            return Err(Error::refused(NOT_OPEN));
        }
        Ok(Plan {
            steps: vec![STEP.to_string()],
            notes: Vec::new(),
            confirm: None,
            facts: wizard.word().to_string(),
        })
    }

    fn apply(_input: &NoInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step("close the first-run wizard", None)?;
        host.first_run().close_wizard()?;
        Ok(())
    }
}
