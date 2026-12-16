//! Fakes of the job store and the signals, and changes that only the runner's tests need. The book and the signals write into one
//! log, so that a test sees their order.

use super::{JobBook, Outcome, Signals};
use crate::locks::Wait;
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, CredentialName, Danger,
    Declaration, Field, JobContext, NoInput, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::Host;
use crate::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

/// The book writes and signals, in order.
pub(super) type Log = Arc<Mutex<Vec<String>>>;

fn write(log: &Log, line: String) {
    log.lock().expect("the log").push(line);
}

/// The lines of the log so far.
pub(super) fn lines(log: &Log) -> Vec<String> {
    log.lock().expect("the log").clone()
}

/// A job store with one job in it.
#[derive(Debug, Default)]
pub(super) struct FakeBook {
    pub(super) log: Log,
    pub(super) queued: Cell<bool>,
    /// A cancel request is there once this many steps were written.
    pub(super) cancel_after_steps: Option<u32>,
    pub(super) failing_writes: bool,
    pub(super) failing_cancel_read: bool,
}

impl FakeBook {
    /// A book whose job is queued.
    pub(super) fn queued(log: &Log) -> FakeBook {
        FakeBook {
            log: Arc::clone(log),
            queued: Cell::new(true),
            ..FakeBook::default()
        }
    }

    fn steps_written(&self) -> usize {
        lines(&self.log)
            .iter()
            .filter(|line| line.starts_with("step "))
            .count()
    }
}

impl JobBook for FakeBook {
    fn begin(&self, job: &str) -> Result<()> {
        if !self.queued.get() {
            return Err(Error::refused(format!("job {job} is not queued")));
        }
        self.queued.set(false);
        write(&self.log, "begin".to_string());
        Ok(())
    }

    fn step(
        &self,
        _job: &str,
        number: u32,
        of: u32,
        cancel: CancelClass,
        text: &str,
    ) -> Result<()> {
        if self.failing_writes {
            return Err(Error::failed(format!("step {number} not written")));
        }
        let class = cancel.word();
        write(&self.log, format!("step {number}/{of} {class} {text}"));
        Ok(())
    }

    fn cancel_requested(&self, _job: &str) -> Result<bool> {
        if self.failing_cancel_read {
            return Err(Error::failed("the cancel request could not be read"));
        }
        Ok(self
            .cancel_after_steps
            .is_some_and(|steps| self.steps_written() >= usize::try_from(steps).expect("a count")))
    }

    /// The state as the store's `finish` leaves it: exit 1 with a stop request ends `cancelled`.
    fn end(&self, job: &str, outcome: &Outcome) -> Result<String> {
        if self.failing_writes {
            return Err(Error::failed("the end not written"));
        }
        let (word, state) = match outcome {
            Outcome::Done => ("done", "ok"),
            Outcome::Failed(_) => ("failed", "failed"),
            Outcome::Cancelled => ("cancelled", "cancelled"),
            Outcome::Refused(_) => ("refused", "failed"),
            Outcome::Skipped(_) => ("skipped", "skipped"),
        };
        write(&self.log, format!("end {word}"));
        let requested = state == "failed" && self.cancel_requested(job).unwrap_or(false);
        Ok(if requested { "cancelled" } else { state }.to_string())
    }
}

/// Signals that are written into the log, or fail.
#[derive(Debug, Default)]
pub(super) struct FakeSignals {
    pub(super) log: Log,
    pub(super) failing: bool,
}

impl Signals for FakeSignals {
    fn refresh(&self, resources: &[Resource]) -> Result<()> {
        if self.failing {
            return Err(Error::failed("the signal was not sent"));
        }
        let names: Vec<String> = resources.iter().map(ToString::to_string).collect();
        write(&self.log, format!("refresh {}", names.join(" ")));
        Ok(())
    }

    fn pushed_done(&self, description: &str) -> Result<()> {
        if self.failing {
            return Err(Error::failed("the signal was not sent"));
        }
        write(&self.log, format!("push {description}"));
        Ok(())
    }
}

/// What the scripted change does, in order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) enum Action {
    /// A step of the declared class, `at-safe-point`.
    Step(String),
    /// A step of class `now`.
    StepNow(String),
    /// A step of class `never`.
    StepNever(String),
    SafePoint,
    /// A safe point whose stop the change does not pass on: then only the runner's flag knows of the cancel.
    SafePointIgnored,
    /// Writes an event of this kind: a recorded change call.
    Emit(String),
    Fail,
}

impl Action {
    /// The text and class of a step; None for every other action.
    fn as_step(&self) -> Option<(&str, Option<CancelClass>)> {
        match self {
            Action::Step(text) => Some((text, None)),
            Action::StepNow(text) => Some((text, Some(CancelClass::Now))),
            Action::StepNever(text) => Some((text, Some(CancelClass::Never))),
            Action::SafePoint | Action::SafePointIgnored | Action::Emit(_) | Action::Fail => None,
        }
    }
}

const fn declaration(name: &'static str) -> Declaration {
    Declaration {
        name,
        summary: "A change for tests",
        role: Role::Admin,
        callers: &[Caller::Cli],
    }
}

const CHANGE: ChangeDeclaration = ChangeDeclaration {
    run: RunMode::Job,
    danger: Danger::Normal,
    cancel: CancelClass::AtSafePoint,
    push_on_success: false,
    time_rule: TimeRule::Limit { seconds: 60 },
    after_interrupt: AfterInterrupt::SafeToRepeat,
};

fn instances(access: Access) -> Target {
    Target {
        resource: Resource::Instances,
        access,
    }
}

