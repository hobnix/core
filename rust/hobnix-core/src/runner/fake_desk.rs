//! A fake job desk and host for the tests of a start.

use super::JobDesk;
use crate::jobs::{Claimed, Details, NewJob};
use crate::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd};
use crate::system::{Host, SystemErrorKind, UnitName};
use crate::{Error, Result};
use std::cell::RefCell;

pub(super) const JOB: &str = "20261203-120000-test-abcd";

/// A job desk that claims the job `JOB`, new or already there, and keeps its calls and the details it was given.
#[derive(Default)]
pub(super) struct FakeDesk {
    pub(super) existing: bool,
    /// What `end_if_cut_off` answers when the unit is not alive: whether the job's start was cut off.
    pub(super) cut_off: bool,
    /// What `overdue_starts` answers.
    pub(super) overdue: Vec<String>,
    pub(super) calls: RefCell<Vec<String>>,
    pub(super) details: RefCell<Option<Details>>,
}

impl JobDesk for FakeDesk {
    fn existing(&self, details: &Details) -> Result<Option<String>> {
        self.calls.borrow_mut().push("existing".to_string());
        let found = self.existing && details.request_id.is_some();
        Ok(found.then(|| JOB.to_string()))
    }

    fn claim(&self, job: &NewJob<'_>, details: &Details) -> Result<Claimed> {
        self.calls.borrow_mut().push(format!(
            "claim {} {} {} {}",
            job.slug, job.unit, job.source, job.description
        ));
        *self.details.borrow_mut() = Some(details.clone());
        Ok(if self.existing {
            Claimed::Existing(JOB.to_string())
        } else {
            Claimed::New(JOB.to_string())
        })
    }

    fn set_unit(&self, job: &str, unit: &UnitName) -> Result<()> {
        self.calls
            .borrow_mut()
            .push(format!("set_unit {job} {}", unit.as_str()));
        Ok(())
    }

    fn end_unstarted(&self, job: &str, error: &Error) -> Result<()> {
        self.calls
            .borrow_mut()
            .push(format!("end_unstarted {job} {error}"));
        Ok(())
    }

    fn end_if_cut_off(&self, job: &str, unit_alive: bool) -> Result<bool> {
        self.calls
            .borrow_mut()
            .push(format!("end_if_cut_off {job} {unit_alive}"));
        Ok(self.cut_off && !unit_alive)
    }

    /// Recorded only when there are some, so that the calls of an ordinary start stay as they were.
    fn overdue_starts(&self) -> Result<Vec<String>> {
        if !self.overdue.is_empty() {
            self.calls.borrow_mut().push("overdue_starts".to_string());
        }
        Ok(self.overdue.clone())
    }
}

/// A host where the units `active` are active, with the change calls of its systemd and of its scripts.
pub(super) fn fake_host_with(
    active: Vec<&'static str>,
    start_failure: Option<SystemErrorKind>,
) -> (Host, Changes, Changes) {
    let systemd = FakeSystemd {
        active,
        start_failure,
        ..FakeSystemd::default()
    };
    let units = systemd.changes.clone();
    let scripts = FakeScripts::default();
    let script_calls = scripts.changes.clone();
    let host = Host::with(
        Box::new(systemd),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    );
    (host, units, script_calls)
}

/// A host where `hs-test` is active, with the change calls of its systemd and of its scripts.
pub(super) fn fake_host(start_failure: Option<SystemErrorKind>) -> (Host, Changes, Changes) {
    fake_host_with(vec!["hs-test"], start_failure)
}
