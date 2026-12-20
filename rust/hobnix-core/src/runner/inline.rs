//! A quick change that runs in the process of its caller (ADR 0046 C5, the exception to ADR 0036 OP1): the plan, the locks, the facts
//! read again under them (OP10) and the apply of a job, but no record, no unit and no push. The caller answers `status done`.

use super::{Locker, lock_set};
use crate::locks::{Label, Wait};
use crate::ops::{Access, CancelClass, Change, CredentialName, JobContext, Resource, RunMode};
use crate::system::Host;
use crate::{Error, Result, Secret};
use std::time::Duration;

/// How long a write waits for a settings file that another writer holds: such a lock is held for a moment (ADR 0046 C2).
const LOCK_WAIT: Duration = Duration::from_secs(10);

/// What `apply` of an inline change sees: no step is written, nothing can be cancelled and there are no passwords.
struct InlineContext;

impl JobContext for InlineContext {
    fn step(&mut self, _text: &str, _cancel: Option<CancelClass>) -> Result<()> {
        Ok(())
    }

    fn safe_point(&mut self) -> Result<()> {
        Ok(())
    }

    fn credential(&mut self, name: CredentialName) -> Result<Secret> {
        Err(Error::refused(format!(
            "{name}: an inline change has no passwords"
        )))
    }
}

/// Plans `C` with `input`, takes the locks of its targets, plans again and applies when the facts still hold, then gives the locks back.
///
/// # Errors
///
/// `Failed` for a change that is not declared inline, that declares passwords, or that changes anything but files of settings (all
/// three are mistakes of the declaration; nothing is done). The plan's error. `Refused` when a lock stays taken for 10 seconds, as
/// [`crate::locks::take`] says, or when the facts changed between the plan and the locks. What `apply` reports.
pub fn run_inline<C: Change>(input: &C::Input, host: &Host, locker: &dyn Locker) -> Result<()> {
    let name = C::DECLARATION.name;
    if C::CHANGE.run != RunMode::Inline || !C::CREDENTIALS.is_empty() {
        return Err(Error::failed(format!(
            "{name} is not declared as an inline change without passwords"
        )));
    }
    let targets = C::targets(input);
    let only_files = targets.iter().all(|target| {
        target.access == Access::Reads || matches!(target.resource, Resource::Config(_))
    });
    if !only_files {
        return Err(Error::failed(format!(
            "{name}: an inline change may only change files of settings"
        )));
    }
    let planned = C::plan(input, host)?;
    let label = Label {
        unit: None,
        job: None,
        what: name.to_string(),
    };
    let held = locker.take(&lock_set(&targets), &label, Wait::UpTo(LOCK_WAIT))?;
    let outcome = apply_if_unchanged::<C>(input, &planned.facts, host);
    // the locks go back when the file is written, before the caller answers
    drop(held);
    outcome
}

fn apply_if_unchanged<C: Change>(input: &C::Input, facts: &C::Facts, host: &Host) -> Result<()> {
    let fresh = C::plan(input, host)?;
    if fresh.facts != *facts {
        return Err(Error::refused(format!(
            "{}: the system changed since the plan, so nothing was changed; start it again to see the new plan",
            C::DECLARATION.name
        )));
    }
    C::apply(input, &mut InlineContext, host)
}
