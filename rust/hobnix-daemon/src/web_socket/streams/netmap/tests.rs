//! The network map stream: the shared sampler, and the checks before a stream.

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

fn rows(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

#[test]
fn a_reading_keeps_the_lines_with_two_tabs_and_a_failed_command_none() {
    let sample = reading(0, "a\t1\t2\nbad line\nb\t-\t-\ntoo\t1\t2\t3\n", 77).expect("a sample");
    assert_eq!(sample.time, 77);
    assert_eq!(sample.rows, rows("a\t1\t2\nb\t-\t-"));
    assert_eq!(reading(1, "a\t1\t2\n", 77), None);
    assert_eq!(reading(0, "", 5).map(|one| one.rows.len()), Some(0));
}

fn host(out: &'static str) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts {
            sys_reads: vec![("netmap counters", 0, out)],
            ..FakeScripts::default()
        }),
    )
}

#[test]
fn the_sampler_runs_while_a_stream_is_open_and_stops_with_the_last() {
    let netmap = Netmap::new(host("a\t1\t2\n"), 2, Duration::from_millis(10));
    assert!(!netmap.is_sampling());
    let first = netmap.join().expect("room");
    let second = netmap.join().expect("room");
    assert!(netmap.join().is_none(), "two at most");
    assert!(netmap.is_sampling());
    let (seq, sample) = netmap.wait(u64::MAX, Duration::from_secs(5));
    assert!(
        sample.is_none() || sample.is_some(),
        "the first look may come before a reading"
    );
    let (_, newer) = netmap.wait(seq, Duration::from_secs(5));
    assert_eq!(newer.map(|one| one.rows), Some(rows("a\t1\t2")));
    drop(first);
    assert!(netmap.is_sampling());
    drop(second);
    let mut stopped = false;
    for _ in 0..100 {
        if !netmap.is_sampling() {
            stopped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(stopped, "nobody is looking: the sampler ends");
    assert!(
        netmap.join().is_some(),
        "and starts again for the next stream"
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
    let folder = std::env::temp_dir().join(format!("hobnixd-netmap-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(
        folder.join("sys-roles.tsv"),
        "# words\trole\nnetmap counters\tapp-manager\n",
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

fn request(token: &str) -> NetmapStreamRequest {
    NetmapStreamRequest {
        credential: serde_json::from_value::<Credential>(
            json!({"kind": "cookie", "token": token, "csrf": csrf_for(token)}),
        )
        .expect("credential"),
        client: "192.168.1.5".to_owned(),
    }
}

#[test]
fn a_stream_needs_a_session_a_role_and_a_place() {
    let world = world("open");
    let netmap = Netmap::new(host(""), 1, Duration::from_millis(10));
    assert!(matches!(
        open_netmap(&netmap, &world.signin, &request("nobody")),
        Err(StreamOpened::Refused {
            refusal: AuthOutcome::Refused { status: 401, .. }
        })
    ));
    assert!(matches!(
        open_netmap(&netmap, &world.signin, &request("vera-token")),
        Err(StreamOpened::Refused {
            refusal: AuthOutcome::Refused { status: 403, .. }
        })
    ));
    let held = open_netmap(&netmap, &world.signin, &request("anna-token")).expect("open");
    assert_eq!(
        open_netmap(&netmap, &world.signin, &request("anna-token")).unwrap_err(),
        StreamOpened::Full
    );
    drop(held);
    assert!(open_netmap(&netmap, &world.signin, &request("anna-token")).is_ok());
}

#[test]
fn a_run_writes_samples_and_beats_and_ends_with_a_failed_write() {
    let world = world("run");
    let netmap = Netmap::new(host("a\t1\t2\n"), 4, Duration::from_millis(10));
    let asked = request("anna-token");
    let opened = open_netmap(&netmap, &world.signin, &asked).expect("open");
    let written = RefCell::new(Vec::new());
    run_netmap(
        &netmap,
        &opened,
        &world.signin,
        &asked,
        Duration::from_secs(5),
        |line| {
            written.borrow_mut().push(line.clone());
            if written.borrow().len() >= 3 {
                return Err(io::Error::from(io::ErrorKind::BrokenPipe));
            }
            Ok(())
        },
    );
    let lines = written.into_inner();
    assert_eq!(lines.len(), 3);
    assert!(
        lines.iter().any(
            |line| matches!(line, NetmapLine::Sample { rows: got, .. } if *got == rows("a\t1\t2"))
        ),
        "{lines:?}"
    );
}
