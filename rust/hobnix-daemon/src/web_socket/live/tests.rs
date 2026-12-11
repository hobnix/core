//! The live-state lines with a fake runner: the gate, the topics, the numbers and the rate limit.

use super::*;
use crate::web_socket::auth::{AuthSettings, Signin};
use crate::web_socket::page::{PagePlaces, now_seconds};
use hobnix_core::auth::{csrf_for, session_hash};
use hobnix_core::system::Config;
use hobnix_core::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd};
use std::path::PathBuf;

struct World {
    folder: PathBuf,
    signin: Signin,
    store: LiveStore,
    calls: Changes,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap_or_default();
    }
}

fn world(name: &str) -> World {
    let folder = std::env::temp_dir().join(format!("hobnixd-live-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("lib")).unwrap();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(folder.join("sys-roles.tsv"), "# words\trole\n").unwrap();
    std::fs::write(
        folder.join("lib/live-topics.tsv"),
        "# name\tcmd\tinterval\tx\ndisks\tdisk list\t30\t-\nshares\tshare list\t30\t-\n",
    )
    .unwrap();
    let now = now_seconds();
    let session =
        json!({"user": "vera", "realm": "local", "role": "viewer", "created": now, "seen": now});
    let sessions = json!({ session_hash("vera-token"): session });
    std::fs::write(folder.join("sessions.json"), sessions.to_string()).unwrap();
    let vars = |var: &str| -> Option<String> {
        let file = |leaf: &str| Some(folder.join(leaf).display().to_string());
        match var {
            "HS_WEB_SESSION_FILE" => file("sessions.json"),
            "HS_WEB_ROLES_FILE" => file("sys-roles.tsv"),
            "HS_TOKEN_FILE" => file("api-tokens.json"),
            "HS_LOCKED_MARKER" => file("locked"),
            "HS_SCRIPTS" => Some(folder.display().to_string()),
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
    let scripts = FakeScripts::default();
    let calls = scripts.changes.clone();
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    );
    let store = LiveStore::new(
        host,
        FeatureSettings::from_vars(vars),
        Journal::new(Level::Error),
    );
    World {
        folder,
        signin,
        store,
        calls,
    }
}

fn credential(token: &str, csrf: &str) -> Value {
    json!({"kind": "cookie", "token": token, "csrf": csrf})
}

fn refresh(world: &World, token: &str, csrf: &str, topic: &Value) -> LiveOutcome {
    let request: LiveRefreshRequest = serde_json::from_value(
        json!({"credential": credential(token, csrf), "client": "192.168.1.5", "topic": topic}),
    )
    .expect("refresh");
    world.store.refresh(&world.signin, &request)
}

fn sample(world: &World, samples: &Value) -> LiveOutcome {
    let request: LiveSampleRequest = serde_json::from_value(json!({
        "credential": credential("vera-token", &csrf_for("vera-token")),
        "client": "192.168.1.5",
        "samples": samples,
    }))
    .expect("sample");
    world.store.sample(&world.signin, &request)
}

fn code(outcome: &LiveOutcome) -> (u16, Value) {
    match outcome {
        LiveOutcome::Answer { code, body } => (*code, body.clone()),
        LiveOutcome::Refused {
            refusal: AuthOutcome::Refused { status, error, .. },
        } => (*status, json!({ "error": error })),
        LiveOutcome::Refused { .. } => (0, Value::Null),
    }
}

#[test]
fn a_viewer_refreshes_a_known_topic() {
    let world = world("refresh");
    let csrf = csrf_for("vera-token");
    let outcome = refresh(&world, "vera-token", &csrf, &json!("disks"));
    assert_eq!(code(&outcome), (200, json!({"ok": true})));
    assert_eq!(world.calls.calls(), ["refresh_topics disks"]);
}

#[test]
fn the_gate_comes_before_the_topic() {
    let world = world("gate");
    assert_eq!(
        code(&refresh(&world, "nobody", "x", &json!("disks"))),
        (401, json!({"error": "not signed in"}))
    );
    assert_eq!(
        code(&refresh(&world, "vera-token", "wrong", &json!("disks"))),
        (403, json!({"error": "csrf"}))
    );
    assert!(world.calls.calls().is_empty());
}

#[test]
fn an_unknown_topic_or_none_is_a_400() {
    let world = world("unknown");
    let csrf = csrf_for("vera-token");
    for topic in [json!("nope"), json!(null), json!("disks "), json!("")] {
        assert_eq!(
            code(&refresh(&world, "vera-token", &csrf, &topic)),
            (400, json!({"error": "That topic is not known."}))
        );
    }
    assert!(world.calls.calls().is_empty());
}

#[test]
fn samples_are_written_one_by_one() {
    let world = world("samples");
    let outcome = sample(
        &world,
        &json!([{"topic": "disks", "ms": 120}, {"topic": "shares", "ms": 0}]),
    );
    assert_eq!(code(&outcome), (200, json!({"ok": true})));
    assert_eq!(
        world.calls.calls(),
        ["live_sample disks 120", "live_sample shares 0"]
    );
}

#[test]
fn a_sample_with_the_wrong_shape_is_refused_whole() {
    let world = world("shape");
    let shape = json!({"error": "samples must be a list of 1 to 20 {topic, ms}."});
    let too_many: Vec<Value> = (0..21)
        .map(|_| json!({"topic": "disks", "ms": 1}))
        .collect();
    for samples in [
        json!([]),
        json!({"topic": "disks"}),
        json!([1]),
        json!(too_many),
    ] {
        assert_eq!(code(&sample(&world, &samples)), (400, shape.clone()));
    }
    let unknown = json!({"error": "That topic is not known."});
    assert_eq!(
        code(&sample(&world, &json!([{"topic": "x", "ms": 1}]))),
        (400, unknown)
    );
    let ms = json!({"error": "ms must be a whole number of milliseconds from 0 to 600000."});
    for value in [
        json!(-1),
        json!(600_001),
        json!(1.5),
        json!(true),
        json!("5"),
        json!(null),
    ] {
        assert_eq!(
            code(&sample(&world, &json!([{"topic": "disks", "ms": value}]))),
            (400, ms.clone())
        );
    }
    assert!(world.calls.calls().is_empty());
}

#[test]
fn a_session_may_send_twenty_samples_a_minute() {
    let world = world("limit");
    for _ in 0..20 {
        assert_eq!(
            code(&sample(&world, &json!([{"topic": "disks", "ms": 1}]))).0,
            200
        );
    }
    assert_eq!(
        code(&sample(&world, &json!([{"topic": "disks", "ms": 1}]))),
        (
            429,
            json!({"error": "Too many samples; try again in a minute."})
        )
    );
}

#[test]
fn the_gate_of_the_rate_limit_slides() {
    let mut gate = SampleGate::default();
    let start = Instant::now();
    for _ in 0..PER_SESSION {
        assert!(gate.allow("a", start));
    }
    assert!(!gate.allow("a", start));
    assert!(gate.allow("b", start));
    assert!(gate.allow("a", start + WINDOW));
    let mut total = SampleGate::default();
    for n in 0..TOTAL {
        assert!(total.allow(&format!("s{n}"), start));
    }
    assert!(!total.allow("another", start));
}
