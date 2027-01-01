//! The changes a package declares as `[[operation]]` (ADR 0045 O6 to O9, #1126): the core checks the requester and the input, asks
//! the package's program for the plan, and runs the change as a job of the one job runner. The program only plans and applies; it
//! decides nothing about who may call it. A read of a package is not started here.

mod input;
mod start;

pub use start::StartWith;

use super::listed::{ListedKind, ListedOrigin, PackageOperation, list};
use super::requester::{self, Rule};
use super::{Caller, CancelClass, JobContext, Plan, Requester, Role, Target};
use crate::jobs::Details;
use crate::runner::{Context, Credentials, Ended, JobBook, Locking, Outcome, Task, Tell, drive};
use crate::system::{Host, ProgramAnswer, ProgramCall};
use crate::{Error, Result};
use serde_json::{Map, Value};

/// The time a plan program may take.
const PLAN_LIMIT_S: u64 = 60;
/// The key of the details that keeps who started the job, for the request of the program.
const CALLER_KEY: &str = "caller";

/// One declared operation of an installed package that is on.
#[derive(Debug, Clone)]
pub struct Packaged {
    package: String,
    folder: String,
    declared: PackageOperation,
}

/// The declared operation called `name`; None when no package that is on declares one.
///
/// # Errors
///
/// What reading the packages reports.
pub fn find(host: &Host, name: &str) -> Result<Option<Packaged>> {
    let found = list(host)?.into_iter().find(|entry| entry.name == name);
    Ok(found.and_then(|entry| {
        let ListedOrigin::Package { package, .. } = entry.origin else {
            return None;
        };
        Some(Packaged {
            package,
            folder: entry.folder?,
            declared: entry.declared?,
        })
    }))
}

/// The declared changes of the packages that are on, in the order of the list.
///
/// # Errors
///
/// What reading the packages reports.
pub fn changes(host: &Host) -> Result<Vec<Packaged>> {
    let names: Vec<String> = list(host)?
        .into_iter()
        .filter(|entry| entry.kind == ListedKind::Change && entry.declared.is_some())
        .map(|entry| entry.name)
        .collect();
    let mut found = Vec::new();
    for name in names {
        found.extend(find(host, &name)?);
    }
    Ok(found)
}

/// The class a declared change names for its steps (JR18); None when there is no such change or its word is not one.
pub(crate) fn declared_cancel(host: &Host, operation: &str) -> Option<CancelClass> {
    let found = find(host, operation).ok()??;
    cancel_of(&found.declared).ok()
}

fn cancel_of(declared: &PackageOperation) -> Result<CancelClass> {
    match declared.cancel.as_deref() {
        Some("now") => Ok(CancelClass::Now),
        Some("at-safe-point") => Ok(CancelClass::AtSafePoint),
        Some("never") => Ok(CancelClass::Never),
        _ => Err(not_valid(&declared.name, "cancel")),
    }
}

fn not_valid(operation: &str, part: &str) -> Error {
    Error::refused(format!(
        "{operation}: {part} of its declaration is not valid; see `hs pkg validate`"
    ))
}

impl Packaged {
    /// The operation's name.
    pub fn name(&self) -> &str {
        &self.declared.name
    }

    /// The one English line about it.
    pub fn summary(&self) -> &str {
        &self.declared.summary
    }

    /// ADR 0045 O7: a change of a target is destructive, whatever the manifest says.
    pub fn is_destructive(&self) -> bool {
        !self.declared.targets.is_empty() || self.declared.danger.as_deref() == Some("destructive")
    }

    /// The least role: the declared one, or the one the change of an instance needs when that is higher (O6).
    pub fn role(&self) -> Role {
        let declared = match self.declared.role.as_deref() {
            Some("viewer") => Role::Viewer,
            Some("app-manager") => Role::AppManager,
            _ => Role::Admin,
        };
        if self.declared.targets.is_empty() {
            declared
        } else {
            declared.max(Role::AppManager)
        }
    }

    fn check(&self, requester: &Requester) -> Result<()> {
        if self.declared.kind != ListedKind::Change {
            return Err(Error::refused(format!(
                "{}: only a change of a package can be started",
                self.name()
            )));
        }
        let callers: Vec<Caller> = self
            .declared
            .callers
            .iter()
            .filter_map(|word| match word.as_str() {
                "cli" => Some(Caller::Cli),
                "web" => Some(Caller::Web),
                "timer" => Some(Caller::Timer),
                _ => None,
            })
            .collect();
        let rule = Rule {
            name: self.name(),
            package: Some(&self.package),
            role: self.role(),
            callers: &callers,
        };
        requester::check_rule(requester, &rule)
    }

    fn call(
        &self,
        program: &str,
        input: &Map<String, Value>,
        caller: &str,
        (limit_s, is_quiet_limit): (u64, bool),
        host: &Host,
    ) -> Result<ProgramAnswer> {
        let path = format!("{}/{program}", self.folder);
        let words: Vec<&str> = self.name().split(' ').skip(1).collect();
        let input = Value::Object(input.clone()).to_string();
        host.scripts().package_program(&ProgramCall {
            program: &path,
            words: &words,
            input: &input,
            caller,
            confine: self.declared.confine.then_some(self.package.as_str()),
            limit_s,
            is_quiet_limit,
        })
    }

