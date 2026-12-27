//! The start of a core job (ADR 0036 OP9, ADR 0038 JR2 to JR5, JR20): plan, claim the job with its details, ask systemd for its unit,
//! return the job id at once. The facts are compared again inside the unit, not here.

use super::{JobDesk, JobEvent, JobEvents, Locker, lock_set};
use crate::jobs::{
    AfterInterruptNote, Claimed, DETAILS_VERSION, DetailTarget, Details, NewJob, RequestId,
};
use crate::locks::{Label, Wait};
use crate::ops::{Access, AfterInterrupt, Change, CredentialName, Danger, Plan, RunMode, Target};
use crate::system::{Host, JobUnit, UnitCredential, UnitName};
use crate::{Error, Result, Secret};

/// Who asked for a job: what the record's `source` and `initiator` and the details' request id get.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin<'a> {
    /// The request id of the caller, which makes a repeated request start no second job (JR5).
    pub request: Option<RequestId>,
    /// What started it: `cli`, `web`, `timer` or `extension`.
    pub source: &'a str,
    /// The login name of the person who started it.
    pub initiator: &'a str,
}

/// What a start gave the caller at once (OP9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    /// A new job; its unit is asked for.
    New {
        /// The id of the job.
        job: String,
        /// Lines for the caller to show as `hobnix: <line>`: each a staged password file that could not be removed after the start
        /// (its path only). The job runs all the same.
        problems: Vec<String>,
    },
    /// The job this request id started already (JR5); no second unit.
    Existing {
        /// The id of the job.
        job: String,
    },
}

/// Plans `C` with `input`, claims a job (JR5) and asks systemd for its unit (JR2, JR3), which gets `credentials` (JR16). The
/// passwords go to the unit only, never into the record or the details. A job a timer did not start is refused when a lock it needs
/// is held at that moment (N3); a timer's job waits for its locks in its unit instead (owner answer 3). A repeated request whose
/// job's start was cut off before its unit (more than [`crate::jobs::START_GRACE_SECONDS`] ago, no unit running) ends that job
/// `failed` and still gets its id; every start also ends any other job whose start was cut off that way.
///
/// # Errors
///
/// `Refused` when `credentials` are not the passwords `C` declares, before anything else; the plan's error (nothing is recorded);
/// `Refused` for a reused request id; `Refused` when a lock is held, as [`crate::locks::take`] says (nothing is recorded); `Failed`
/// when the record or details cannot be written (JR20: no unit is started) or systemd refuses the unit (the record then ends
/// `failed`, category `start`).
pub fn start_change<C: Change>(
    input: &C::Input,
    origin: Origin<'_>,
    credentials: &[(CredentialName, &Secret)],
    host: &Host,
    desk: &dyn JobDesk,
    locker: &dyn Locker,
    events: &dyn JobEvents,
) -> Result<Started> {
    if C::CHANGE.run == RunMode::Inline {
        return Err(Error::refused(format!(
            "{}: a quick change runs inline, not as a job",
            C::DECLARATION.name
        )));
    }
    check_credentials::<C>(credentials)?;
    let plan = C::plan(input, host)?;
    let Origin {
        request,
        source,
        initiator,
    } = origin;
    let details = details_of::<C>(input, &plan, request)?;
    let slug = C::DECLARATION.name.replace(' ', "-");
    let description = plan
        .steps
        .first()
        .map_or(C::DECLARATION.summary, String::as_str);
    let key = C::row_key(input).unwrap_or_default();
    let submission = Submission {
        job: NewJob {
            slug: &slug,
            description,
            // the unit is named after the id, which the claim makes
            unit: "-",
            source,
            initiator,
            key: &key,
            ..NewJob::default()
        },
        details: &details,
        targets: C::targets(input),
        what: C::DECLARATION.name,
        credentials,
    };
    submit(&submission, host, desk, locker, events)
}

/// A job that is planned and ready to be claimed.
pub(crate) struct Submission<'a> {
    pub(crate) job: NewJob<'a>,
    pub(crate) details: &'a Details,
    pub(crate) targets: Vec<Target>,
    /// The operation's name, for the label of a lock.
    pub(crate) what: &'a str,
    pub(crate) credentials: &'a [(CredentialName, &'a Secret)],
}

/// Claims a planned job (JR5) and asks systemd for its unit (JR2, JR3): the part of a start that is the same for a change of the
/// core and an operation of a package.
pub(crate) fn submit(
    submission: &Submission<'_>,
    host: &Host,
    desk: &dyn JobDesk,
    locker: &dyn Locker,
    events: &dyn JobEvents,
) -> Result<Started> {
    let Submission {
        job,
        details,
        targets,
        what,
        credentials,
    } = submission;
    let key = job.key;
    end_cut_off_starts(host, desk, events);
    // a repeated request gets its job first: that job may be the one that holds the locks (JR5)
    if let Some(id) = desk.existing(details)? {
        return Ok(existing(id, host, desk, events));
    }
    check_locks(targets, what, job.source, locker)?;
    let id = match desk.claim(job, details)? {
        Claimed::New(id) => id,
        Claimed::Existing(id) => return Ok(existing(id, host, desk, events)),
    };
    // ADR 0005 rule 9: after the record write; an event that cannot be written changes nothing of the start
    sent(events, &JobEvent::queued(&id));
    let problems = match launch(&id, job.description, credentials, host, desk) {
        Ok(problems) => problems,
        Err(error) => {
            // The error of the start is the one to report, as `save_details_or_end` does. A record that could not be ended stays
            // queued, and no unit runs it: no event then.
            if desk.end_unstarted(&id, &error).is_ok() {
                sent(events, &JobEvent::unstarted(&id, Some(key)));
            }
            return Err(error);
        }
    };
    Ok(Started::New { job: id, problems })
}

