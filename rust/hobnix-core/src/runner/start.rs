//! The start of a core job (ADR 0036 OP9, ADR 0038 JR2 to JR5, JR20): plan, claim the job with its details, ask systemd for its unit,
//! return the job id at once. The facts are compared again inside the unit, not here.

use super::JobDesk;
use crate::jobs::{
    AfterInterruptNote, Claimed, DETAILS_VERSION, DetailTarget, Details, NewJob, RequestId,
};
use crate::ops::{Access, AfterInterrupt, Change, Plan, Target};
use crate::system::{Host, JobUnit, UnitName};
use crate::{Error, Result};

/// What a start gave the caller at once (OP9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// A new job; its unit is asked for.
    New {
        /// The id of the job.
        job: String,
    },
    /// The job this request id started already (JR5); no second unit.
    Existing {
        /// The id of the job.
        job: String,
    },
}

/// Plans `C` with `input`, claims a job (JR5) and asks systemd for its unit (JR2, JR3).
///
/// # Errors
///
/// The plan's error (nothing is recorded); `Refused` for a reused request id; `Failed` when the record or details cannot be written
/// (JR20: no unit is started) or systemd refuses the unit (the record then ends `failed`, category `start`).
pub fn start_change<C: Change>(
    input: &C::Input,
    request: Option<RequestId>,
    source: &str,
    initiator: &str,
    host: &Host,
    desk: &dyn JobDesk,
) -> Result<Started> {
    let plan = C::plan(input, host)?;
    let details = details_of::<C>(input, &plan, request)?;
    let slug = C::DECLARATION.name.replace(' ', "-");
    let description = plan
        .steps
        .first()
        .map_or(C::DECLARATION.summary, String::as_str);
    let job = NewJob {
        slug: &slug,
        description,
        // the unit is named after the id, which the claim makes
        unit: "-",
        source,
        initiator,
        ..NewJob::default()
    };
    let id = match desk.claim(&job, &details)? {
        Claimed::New(id) => id,
        Claimed::Existing(id) => return Ok(Started::Existing { job: id }),
    };
    if let Err(error) = launch(&id, description, host, desk) {
        if desk.end_unstarted(&id, &error).is_err() {
            // The error of the start is the one to report, as `save_details_or_end` does. A record that could not be ended stays
            // queued, and no unit runs it.
        }
        return Err(error);
    }
    Ok(Started::New { job: id })
}

/// Names the unit after the job, writes that name into the record and asks systemd for the unit.
fn launch(id: &str, description: &str, host: &Host, desk: &dyn JobDesk) -> Result<()> {
    let name = UnitName::for_job(id)?;
    desk.set_unit(id, &name)?;
    let args = ["job", "run", id];
    let unit = JobUnit::new(&name, description, &args)?;
    host.systemd()
        .start_job_unit(&unit)
        .map_err(|error| Error::failed("the job could not be started").because(error))
}

/// The details of the job (N4): what `hobnix job run` reads back.
fn details_of<C: Change>(
    input: &C::Input,
    plan: &Plan<C::Facts>,
    request_id: Option<RequestId>,
) -> Result<Details> {
    let operation = C::DECLARATION.name;
    let as_json = |error: serde_json::Error| {
        Error::failed(format!("{operation}: the job details cannot be written")).because(error)
    };
    Ok(Details {
        version: DETAILS_VERSION,
        operation: operation.to_string(),
        input: serde_json::to_value(input).map_err(as_json)?,
        plan: serde_json::to_value(plan).map_err(as_json)?,
        targets: C::targets(input).into_iter().map(target_of).collect(),
        request_id,
        after_interrupt: note_of(C::CHANGE.after_interrupt),
        extra: serde_json::Map::new(),
    })
}

fn target_of(target: Target) -> DetailTarget {
    let access = match target.access {
        Access::Reads => "reads",
        Access::Changes => "changes",
    };
    DetailTarget {
        resource: target.resource.to_string(),
        access: access.to_string(),
        extra: serde_json::Map::new(),
    }
}

fn note_of(after: AfterInterrupt) -> AfterInterruptNote {
    let how = match after {
        AfterInterrupt::SafeToRepeat => None,
        AfterInterrupt::InspectFirst { how } => Some(how.to_string()),
    };
    AfterInterruptNote {
        word: after.word().to_string(),
        how,
        extra: serde_json::Map::new(),
    }
}
