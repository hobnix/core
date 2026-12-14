//! The job stream: the looks as a state machine, the checks that come before a stream, and a run with a fake `hs sys jobs tail`.

use super::*;
use crate::journal::Journal;
use crate::web_socket::auth::{AuthSettings, Signin};
use crate::web_socket::page::{PagePlaces, now_seconds};
use hobnix_core::api::socket::Credential;
use hobnix_core::auth::{csrf_for, session_hash};
use hobnix_core::log::Level;
use hobnix_core::system::Config;
use hobnix_core::system::fake::{FakeKernel, FakeScripts, FakeSystemd};
use serde_json::json;
use std::cell::RefCell;
use std::path::PathBuf;

fn rows(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

#[test]
fn units_and_starts_are_what_python_takes() {
    for good in ["hs-job", "hs-a@b._-9", &format!("hs-{}", "a".repeat(80))] {
        assert!(is_unit(good), "{good}");
    }
    for bad in [
        "",
        "hs-",
        "job",
        "hs-a b",
        "hs-a/b",
        &format!("hs-{}", "a".repeat(81)),
    ] {
        assert!(!is_unit(bad), "{bad}");
    }
    assert!(is_start("0") && is_start("1234567"));
    for bad in ["", "-1", "12345678", "1a", "+1"] {
        assert!(!is_start(bad), "{bad}");
    }
}

#[test]
fn the_first_look_is_always_written_and_a_job_that_ended_ends_the_stream() {
    let mut tail = Tail::new(0);
    let out = "state\trunning\nline\tone\nnext\t1\n";
    let step = tail.step(0, out);
    assert_eq!(
        step.line,
        Some(JobLine::Rows {
            rows: rows(out.trim_end())
        })
    );
    assert!(!step.finished);
    assert_eq!(tail.next(), 1);
    let done = tail.step(0, "state\tok\nexit\t0\nnext\t2\n");
    assert!(done.finished);
    assert!(matches!(done.line, Some(JobLine::Rows { .. })));
}

#[test]
fn a_look_without_news_is_silent_and_every_15th_is_a_beat() {
    let mut tail = Tail::new(0);
    let quiet = "state\trunning\nnext\t3\n";
    assert!(matches!(
        tail.step(0, quiet).line,
        Some(JobLine::Rows { .. })
    ));
    let lines: Vec<Option<JobLine>> = (0..30).map(|_| tail.step(0, quiet).line).collect();
    let beats: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| **line == Some(JobLine::Beat))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(beats, [14, 29]);
    assert!(lines.iter().filter(|line| line.is_none()).count() == 28);
    // a new line of output or a changed state is news again
    assert!(matches!(
        tail.step(0, "state\trunning\nline\tx\nnext\t4\n").line,
        Some(JobLine::Rows { .. })
    ));
    assert!(matches!(
        tail.step(0, "state\tfailed\nnext\t4\n").line,
        Some(JobLine::Rows { .. })
    ));
}

#[test]
fn a_job_that_is_not_there_ends_after_four_looks() {
    let mut tail = Tail::new(0);
    let finished: Vec<bool> = (0..4).map(|_| tail.step(1, "").finished).collect();
    assert_eq!(finished, [false, false, false, true]);
    // a state that is not given at all counts the same
    let mut other = Tail::new(0);
    let none: Vec<bool> = (0..4)
        .map(|_| other.step(0, "next\t5\n").finished)
        .collect();
    assert_eq!(none, [false, false, false, true]);
    // a row named state without a value is no state
    let mut empty = Tail::new(0);
    assert!(!empty.step(0, "state\nnext\t1\n").finished);
}

struct World {
    folder: PathBuf,
    signin: Signin,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap_or_default();
    }
}

