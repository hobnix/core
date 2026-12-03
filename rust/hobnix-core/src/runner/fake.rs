//! Fakes of the job store and the signals, and changes that only the runner's tests need. The book and the signals write into one
//! log, so that a test sees their order.

use super::{JobBook, Outcome, Signals};
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, JobContext, NoInput, Plan, Resource, Role, Target, TimeRule,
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

    fn step(&self, _job: &str, number: u32, of: u32, text: &str) -> Result<()> {
        if self.failing_writes {
            return Err(Error::failed(format!("step {number} not written")));
        }
        write(&self.log, format!("step {number}/{of} {text}"));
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

    fn end(&self, _job: &str, outcome: &Outcome) -> Result<()> {
        if self.failing_writes {
            return Err(Error::failed("the end not written"));
        }
        let word = match outcome {
            Outcome::Done => "done",
            Outcome::Failed(_) => "failed",
            Outcome::Cancelled => "cancelled",
            Outcome::Refused(_) => "refused",
        };
        write(&self.log, format!("end {word}"));
        Ok(())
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
}

/// What the scripted change does, in order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) enum Action {
    /// The class is not written: `CancelClass` has no serde form, and the tests never write an input.
    Step(String, #[serde(skip)] Option<CancelClass>),
    SafePoint,
    /// Writes an event of this kind: a recorded change call.
    Emit(String),
    Fail,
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
        .emit_event(kind, "-", "info", "{}")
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
            .filter_map(|action| {
                if let Action::Step(text, _) = action {
                    Some(text.clone())
                } else {
                    None
                }
            })
            .collect();
        Ok(Plan {
            steps,
            confirm: None,
            facts: host.systemd().is_unit_active("hs-test"),
        })
    }

    fn apply(input: &Vec<Action>, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        for action in input {
            match action {
                Action::Step(text, cancel) => job.step(text, *cancel)?,
                Action::SafePoint => job.safe_point()?,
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
            confirm: None,
            facts: true,
        })
    }

    fn apply(_input: &NoInput, _job: &mut dyn JobContext, _host: &Host) -> Result<()> {
        Ok(())
    }
}

/// A fake host whose systemd has `hs-test` active or not, and its recorded change calls.
pub(super) fn host(active: bool) -> (Host, Changes) {
    let scripts = FakeScripts::default();
    let changes = scripts.changes.clone();
    let units = if active { vec!["hs-test"] } else { Vec::new() };
    let host = Host::with(
        Box::new(FakeSystemd { active: units }),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    );
    (host, changes)
}
