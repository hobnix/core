//! A package's change from its start to the end of its job (ADR 0045 O9).

use super::fake::{FakeBook, FakeSignals, Log, lines};
use super::fake_desk::{FakeDesk, JOB};
use super::fake_events::NoEvents;
use super::fake_locker::FakeLocker;
use super::*;
use crate::ops::packaged::{StartWith, find};
use crate::ops::{FrontEnd, Requester, Role};
use crate::system::fake::{FakeKernel, FakePackages, FakeParts, FakeScripts, FakeSystemd};
use crate::system::{Host, PackageFile, ProgramAnswer};
use serde_json::{Value, json};
use std::sync::Mutex;

const MANIFEST: &str = r#"
name = "game"
version = "1.0.0"
[[operation]]
name = "game world restore"
summary = "Restore the world"
kind = "change"
callers = ["web"]
run = "restore.sh"
danger = "destructive"
cancel = "now"
time_rule = { longest_quiet = 600 }
after_interrupt = { inspect_first = "Look at the world" }
targets = ["instance:{ct}"]
[[operation.input]]
name = "ct"
type = "name"
help = "The instance"
required = true
[operation.plan]
run = "plan.sh"
confirm = "input.ct"
"#;

fn answer(code: &str, data: Value) -> ProgramAnswer {
    ProgramAnswer {
        code: code.to_string(),
        message: "it broke".to_string(),
        data,
    }
}

fn plan(bytes: u32) -> ProgramAnswer {
    let data = json!({"steps": ["Stop"], "confirm": "web", "facts": {"bytes": bytes}});
    answer("ok", data)
}

fn host(answers: Vec<ProgramAnswer>) -> Host {
    let manifest = PackageFile {
        path: "/state/current/game/package.toml".to_string(),
        text: MANIFEST.to_string(),
        commands: None,
    };
    let scripts = FakeScripts {
        programs: Mutex::new(answers),
        ..FakeScripts::default()
    };
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    )
    .with_packages(Box::new(FakePackages {
        manifests: vec![manifest],
        installed: Some("[package.game]\n".to_string()),
        ..FakePackages::default()
    }))
    .with_parts(Box::new(FakeParts::default()))
}

fn start(host: &Host, desk: &FakeDesk, typed: Option<&str>) -> Result<Started> {
    let operation = find(host, "game world restore")?.expect("declared");
    let locker = FakeLocker::default();
    let with = StartWith {
        origin: Origin {
            request: None,
            source: "web",
            initiator: "ada",
        },
        typed,
        desk,
        locker: &locker,
        events: &NoEvents,
    };
    let requester = Requester::person("ada", Role::Admin, FrontEnd::Web);
    operation.start(&requester, &json!({"ct": "web"}), host, with)
}

/// Starts the job and runs it as `hobnix job run` does; the lines of the record and the signals.
fn started_and_run(answers: Vec<ProgramAnswer>) -> (Ended, Vec<String>) {
    let host = host(answers);
    let desk = FakeDesk::default();
    start(&host, &desk, Some("web")).expect("started");
    let details = desk.details.borrow().clone().expect("details");
    let log = Log::default();
    let book = FakeBook::queued(&log);
    let signals = FakeSignals {
        log: Log::clone(&log),
        ..FakeSignals::default()
    };
    let locker = FakeLocker::default();
    let locking = Locking {
        locker: &locker,
        wait: Wait::No,
    };
    let tell = NoEvents::with(&signals);
    let ended = run_stored(JOB, &details, &host, &book, tell, None, locking).expect("ran");
    (ended, lines(&log))
}

#[test]
fn a_destructive_change_starts_only_with_the_typed_name() {
    for typed in [None, Some("other")] {
        let host = host(vec![plan(1)]);
        let desk = FakeDesk::default();
        assert!(start(&host, &desk, typed).is_err(), "{typed:?}");
        assert!(desk.calls.borrow().is_empty());
    }
}

#[test]
fn the_job_plans_again_runs_the_program_and_ends_done() {
    let (ended, said) = started_and_run(vec![plan(1), plan(1), answer("ok", Value::Null)]);
    assert!(
        matches!(ended.outcome, Outcome::Done),
        "{:?}",
        ended.outcome
    );
    assert!(
        said.iter().any(|line| line.contains("instance:web")),
        "{said:?}"
    );
}

#[test]
fn facts_that_changed_refuse_the_job_before_the_program_runs() {
    let (ended, _) = started_and_run(vec![plan(1), plan(2)]);
    assert!(
        matches!(ended.outcome, Outcome::Refused(_)),
        "{:?}",
        ended.outcome
    );
}

#[test]
fn a_program_that_fails_fails_the_job() {
    let answers = vec![plan(1), plan(1), answer("failed", Value::Null)];
    let (ended, _) = started_and_run(answers);
    assert!(
        matches!(ended.outcome, Outcome::Failed(_)),
        "{:?}",
        ended.outcome
    );
}
