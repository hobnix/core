//! The `read` operation: who may read what, the cache, the stale answer and the warm-up (tests/web-cache.sh for the Python side).

use super::*;
use crate::journal::Journal;
use crate::web_socket::auth::{AuthSettings, Signin};
use crate::web_socket::page::{PagePlaces, now_seconds};
use hobnix_core::api::socket::{ReadOutcome, ReadRequest, Request};
use hobnix_core::auth::session_hash;
use hobnix_core::log::Level;
use hobnix_core::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd};
use hobnix_core::system::{Config, Host};
use serde_json::{Value, json};
use std::path::PathBuf;

const ROLES: &str = "# words\trole\nct list\tviewer\nstatus\tviewer\n";

struct World {
    folder: PathBuf,
    signin: Signin,
    store: ReadStore,
    changes: Changes,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap_or_default();
    }
}

fn world(name: &str, scripts: FakeScripts) -> World {
    let folder = std::env::temp_dir().join(format!("hobnixd-reads-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(folder.join("sys-roles.tsv"), ROLES).unwrap();
    let now = now_seconds();
    let session = |role: &str| json!({"user": role, "realm": "local", "role": role, "created": now, "seen": now});
    let sessions = json!({
        session_hash("viewer-token"): session("viewer"),
        session_hash("admin-token"): session("admin"),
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
        page.clone(),
        Config::from_env(),
        Journal::new(Level::Error),
    )
    .expect("signin");
    let changes = scripts.changes.clone();
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    );
    let store = ReadStore::new(host, ReadSettings::default(), page).expect("reads");
    World {
        folder,
        signin,
        store,
        changes,
    }
}

fn scripts() -> FakeScripts {
    FakeScripts {
        sys_reads: vec![
            ("ct list", 0, "web\trunning\nmedia\tstopped\n"),
            ("pool list", 0, "tank\n"),
            ("deck", 0, "{\"tiles\": 2}"),
        ],
        ..FakeScripts::default()
    }
}

fn read(token: &str, words: &[&str], query: &[(&str, &str)]) -> ReadRequest {
    let query: Vec<Value> = query
        .iter()
        .map(|(name, value)| json!([name, value]))
        .collect();
    serde_json::from_value(json!({"credential": {"kind": "cookie", "token": token},
        "client": "192.168.1.5", "words": words, "query": query, "fresh": false}))
    .expect("request")
}

fn answer(world: &World, request: &ReadRequest) -> ReadOutcome {
    world.store.answer(&world.signin, request)
}

fn refused_status(outcome: &ReadOutcome) -> Option<u16> {
    if let ReadOutcome::Refused {
        refusal: hobnix_core::api::socket::AuthOutcome::Refused { status, .. },
    } = outcome
    {
        Some(*status)
    } else {
        None
    }
}

#[test]
fn a_viewer_reads_a_viewer_row_as_tsv_rows() {
    let world = world("viewer", scripts());
    let outcome = answer(&world, &read("viewer-token", &["ct", "list"], &[]));
    let ReadOutcome::Answer { code, body, .. } = outcome else {
        panic!("not an answer: {outcome:?}");
    };
    assert_eq!(code, 200);
    assert_eq!(
        body,
        json!({"rows": [["web", "running"], ["media", "stopped"]], "rc": 0})
    );
    assert_eq!(world.changes.calls(), ["sys_read ct list as viewer"]);
}

#[test]
fn a_viewer_naming_an_admin_row_is_refused_before_it_runs() {
    let world = world("admin-row", scripts());
    let refused = answer(&world, &read("viewer-token", &["pool", "list"], &[]));
    assert_eq!(refused_status(&refused), Some(403));
    assert!(world.changes.calls().is_empty());
    let allowed = answer(&world, &read("admin-token", &["pool", "list"], &[]));
    assert!(matches!(allowed, ReadOutcome::Answer { code: 200, .. }));
}

#[test]
fn no_session_is_401_and_an_unknown_read_is_unknown() {
    let world = world("unknown", scripts());
    assert_eq!(
        refused_status(&answer(&world, &read("nobody", &["ct", "list"], &[]))),
        Some(401)
    );
    for words in [&["nothing"][..], &["ct", "list", "x"], &["pool", "info"]] {
        let query: &[(&str, &str)] = if words == ["pool", "info"] {
            &[("pool", "Bad Name")]
        } else {
            &[]
        };
        let outcome = answer(&world, &read("admin-token", words, query));
        assert_eq!(outcome, ReadOutcome::Unknown, "{words:?}");
    }
    assert!(world.changes.calls().is_empty());
}

#[test]
fn an_answer_is_kept_for_its_ttl_and_the_age_is_given() {
    let world = world("cache", scripts());
    let request = read("viewer-token", &["ct", "list"], &[]);
    let first = answer(&world, &request);
    let second = answer(&world, &request);
    assert_eq!(
        world.changes.calls().len(),
        1,
        "the second came from the cache"
    );
    for outcome in [first, second] {
        assert!(matches!(outcome, ReadOutcome::Answer { age: Some(_), .. }));
    }
    let mut fresh = read("viewer-token", &["ct", "list"], &[]);
    fresh.fresh = true;
    let outcome = answer(&world, &fresh);
    assert!(matches!(outcome, ReadOutcome::Answer { age: Some(0), .. }));
    assert_eq!(world.changes.calls().len(), 2, "the refresh button runs it");
}

#[test]
fn a_run_that_failed_is_a_502_and_is_not_kept() {
    let mut fake = scripts();
    fake.sys_reads = vec![("ct list", 3, "")];
    let world = world("failed", fake);
    let request = read("viewer-token", &["ct", "list"], &[]);
    for _ in 0..2 {
        let outcome = answer(&world, &request);
        assert!(matches!(outcome, ReadOutcome::Answer { code: 502, .. }));
    }
    assert_eq!(world.changes.calls().len(), 2);
}

#[test]
fn an_answer_past_its_ttl_is_given_at_once_and_read_again() {
    let world = world("stale", scripts());
    let request = read("viewer-token", &["ct", "list"], &[]);
    assert!(matches!(
        answer(&world, &request),
        ReadOutcome::Answer { .. }
    ));
    // make the kept answer old: ttl 0 would never keep it, so its time is moved back by a clear and a second read after the ttl
    let read_row = world
        .store
        .inner
        .reads
        .resolve(&["ct", "list"], &[])
        .unwrap()
        .0
        .clone();
    let key: Vec<String> = vec!["ct".into(), "list".into()];
    world.store.age_for_test(&key, read_row.cache.ttl + 1);
    let outcome = answer(&world, &request);
    let ReadOutcome::Answer { code, age, .. } = outcome else {
        panic!("not an answer");
    };
    assert_eq!(
        (code, age.unwrap() > read_row.cache.ttl),
        (200, true),
        "stale, at once"
    );
    for _ in 0..200 {
        if world.changes.calls().len() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(world.changes.calls().len(), 2, "a thread read it again");
}

#[test]
fn the_warm_up_names_the_common_reads_and_never_the_ones_with_a_topic() {
    let world = world("warm", scripts());
    let names: Vec<String> = world
        .store
        .warm_targets()
        .iter()
        .map(|(_, key, _)| key.join(" "))
        .collect();
    // `cache state` has no live topic, so the warm-up keeps it
    assert!(names.contains(&"cache state".to_owned()));
    // these have a live topic: the collector keeps them
    for topic_read in ["status", "deck", "ct list", "vault list"] {
        assert!(!names.contains(&topic_read.to_owned()), "{topic_read}");
    }
}

#[test]
fn the_warm_up_runs_only_what_is_not_kept() {
    let world = world("warm-run", scripts());
    assert_eq!(world.store.warm_once(), 0, "nobody asked: not active");
    let request = read("viewer-token", &["ct", "list"], &[]);
    assert!(matches!(
        answer(&world, &request),
        ReadOutcome::Answer { .. }
    ));
    let before = world.changes.calls().len();
    let run = world.store.warm_once();
    let calls = world.changes.calls();
    assert_eq!(calls.len(), before + run);
    assert!(
        calls
            .iter()
            .filter(|call| call.starts_with("sys_read ct list"))
            .count()
            == 1,
        "the kept read is not run again"
    );
}

#[test]
fn the_message_refuses_an_unknown_field() {
    let line = json!({"op": "read", "credential": {"kind": "cookie", "token": "x"},
        "client": "c", "words": [], "query": [], "fresh": false, "extra": 1});
    assert!(serde_json::from_value::<Request>(line).is_err());
}