fn world(name: &str) -> World {
    let folder = std::env::temp_dir().join(format!("hobnixd-jobs-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(
        folder.join("sys-roles.tsv"),
        "# words\trole\njobs tail\tapp-manager\n",
    )
    .unwrap();
    let now = now_seconds();
    let session = |user: &str, role: &str| json!({"user": user, "realm": "local", "role": role, "created": now, "seen": now});
    let sessions = json!({
        session_hash("anna-token"): session("anna", "admin"),
        session_hash("vera-token"): session("vera", "viewer"),
    });
    std::fs::write(folder.join("sessions.json"), sessions.to_string()).unwrap();
    let vars = |var: &str| -> Option<String> {
        let file = |leaf: &str| Some(folder.join(leaf).display().to_string());
        match var {
            "HS_WEB_SESSION_FILE" => file("sessions.json"),
            "HS_WEB_ROLES_FILE" => file("sys-roles.tsv"),
            "HS_TOKEN_FILE" => file("api-tokens.json"),
            "HS_LOCKED_MARKER" => file("locked"),
            _ => None,
        }
    };
    let page = PagePlaces::from_vars(vars, &folder);
    let signin = Signin::start(
        AuthSettings::from_vars(vars),
        page,
        Config::from_env(),
        Journal::new(Level::Error),
    )
    .expect("signin");
    World { folder, signin }
}

fn request(token: &str, unit: &str, from: &str) -> JobStreamRequest {
    JobStreamRequest {
        credential: serde_json::from_value::<Credential>(
            json!({"kind": "cookie", "token": token, "csrf": csrf_for(token)}),
        )
        .expect("credential"),
        client: "192.168.1.5".to_owned(),
        unit: unit.to_owned(),
        from: from.to_owned(),
    }
}

#[test]
fn a_stream_needs_a_session_a_unit_a_role_and_a_slot() {
    let world = world("open");
    let slots = Slots::new(1);
    let open = |token: &str, unit: &str, from: &str| {
        open_job(&slots, &world.signin, &request(token, unit, from))
    };
    assert!(matches!(
        open("nobody", "hs-job", ""),
        Err(StreamOpened::Refused {
            refusal: AuthOutcome::Refused { status: 401, .. }
        })
    ));
    assert_eq!(
        open("anna-token", "job", "").unwrap_err(),
        StreamOpened::Unknown
    );
    assert_eq!(
        open("anna-token", "hs-job", "x").unwrap_err(),
        StreamOpened::Unknown
    );
    // a viewer may not read the row `jobs tail` (it needs an app manager)
    assert!(matches!(
        open("vera-token", "hs-job", "5"),
        Err(StreamOpened::Refused {
            refusal: AuthOutcome::Refused { status: 403, .. }
        })
    ));
    let held = open("anna-token", "hs-job", "5").expect("open");
    assert_eq!(held.next, 5);
    assert_eq!(
        open("anna-token", "hs-other", "").unwrap_err(),
        StreamOpened::Full
    );
    drop(held);
    assert!(open("anna-token", "hs-job", "").is_ok());
}

fn host(scripts: FakeScripts) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    )
}

#[test]
fn a_run_writes_the_rows_and_the_end_and_gives_the_slot_back() {
    let world = world("run");
    let slots = Slots::new(1);
    let asked = request("anna-token", "hs-job", "0");
    let opened = open_job(&slots, &world.signin, &asked).expect("open");
    let scripts = FakeScripts {
        sys_reads: vec![(
            "jobs tail hs-job 0",
            0,
            "state\tok\nline\tdone\nexit\t0\nnext\t3\n",
        )],
        ..FakeScripts::default()
    };
    let written = RefCell::new(Vec::new());
    run_job(
        &opened,
        &world.signin,
        &host(scripts),
        &asked,
        Duration::ZERO,
        |line| {
            written.borrow_mut().push(line.clone());
            Ok(())
        },
    );
    assert_eq!(
        written.into_inner(),
        [
            JobLine::Rows {
                rows: rows("state\tok\nline\tdone\nexit\t0\nnext\t3")
            },
            JobLine::End
        ]
    );
    assert_eq!(slots.taken(), 1);
    drop(opened);
    assert_eq!(slots.taken(), 0);
}

#[test]
fn a_failed_write_ends_the_run_and_a_gone_session_ends_it_with_the_end() {
    let world = world("end");
    let slots = Slots::new(2);
    let asked = request("anna-token", "hs-job", "0");
    let opened = open_job(&slots, &world.signin, &asked).expect("open");
    let scripts = FakeScripts {
        sys_reads: vec![("jobs tail hs-job 0", 0, "state\trunning\nnext\t0\n")],
        ..FakeScripts::default()
    };
    let calls = RefCell::new(0);
    run_job(
        &opened,
        &world.signin,
        &host(scripts),
        &asked,
        Duration::ZERO,
        |_| {
            *calls.borrow_mut() += 1;
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        },
    );
    assert_eq!(
        *calls.borrow(),
        1,
        "no more lines after a failed write, not even the end"
    );
    let gone = request("nobody", "hs-job", "0");
    let ended = RefCell::new(Vec::new());
    run_job(
        &opened,
        &world.signin,
        &host(FakeScripts::default()),
        &gone,
        Duration::ZERO,
        |line| {
            ended.borrow_mut().push(line.clone());
            Ok(())
        },
    );
    assert_eq!(ended.into_inner(), [JobLine::End]);
}
