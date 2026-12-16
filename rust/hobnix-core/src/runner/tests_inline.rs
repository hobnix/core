//! A quick change that runs inline (ADR 0046 C5): the plan, the locks, the facts read again and the apply of a job, in the process of the
//! caller, and no job.

use super::fake::{Action, ScriptedChange, host, lines};
use super::fake_desk::{FakeDesk, fake_host};
use super::fake_events::NoEvents;
use super::fake_locker::FakeLocker;
use super::tests_start::origin;
use super::*;
use crate::locks::{self, ConfigFile, InstanceName, LockKey};
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::error::Error as _;

thread_local! {
    /// How often `apply` ran, and how often `plan` did, in the test of this thread.
    static APPLIED: Cell<u32> = const { Cell::new(0) };
    static PLANS: Cell<u32> = const { Cell::new(0) };
}

/// What the quick change should do.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    /// The facts differ at each plan.
    drift: bool,
    /// `apply` fails.
    fail: bool,
    /// It names an instance as its target, which an inline change may not change.
    instance: bool,
}

/// An inline change of `machine.toml`.
struct QuickFile;

impl Change for QuickFile {
    type Input = Input;
    type Facts = u32;
    const DECLARATION: Declaration = Declaration {
        name: "test quick change",
        summary: "A quick change",
        role: Role::Admin,
        callers: &[Caller::Cli],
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

    fn targets(input: &Input) -> Vec<Target> {
        let resource = if input.instance {
            Resource::Instance(InstanceName::try_from("web".to_string()).expect("a name"))
        } else {
            Resource::Config(ConfigFile::MachineToml)
        };
        vec![Target {
            resource,
            access: Access::Changes,
        }]
    }

    fn plan(input: &Input, _host: &Host) -> Result<Plan<u32>> {
        let plans = PLANS.get() + 1;
        PLANS.set(plans);
        Ok(Plan {
            steps: vec!["write the file".to_string()],
            notes: Vec::new(),
            confirm: None,
            facts: if input.drift { plans } else { 0 },
        })
    }

    fn apply(input: &Input, job: &mut dyn JobContext, _host: &Host) -> Result<()> {
        job.step("write the file", None)?;
        APPLIED.set(APPLIED.get() + 1);
        if input.fail {
            return Err(Error::failed("the file cannot be written"));
        }
        Ok(())
    }
}

fn reset() {
    APPLIED.set(0);
    PLANS.set(0);
}

fn run(input: &Input, locker: &FakeLocker) -> Result<()> {
    reset();
    run_inline::<QuickFile>(input, &host(true).0, locker)
}

#[test]
fn an_inline_change_plans_takes_the_lock_plans_again_and_applies_without_a_job() {
    let locker = FakeLocker::default();
    run(&Input::default(), &locker).expect("done");
    assert_eq!((PLANS.get(), APPLIED.get()), (2, 1));
    assert_eq!(
        lines(&locker.log),
        ["lock config/machine.toml", "unlock config/machine.toml"]
    );
}

#[test]
fn a_lock_that_is_taken_refuses_the_change_before_anything_is_written() {
    let locker = FakeLocker {
        busy: vec![LockKey::Config(ConfigFile::MachineToml)],
        ..FakeLocker::default()
    };
    let error = run(&Input::default(), &locker).expect_err("busy");
    assert!(matches!(error, Error::Refused(_)));
    assert!(
        error
            .source()
            .is_some_and(<dyn std::error::Error + 'static>::is::<locks::Busy>)
    );
    assert_eq!(APPLIED.get(), 0);
    assert!(
        error.message().contains("machine.toml is being changed"),
        "{}",
        error.message()
    );
}

#[test]
fn facts_that_changed_between_the_plan_and_the_lock_refuse_the_change_and_free_the_lock() {
    let locker = FakeLocker::default();
    let input = Input {
        drift: true,
        ..Input::default()
    };
    let error = run(&input, &locker).expect_err("the facts changed");
    assert!(matches!(error, Error::Refused(_)));
    assert!(
        error
            .message()
            .contains("the system changed since the plan")
    );
    assert_eq!(APPLIED.get(), 0);
    assert_eq!(lines(&locker.log).len(), 2);
}

#[test]
fn what_apply_reports_comes_back_and_the_lock_is_given_back() {
    let locker = FakeLocker::default();
    let input = Input {
        fail: true,
        ..Input::default()
    };
    let error = run(&input, &locker).expect_err("failed");
    assert!(matches!(error, Error::Failed(_)));
    assert_eq!(
        lines(&locker.log).last().map(String::as_str),
        Some("unlock config/machine.toml")
    );
}

#[test]
fn an_inline_change_may_only_change_files_of_settings_and_a_job_may_not_run_inline() {
    let locker = FakeLocker::default();
    let input = Input {
        instance: true,
        ..Input::default()
    };
    let error = run(&input, &locker).expect_err("an instance");
    assert!(matches!(error, Error::Failed(_)));
    assert!(lines(&locker.log).is_empty());
    assert_eq!(PLANS.get(), 0);
    let job = run_inline::<ScriptedChange>(&Vec::<Action>::new(), &host(true).0, &locker);
    assert!(matches!(job, Err(Error::Failed(_))));
}

#[test]
fn an_inline_change_is_not_started_as_a_job() {
    reset();
    let (host, units, _scripts) = fake_host(None);
    let desk = FakeDesk::default();
    let locker = FakeLocker::default();
    let started = start_change::<QuickFile>(
        &Input::default(),
        origin("cli", "alice"),
        &[],
        &host,
        &desk,
        &locker,
        &NoEvents,
    );
    assert!(matches!(started, Err(Error::Refused(_))));
    assert!(units.calls().is_empty());
    assert!(desk.calls.borrow().is_empty());
    assert_eq!(PLANS.get(), 0);
}
