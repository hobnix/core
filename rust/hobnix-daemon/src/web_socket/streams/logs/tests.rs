//! The log stream: the words of each kind, the checks before a stream, and a run with a fake `hs sys ... follow`.

use super::*;
use crate::journal::Journal;
use crate::web_socket::auth::{AuthSettings, Signin};
use crate::web_socket::page::{PagePlaces, now_seconds};
use hobnix_core::api::socket::{AuthOutcome, Credential};
use hobnix_core::auth::{csrf_for, session_hash};
use hobnix_core::log::Level;
use hobnix_core::system::Config;
use hobnix_core::system::fake::{FakeKernel, FakeScripts, FakeSystemd};
use serde_json::json;
use std::cell::RefCell;
use std::path::PathBuf;

fn query(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
        .collect()
}

fn words(kind: &str, pairs: &[(&str, &str)]) -> Option<Vec<String>> {
    follow_words(kind, &query(pairs))
}

fn said(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

#[test]
fn every_kind_has_its_words_and_its_defaults() {
    assert_eq!(
        words("events", &[]),
        Some(said(&["state", "events-follow", "200"]))
    );
    assert_eq!(
        words("system", &[]),
        Some(said(&[
            "logs", "follow", "--unit", "all", "--level", "info", "--lines", "200"
        ]))
    );
    assert_eq!(
        words(
            "system",
            &[("unit", "smb"), ("level", "err"), ("lines", "50")]
        ),
        Some(said(&[
            "logs", "follow", "--unit", "smb", "--level", "err", "--lines", "50"
        ]))
    );
    assert_eq!(
        words("ct", &[("target", "web.1"), ("lines", "2000")]),
        Some(said(&["ct", "follow", "web.1", "2000"]))
    );
    assert_eq!(
        words("docker", &[("target", "my-app")]),
        Some(said(&["docker", "follow", "my-app", "200"]))
    );
}

#[test]
fn what_is_not_a_value_of_the_read_is_nothing() {
    for (kind, pairs) in [
        ("other", vec![]),
        ("ct", vec![]),
        ("ct", vec![("target", "-x")]),
        ("ct", vec![("target", "a b")]),
        ("docker", vec![("target", "Upper")]),
        ("docker", vec![("target", "a/b")]),
        ("events", vec![("lines", "0")]),
        ("events", vec![("lines", "2001")]),
        ("events", vec![("lines", "12345")]),
        ("events", vec![("lines", "1a")]),
        ("system", vec![("level", "debug")]),
        ("system", vec![("unit", "A")]),
        ("system", vec![("unit", "a_b")]),
    ] {
        assert_eq!(words(kind, &pairs), None, "{kind} {pairs:?}");
    }
    // an empty value is no value, as `parse_qs` drops it: the default counts
    assert_eq!(
        words("events", &[("lines", "")]),
        Some(said(&["state", "events-follow", "200"]))
    );
    // the first value of a name counts
    assert_eq!(
        words("events", &[("lines", "5"), ("lines", "6")]),
        Some(said(&["state", "events-follow", "5"]))
    );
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
    let folder = std::env::temp_dir().join(format!("hobnixd-logs-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(
        folder.join("sys-roles.tsv"),
        "# words\trole\nlogs follow\tadmin\nstate events-follow\tviewer\nct follow\tapp-manager\n",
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

fn request(token: &str, kind: &str, pairs: &[(&str, &str)]) -> LogStreamRequest {
    LogStreamRequest {
        credential: serde_json::from_value::<Credential>(
            json!({"kind": "cookie", "token": token, "csrf": csrf_for(token)}),
        )
        .expect("credential"),
        client: "192.168.1.5".to_owned(),
        kind: kind.to_owned(),
        query: query(pairs),
    }
}

fn host(scripts: FakeScripts) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    )
}

fn scripts() -> FakeScripts {
    FakeScripts {
        follows: vec![
            ("state events-follow 200", vec!["one", "two", "three"]),
            (
                "logs follow --unit all --level info --lines 200",
                vec!["journal"],
            ),
        ],
        ..FakeScripts::default()
    }
}

#[test]
fn a_stream_needs_a_session_a_kind_a_role_a_slot_and_a_program() {
    let world = world("open");
    let slots = UserSlots::new(8, 1);
    let host = host(scripts());
    let open = |token: &str, kind: &str, pairs: &[(&str, &str)]| {
        open_log(&slots, &world.signin, &host, &request(token, kind, pairs))
    };
    assert!(matches!(
        open("nobody", "events", &[]),
        Err(StreamOpened::Refused {
            refusal: AuthOutcome::Refused { status: 401, .. }
        })
    ));
    assert_eq!(
        open("anna-token", "other", &[]).unwrap_err(),
        StreamOpened::Unknown
    );
    // the role is that of the row of the follow words: a viewer may follow the event log, not the journal
    assert!(matches!(
        open("vera-token", "system", &[]),
        Err(StreamOpened::Refused {
            refusal: AuthOutcome::Refused { status: 403, .. }
        })
    ));
    let held = open("vera-token", "events", &[]).expect("a viewer follows the events");
    assert_eq!(
        open("vera-token", "events", &[]).unwrap_err(),
        StreamOpened::Full,
        "one per user here"
    );
    // a program that cannot start (the fake follows nothing for this): the slot is not kept
    assert_eq!(
        open("anna-token", "ct", &[("target", "web")]).unwrap_err(),
        StreamOpened::Unavailable
    );
    assert_eq!(slots.total(), 1);
    drop(held);
    assert_eq!(slots.total(), 0);
}

#[test]
fn the_lines_come_in_batches_and_the_end_follows_the_program() {
    let world = world("run");
    let slots = UserSlots::new(8, 4);
    let host = host(scripts());
    let asked = request("vera-token", "events", &[]);
    let opened = open_log(&slots, &world.signin, &host, &asked).expect("open");
    assert_eq!(slots.total(), 1);
    let written = RefCell::new(Vec::new());
    run_log(
        opened,
        &world.signin,
        &asked,
        Duration::from_millis(5),
        |line| {
            written.borrow_mut().push(line.clone());
            Ok(())
        },
    );
    assert_eq!(
        written.into_inner(),
        [
            LogLine::Lines {
                lines: vec!["one".to_owned(), "two".to_owned(), "three".to_owned()]
            },
            LogLine::End
        ]
    );
    assert_eq!(slots.total(), 0, "the slot is back");
}

#[test]
fn a_failed_write_ends_the_stream_with_nothing_more() {
    let world = world("write");
    let slots = UserSlots::new(8, 4);
    let host = host(scripts());
    let asked = request("vera-token", "events", &[]);
    let opened = open_log(&slots, &world.signin, &host, &asked).expect("open");
    let calls = RefCell::new(0);
    run_log(
        opened,
        &world.signin,
        &asked,
        Duration::from_millis(5),
        |_| {
            *calls.borrow_mut() += 1;
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        },
    );
    assert_eq!(*calls.borrow(), 1);
    assert_eq!(slots.total(), 0);
}