    /// Asks the plan program (O7) and checks what it says; changes nothing.
    fn planned(
        &self,
        input: &Map<String, Value>,
        caller: &str,
        host: &Host,
    ) -> Result<Plan<Value>> {
        let name = self.name();
        let Some(plan) = &self.declared.plan else {
            return Err(not_valid(name, "plan"));
        };
        let answer = self.call(&plan.run, input, caller, (PLAN_LIMIT_S, false), host)?;
        if answer.code != "ok" {
            return Err(Error::refused(format!(
                "{name}: the plan could not be made: {}",
                answer.message
            )));
        }
        let odd = || Error::failed(format!("{name}: the plan program answered no plan"));
        let steps: Vec<String> = answer
            .data
            .get("steps")
            .and_then(Value::as_array)
            .ok_or_else(odd)?
            .iter()
            .map(|step| {
                step.as_str()
                    .filter(|step| input::is_line(step))
                    .map(str::to_string)
            })
            .collect::<Option<_>>()
            .ok_or_else(odd)?;
        let facts = answer.data.get("facts").filter(|facts| facts.is_object());
        // the text to type is the input's own, never one the program chooses
        let confirm = match plan.confirm.strip_prefix("input.") {
            Some(field) => match input.get(field).and_then(Value::as_str) {
                Some(text) => Some(text.to_string()),
                None => return Err(Error::refused(format!("{name} needs {field}"))),
            },
            None => None,
        };
        if answer.data.get("confirm").and_then(Value::as_str) != confirm.as_deref() {
            return Err(odd());
        }
        if self.is_destructive() && confirm.is_none() {
            return Err(not_valid(name, "plan.confirm"));
        }
        Ok(Plan {
            steps,
            notes: Vec::new(),
            confirm,
            facts: facts.ok_or_else(odd)?.clone(),
        })
    }

    /// Checks the requester and the input (O6) and makes the plan.
    ///
    /// # Errors
    ///
    /// `Refused` for a requester or input that may not; otherwise what the plan program reports.
    pub fn plan(&self, requester: &Requester, input: &Value, host: &Host) -> Result<Plan<Value>> {
        self.check(requester)?;
        let input = self.checked(input)?;
        self.targets(&input)?;
        self.planned(&input, requester::caller_word(requester), host)
    }

    fn time_rule(&self) -> Result<(u64, bool)> {
        let rule = self.declared.time_rule.as_ref();
        let seconds = |key: &str| {
            rule.and_then(|value| value.get(key))
                .and_then(toml::Value::as_integer)
                .and_then(|value| u64::try_from(value).ok())
        };
        seconds("limit")
            .map(|limit| (limit, false))
            .or_else(|| seconds("longest_quiet").map(|quiet| (quiet, true)))
            .ok_or_else(|| not_valid(self.name(), "time_rule"))
    }

    /// The work of the job: plan again, compare the facts (OP10), then run the program of the change.
    fn work(
        &self,
        job: &str,
        details: &Details,
        host: &Host,
        book: &dyn JobBook,
        credentials: &Credentials,
    ) -> (Outcome, Vec<Error>) {
        let class = match cancel_of(&self.declared) {
            Ok(class) => class,
            Err(error) => return (Outcome::Failed(error), Vec::new()),
        };
        let caller = details
            .extra
            .get(CALLER_KEY)
            .and_then(Value::as_str)
            .unwrap_or("cli");
        let prepared = self.checked(&details.input).and_then(|input| {
            let fresh = self.planned(&input, caller, host)?;
            Ok((input, fresh, self.time_rule()?))
        });
        let (input, fresh, rule) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => return (Outcome::Failed(error), Vec::new()),
        };
        if details.plan.get("facts") != Some(&fresh.facts) {
            let error = Error::refused(format!(
                "{}: the system changed since the plan, so nothing was changed; start it again to see the new plan",
                self.name()
            ));
            return (Outcome::Refused(error), Vec::new());
        }
        let mut context = Context::new(job, book, credentials, class, 1);
        let outcome = match context.step(&self.declared.summary, None) {
            Err(_) => Outcome::Cancelled,
            Ok(()) => match self.call(&self.declared.run, &input, caller, rule, host) {
                Ok(answer) if answer.code == "ok" => Outcome::Done,
                Ok(answer) if answer.code == "cancelled" => Outcome::Cancelled,
                Ok(answer) => Outcome::Failed(Error::failed(format!(
                    "{}: {}",
                    self.name(),
                    answer.message
                ))),
                Err(error) => Outcome::Failed(error),
            },
        };
        (outcome, context.into_problems())
    }
}

/// Runs the stored job `job` of the operation `packaged`, as `hobnix job run` does for a change of the core.
///
/// # Errors
///
/// Only when the job cannot begin.
pub(crate) fn run(
    packaged: &Packaged,
    job: &str,
    details: &Details,
    host: &Host,
    book: &dyn JobBook,
    tell: Tell<'_>,
    locking: &Locking<'_>,
) -> Result<Ended> {
    // an input that no longer gives the targets still ends the job: with no lock, and `work` says why
    let targets = match &details.input {
        Value::Object(input) => packaged.targets(input),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_) => {
            Ok(Vec::new())
        }
    };
    let task = Task {
        name: packaged.name(),
        summary: &packaged.declared.summary,
        key: Some(packaged.name().to_string()),
        targets: targets
            .as_deref()
            .map(<[Target]>::to_vec)
            .unwrap_or_default(),
        is_push_on_success: packaged.declared.push_on_success == Some(true),
    };
    let credentials = Credentials::from_directory(None, &[]);
    drive(job, &task, book, tell, locking, |_lock| match targets {
        Ok(_) => packaged.work(job, details, host, book, &credentials),
        Err(error) => (Outcome::Failed(error), Vec::new()),
    })
}

#[cfg(test)]
mod tests;
