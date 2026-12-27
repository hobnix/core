//! The start of a package's change as a core job (ADR 0045 O9).

use super::super::requester;
use super::super::{Plan, Requester, Target};
use super::{CALLER_KEY, Packaged};
use crate::jobs::{AfterInterruptNote, DETAILS_VERSION, Details, NewJob, RequestId};
use crate::runner::{JobDesk, JobEvents, Locker, Origin, Started, Submission, submit, target_of};
use crate::system::Host;
use crate::{Error, Result};
use serde_json::{Map, Value};
use std::fmt;

/// What a start of a package's change needs beside the request.
pub struct StartWith<'a> {
    /// The request, its source and who asked.
    pub origin: Origin<'a>,
    /// What the person typed to confirm.
    pub typed: Option<&'a str>,
    /// The job store.
    pub desk: &'a dyn JobDesk,
    /// The locks.
    pub locker: &'a dyn Locker,
    /// The event log.
    pub events: &'a dyn JobEvents,
}

impl fmt::Debug for StartWith<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartWith").finish_non_exhaustive()
    }
}

impl Packaged {
    /// As [`Packaged::plan`], then starts the change as a core job (O9). A destructive change starts only when `with.typed` is
    /// the plan's `confirm` (OP8).
    ///
    /// # Errors
    ///
    /// As [`Packaged::plan`]; `Refused` for a missing or wrong `typed`; otherwise as a start of a core change.
    pub fn start(
        &self,
        requester: &Requester,
        input: &Value,
        host: &Host,
        with: StartWith<'_>,
    ) -> Result<Started> {
        let plan = self.plan(requester, input, host)?;
        if let Some(confirm) = &plan.confirm
            && self.is_destructive()
            && with.typed != Some(confirm.as_str())
        {
            return Err(Error::refused(format!(
                "{}: type {confirm} to start it",
                self.name()
            )));
        }
        let input = self.checked(input)?;
        let targets = self.targets(&input)?;
        let origin = with.origin;
        let details = self.details(&input, &plan, &targets, requester, origin.request)?;
        let slug = self.name().replace(' ', "-");
        let description = plan
            .steps
            .first()
            .map_or(self.declared.summary.as_str(), String::as_str);
        let submission = Submission {
            job: NewJob {
                slug: &slug,
                description,
                unit: "-",
                source: origin.source,
                initiator: origin.initiator,
                key: self.name(),
                ..NewJob::default()
            },
            details: &details,
            targets,
            what: self.name(),
            credentials: &[],
        };
        submit(&submission, host, with.desk, with.locker, with.events)
    }

    fn details(
        &self,
        input: &Map<String, Value>,
        plan: &Plan<Value>,
        targets: &[Target],
        requester: &Requester,
        request_id: Option<RequestId>,
    ) -> Result<Details> {
        let name = self.name();
        let plan = serde_json::to_value(plan).map_err(|error| {
            Error::failed(format!("{name}: the job details cannot be written")).because(error)
        })?;
        let after = self.declared.after_interrupt.as_ref();
        let how = after
            .and_then(|value| value.get("inspect_first"))
            .and_then(|value| value.as_str());
        let word = if how.is_some() || self.is_destructive() {
            "inspect-first"
        } else {
            "safe-to-repeat"
        };
        let mut extra = Map::new();
        let caller = requester::caller_word(requester);
        extra.insert(CALLER_KEY.to_string(), Value::from(caller));
        Ok(Details {
            version: DETAILS_VERSION,
            operation: name.to_string(),
            input: Value::Object(input.clone()),
            plan,
            targets: targets.iter().map(target_of).collect(),
            request_id,
            long: self.declared.push_on_success == Some(true),
            destructive: self.is_destructive(),
            after_interrupt: AfterInterruptNote {
                word: word.to_string(),
                how: how.map(str::to_string),
                extra: Map::new(),
            },
            extra,
        })
    }
}
