//! The functions an [`Operation`](super::Operation) points to, one for each operation type: they read the input of the operation from
//! JSON and call its type.

use super::{
    Change, CredentialName, InlineOf, Plan, Read, Requester, RunMode, SysLines, requester,
};
use crate::runner::{JobDesk, Locker, LogEvents, Origin, Started, run_inline, start_change};
use crate::system::Host;
use crate::{Error, Result, Secret};
use serde::Deserialize;
use serde_json::Value;

/// What a call gives back, in the forms the front ends take.
#[derive(Debug)]
pub struct Answer {
    pub(super) sys_lines: String,
    pub(super) raw: Option<Vec<u8>>,
}

impl Answer {
    /// The `hs sys` lines.
    pub fn sys_lines(&self) -> &str {
        &self.sys_lines
    }

    /// What a front end writes: the bytes of an output that is no text, else the lines.
    pub fn bytes(&self) -> &[u8] {
        self.raw.as_deref().unwrap_or(self.sys_lines.as_bytes())
    }
}

/// A change is never called directly: it runs as a job (OP1), which `runner::start_change` starts.
pub(super) fn refuse_change<C: Change>(
    requester: &Requester,
    input: &Value,
    _host: &Host,
) -> Result<Answer> {
    requester::check(requester, &C::DECLARATION)?;
    change_input::<C>(input)?;
    let name = C::DECLARATION.name;
    Err(Error::refused(format!(
        "{name} is a change: it runs as a job"
    )))
}

pub(super) fn plan_change<C: Change>(
    requester: &Requester,
    input: &Value,
    host: &Host,
) -> Result<Plan<Value>> {
    requester::check(requester, &C::DECLARATION)?;
    let plan = C::plan(&change_input::<C>(input)?, host)?;
    let facts = serde_json::to_value(&plan.facts).map_err(|error| {
        Error::failed(format!(
            "{}: the facts cannot be written",
            C::DECLARATION.name
        ))
        .because(error)
    })?;
    Ok(Plan {
        steps: plan.steps,
        notes: plan.notes,
        confirm: plan.confirm,
        facts,
    })
}

/// How `C` runs inline; None for a change that runs as a job.
pub(super) fn inline_of<C: Change>() -> Option<InlineOf> {
    if C::CHANGE.run == RunMode::Inline {
        Some(inline_change::<C>)
    } else {
        None
    }
}

/// A change that runs inline: the checks of OP6, then the plan, the locks, the facts read again and the apply of the runner.
pub(super) fn inline_change<C: Change>(
    requester: &Requester,
    input: &Value,
    host: &Host,
    locker: &dyn Locker,
) -> Result<()> {
    requester::check(requester, &C::DECLARATION)?;
    run_inline::<C>(&change_input::<C>(input)?, host, locker)
}

pub(super) fn start_job<C: Change>(
    requester: &Requester,
    input: &Value,
    origin: Origin<'_>,
    credentials: &[(CredentialName, &Secret)],
    host: &Host,
    desk: &dyn JobDesk,
    locker: &dyn Locker,
) -> Result<Started> {
    requester::check(requester, &C::DECLARATION)?;
    let input = change_input::<C>(input)?;
    // the job's events go to the event log through the scripts of `host`, as a shell job's do
    let events = LogEvents { host };
    start_change::<C>(&input, origin, credentials, host, desk, locker, &events)
}

/// The input of `C` from `value`; refused with what serde says when it is not one.
pub(super) fn change_input<C: Change>(value: &Value) -> Result<C::Input> {
    C::Input::deserialize(value).map_err(|error| Error::refused(error.to_string()).because(error))
}

pub(super) fn run_read<R: Read>(
    requester: &Requester,
    input: &Value,
    host: &Host,
) -> Result<Answer> {
    requester::check(requester, &R::DECLARATION)?;
    let input = read_input::<R>(input)?;
    let output = R::read(&input, host)?;
    Ok(Answer {
        sys_lines: output.sys_lines(),
        raw: output.raw_bytes().map(<[u8]>::to_vec),
    })
}

/// The input of `R` from `value`; refused with what serde says when it is not one.
pub(super) fn read_input<R: Read>(value: &Value) -> Result<R::Input> {
    R::Input::deserialize(value).map_err(|error| Error::refused(error.to_string()).because(error))
}