fn targets() -> Vec<Target> {
    vec![
        instances(Access::Changes),
        instances(Access::Changes),
        instances(Access::Reads),
    ]
}

fn emit(host: &Host, kind: &str) -> Result<()> {
    host.scripts()
        .emit_event(kind, "-", "-", Some("info"), Some("{}"))
        .map_err(Error::from)
}

/// A change that does what its input says; its fact is whether `hs-test` is active.
pub(super) struct ScriptedChange;

impl Change for ScriptedChange {
    type Input = Vec<Action>;
    type Facts = bool;
    const DECLARATION: Declaration = declaration("test scripted change");
    const CHANGE: ChangeDeclaration = CHANGE;
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &Vec<Action>) -> Vec<Target> {
        targets()
    }

    fn plan(input: &Vec<Action>, host: &Host) -> Result<Plan<bool>> {
        let steps = input
            .iter()
            .filter_map(Action::as_step)
            .map(|(text, _)| text.to_string())
            .collect();
        Ok(Plan {
            steps,
            notes: Vec::new(),
            confirm: None,
            facts: host.systemd().is_unit_active("hs-test"),
        })
    }

    fn apply(input: &Vec<Action>, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        for action in input {
            if let Some((text, cancel)) = action.as_step() {
                job.step(text, cancel)?;
                continue;
            }
            match action {
                Action::Step(_) | Action::StepNow(_) | Action::StepNever(_) => {}
                Action::SafePoint => job.safe_point()?,
                Action::SafePointIgnored => job.safe_point().unwrap_or_default(),
                Action::Emit(kind) => emit(host, kind)?,
                Action::Fail => return Err(Error::failed("told to fail")),
            }
        }
        Ok(())
    }
}

/// A change whose plan cannot read the system.
pub(super) struct FailingPlanChange;

impl Change for FailingPlanChange {
    type Input = NoInput;
    type Facts = bool;
    const DECLARATION: Declaration = declaration("test failing plan");
    const CHANGE: ChangeDeclaration = CHANGE;
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        targets()
    }

    fn plan(_input: &NoInput, _host: &Host) -> Result<Plan<bool>> {
        Err(Error::failed("no read"))
    }

    fn apply(_input: &NoInput, _job: &mut dyn JobContext, host: &Host) -> Result<()> {
        emit(host, "never")
    }
}

/// A change that only reads its targets, so that its job sends no signal.
pub(super) struct ReadingChange;

impl Change for ReadingChange {
    type Input = NoInput;
    type Facts = bool;
    const DECLARATION: Declaration = declaration("test reading change");
    const CHANGE: ChangeDeclaration = CHANGE;
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        vec![instances(Access::Reads)]
    }

    fn plan(_input: &NoInput, _host: &Host) -> Result<Plan<bool>> {
        Ok(Plan {
            steps: Vec::new(),
            notes: Vec::new(),
            confirm: None,
            facts: true,
        })
    }

    fn apply(_input: &NoInput, _job: &mut dyn JobContext, _host: &Host) -> Result<()> {
        Ok(())
    }
}

/// The password of [`PasswordChange`].
pub(super) const PASSWORD: CredentialName = CredentialName("pw");
/// The value the tests give it.
pub(super) const PASSWORD_VALUE: &str = "hunter2-test-password";

/// A change that needs the password `pw`: it asks for it before its first step, then for one it did not declare, and writes an
/// event that says whether each answer was right (never the value).
pub(super) struct PasswordChange;

impl Change for PasswordChange {
    type Input = NoInput;
    type Facts = bool;
    const DECLARATION: Declaration = declaration("test password change");
    const CHANGE: ChangeDeclaration = CHANGE;
    const FIELDS: &'static [Field] = &[];
    const CREDENTIALS: &'static [CredentialName] = &[PASSWORD];

    fn targets(_input: &NoInput) -> Vec<Target> {
        vec![instances(Access::Changes)]
    }

    fn plan(_input: &NoInput, _host: &Host) -> Result<Plan<bool>> {
        Ok(Plan {
            steps: vec!["Use the password".to_string()],
            notes: Vec::new(),
            confirm: None,
            facts: true,
        })
    }

    fn apply(_input: &NoInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let password = job.credential(PASSWORD)?;
        job.step("Use the password", None)?;
        let other = job.credential(CredentialName("other"));
        emit(
            host,
            if matches!(other, Err(Error::Refused(_))) {
                "other-refused"
            } else {
                "other-given"
            },
        )?;
        emit(
            host,
            if password.expose() == PASSWORD_VALUE {
                "password-right"
            } else {
                "password-wrong"
            },
        )
    }
}

/// Runs the job `job-1` of `C`, which gets no password and finds its locks free.
pub(super) fn run<C: Change>(
    input: &C::Input,
    plan: &Plan<C::Facts>,
    host: &Host,
    book: &dyn JobBook,
    signals: &dyn Signals,
) -> Result<super::Ended> {
    let free = super::fake_locker::FakeLocker::default();
    super::fake_locker::run_with::<C>(input, plan, host, (book, signals), &free, Wait::No)
}

/// A fake host whose systemd has `hs-test` active or not, and its recorded change calls.
pub(super) fn host(active: bool) -> (Host, Changes) {
    let scripts = FakeScripts::default();
    let changes = scripts.changes.clone();
    let units = if active { vec!["hs-test"] } else { Vec::new() };
    let host = Host::with(
        Box::new(FakeSystemd {
            active: units,
            ..FakeSystemd::default()
        }),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    );
    (host, changes)
}