/// Sends `event`; one that cannot be written is left out, as the shell's `event_emit ... || true`.
fn sent(events: &dyn JobEvents, event: &JobEvent) {
    if events.send(event).is_err() {
        // best effort (ADR 0005 rule 9): the record is right, the web interface follows its counter
    }
}

/// The job this request id started already (JR5). A job whose start was cut off between its claim and its unit, long enough ago and
/// with no unit running, ends `failed` first, so that the same request id names a job that says "start it again" (step 8).
fn existing(id: String, host: &Host, desk: &dyn JobDesk, events: &dyn JobEvents) -> Started {
    end_cut_off(&id, host, desk, events);
    Started::Existing { job: id }
}

/// Ends the job `id` when its start was cut off, with its event; nothing of it stops the caller. A record that could not be ended
/// stays queued, and the next start or reconcile looks at it again.
fn end_cut_off(id: &str, host: &Host, desk: &dyn JobDesk, events: &dyn JobEvents) {
    if matches!(desk.end_if_cut_off(id, unit_alive(id, host)), Ok(true)) {
        // the key is in the details, which are not read here
        sent(events, &JobEvent::unstarted(id, None));
    }
}

/// Whether the unit of the job `id` may run: a name that cannot be made or a read that fails counts as a live unit, so that a job
/// that might run is never ended.
fn unit_alive(id: &str, host: &Host) -> bool {
    UnitName::for_job(id)
        .ok()
        .is_none_or(|unit| host.systemd().unit_activity(unit.as_str()).unwrap_or(true))
}

/// Ends every job whose start was cut off long enough ago and whose unit does not run (step 8), also one that no retry finds.
/// Nothing of it stops this start.
fn end_cut_off_starts(host: &Host, desk: &dyn JobDesk, events: &dyn JobEvents) {
    let Ok(overdue) = desk.overdue_starts() else {
        // a store that cannot be read: the claim of this start says so
        return;
    };
    for id in overdue {
        end_cut_off(&id, host, desk, events);
    }
}

/// Takes the locks of the targets that change and gives them back at once (N3), unless a timer started the job.
fn check_locks(targets: &[Target], what: &str, source: &str, locker: &dyn Locker) -> Result<()> {
    if source == "timer" {
        return Ok(());
    }
    let label = Label {
        unit: None,
        job: None,
        what: what.to_string(),
    };
    locker.take(&lock_set(targets), &label, Wait::No).map(drop)
}

/// `Refused` unless the names of `credentials` are those of `C::CREDENTIALS`, each once; the passwords are not looked at.
fn check_credentials<C: Change>(credentials: &[(CredentialName, &Secret)]) -> Result<()> {
    let operation = C::DECLARATION.name;
    let given = || credentials.iter().map(|(name, _)| *name);
    if let Some(missing) = C::CREDENTIALS
        .iter()
        .find(|declared| !given().any(|name| name == **declared))
    {
        return Err(Error::refused(format!(
            "{operation} needs the password {missing}"
        )));
    }
    if let Some(extra) = given().find(|name| !C::CREDENTIALS.contains(name)) {
        return Err(Error::refused(format!(
            "{operation} takes no password {extra}"
        )));
    }
    let twice = given()
        .enumerate()
        .find(|(index, name)| given().take(*index).any(|earlier| earlier == *name));
    if let Some((_, repeated)) = twice {
        return Err(Error::refused(format!(
            "{operation} takes the password {repeated} once"
        )));
    }
    Ok(())
}

/// Names the unit after the job, writes that name into the record and asks systemd for the unit; returns a line for each staged
/// password file that could not be removed.
fn launch(
    id: &str,
    description: &str,
    credentials: &[(CredentialName, &Secret)],
    host: &Host,
    desk: &dyn JobDesk,
) -> Result<Vec<String>> {
    let name = UnitName::for_job(id)?;
    desk.set_unit(id, &name)?;
    let args = ["job", "run", id];
    let given: Vec<UnitCredential<'_>> = credentials
        .iter()
        .map(|(credential, secret)| UnitCredential {
            name: credential.as_str(),
            secret,
        })
        .collect();
    let unit = JobUnit::new(&name, description, &args)?.with_credentials(&given)?;
    let report = host
        .systemd()
        .start_job_unit(&unit)
        .map_err(|error| Error::failed("the job could not be started").because(error))?;
    Ok(report
        .leftover
        .iter()
        .map(|path| format!("the password file {} could not be removed", path.display()))
        .collect())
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
        targets: C::targets(input).iter().map(target_of).collect(),
        request_id,
        long: C::CHANGE.push_on_success,
        destructive: C::CHANGE.danger == Danger::Destructive,
        after_interrupt: note_of(C::CHANGE.after_interrupt),
        extra: serde_json::Map::new(),
    })
}

pub(crate) fn target_of(target: &Target) -> DetailTarget {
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
