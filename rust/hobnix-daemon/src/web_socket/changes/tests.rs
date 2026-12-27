//! The `plan` and `start` operations with a fake runner: who may change what, what runs, and one run per request id.

use super::*;
use crate::journal::Journal;
use crate::web_socket::auth::{AuthSettings, Principal, Signin};
use crate::web_socket::page::{PagePlaces, now_seconds};
use crate::web_socket::reads::{ReadSettings, ReadStore};
use hobnix_core::api::socket::{AuthOutcome, ChangeOutcome, PlanRequest, Request, StartRequest};
use hobnix_core::auth::Role;
use hobnix_core::auth::{csrf_for, session_hash};
use hobnix_core::log::Level;
use hobnix_core::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd};
use hobnix_core::system::{Config, Host};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

const ROLES: &str = "# words\trole\nct plan\tapp-manager\nct start\tapp-manager\n";
const KEY: &str = "click-0123456789abcdef";
const DONE: &str = "status\tok\nheading\tStart web\nstep\tStart the container\n";

struct World {
    folder: PathBuf,
    signin: Signin,
    store: ChangeStore,
    calls: Changes,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap_or_default();
    }
}

fn world(name: &str) -> World {
    let folder =
        std::env::temp_dir().join(format!("hobnixd-changes-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(folder.join("sys-roles.tsv"), ROLES).unwrap();
    std::fs::write(
        folder.join("live-areas.tsv"),
        "# area\tgroup\nct\tinstances\n",
    )
    .unwrap();
    let now = now_seconds();
    let session = |user: &str, role: &str| json!({"user": user, "realm": "local", "role": role, "created": now, "seen": now});
    let sessions = json!({
        session_hash("viewer-token"): session("vera", "viewer"),
        session_hash("anna-token"): session("anna", "admin"),
        session_hash("ben-token"): session("ben", "admin"),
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
    let scripts = scripts();
    let calls = scripts.changes.clone();
    let reads =
        ReadStore::new(host(FakeScripts::default()), ReadSettings::default(), page).expect("reads");
    let areas = folder.join("live-areas.tsv");
    let store =
        ChangeStore::new(host(scripts), reads, areas, Journal::new(Level::Error)).expect("changes");
    World {
        folder,
        signin,
        store,
        calls,
    }
}

fn scripts() -> FakeScripts {
    FakeScripts {
        sys_changes: vec![
            ("ct start web start", 0, DONE),
            ("ct plan web start", 0, DONE),
            ("ct start web stop --confirm web", 0, DONE),
            ("ct start db start", 124, ""),
        ],
        ..FakeScripts::default()
    }
}

fn host(fake: FakeScripts) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(fake),
    )
}

fn body(token: &str, args: &[&str]) -> Value {
    json!({"credential": {"kind": "cookie", "token": token, "csrf": csrf_for(token)},
        "client": "192.168.1.5", "area": "ct", "args": args})
}

fn start(world: &World, body: Value) -> ChangeOutcome {
    let request: StartRequest = serde_json::from_value(body).expect("start");
    world.store.start(&world.signin, request)
}

fn keyed(token: &str, args: &[&str]) -> Value {
    let mut body = body(token, args);
    body["request_id"] = json!(KEY);
    body
}

fn answered(outcome: ChangeOutcome) -> (u16, Value) {
    match outcome {
        ChangeOutcome::Answer { code, body } => (code, body),
        ChangeOutcome::Refused { refusal } => panic!("refused: {refusal:?}"),
    }
}

fn refused_status(outcome: &ChangeOutcome) -> Option<u16> {
    if let ChangeOutcome::Refused {
        refusal: AuthOutcome::Refused { status, .. },
    } = outcome
    {
        Some(*status)
    } else {
        None
    }
}

/// The runs of the change script, in order.
fn runs(world: &World) -> Vec<String> {
    world
        .calls
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("sys_change "))
        .collect()
}

#[test]
fn a_viewer_naming_an_admin_change_is_refused_and_nothing_runs() {
    let world = world("viewer");
    let outcome = start(&world, body("viewer-token", &["web", "start"]));
    assert_eq!(refused_status(&outcome), Some(403));
    assert!(runs(&world).is_empty());
}

#[test]
fn a_cookie_needs_its_csrf_token() {
    let world = world("csrf");
    let mut request = body("anna-token", &["web", "start"]);
    request["credential"]["csrf"] = json!("other");
    assert_eq!(refused_status(&start(&world, request)), Some(403));
    let nobody = start(&world, body("no-token", &["web", "start"]));
    assert_eq!(refused_status(&nobody), Some(401));
    assert!(runs(&world).is_empty());
}

#[test]
fn what_the_allowlist_does_not_take_is_refused() {
    let world = world("allow");
    for args in [vec!["web", "explode"], vec!["web; reboot", "start"]] {
        let (code, answer) = answered(start(&world, body("anna-token", &args)));
        assert_eq!(
            (code, &answer["error"]),
            (400, &json!("That change is not allowed."))
        );
    }
    let mut with_input = body("anna-token", &["web", "start"]);
    with_input["stdin"] = json!("secret");
    assert_eq!(answered(start(&world, with_input)).0, 400);
    let mut short_key = body("anna-token", &["web", "start"]);
    short_key["request_id"] = json!("short");
    assert_eq!(answered(start(&world, short_key)).0, 400);
    assert!(runs(&world).is_empty());
}

#[test]
fn the_value_of_a_package_secret_is_a_document_of_that_change_only() {
    use super::body::validate;
    let changes = hobnix_core::api::allow::Changes::core().expect("the list of the core");
    let request = |args: &[&str], stdin: Option<&str>, value: &str| {
        let mut fields = body("anna-token", &["web", "start"]);
        fields["area"] = json!("pkg");
        fields["args"] = json!(args);
        fields["document"] = json!({"secret": value});
        if let Some(stdin) = stdin {
            fields["stdin"] = json!(stdin);
        }
        serde_json::from_value::<PlanRequest>(fields).expect("a request")
    };
    let set = ["secret-set", "demo", "app_key"];
    let accepted = validate(&changes, &request(&set, None, "a\nb\n")).expect("allowed");
    assert_eq!(accepted.input.expect("input").expose(), "a\nb\n");
    assert!(validate(&changes, &request(&set, Some("x"), "v")).is_none());
    assert!(validate(&changes, &request(&set, None, "")).is_none());
    assert!(validate(&changes, &request(&["install", "demo"], None, "v")).is_none());
    assert!(validate(&changes, &request(&["check-draft"], None, "v")).is_none());
}

#[test]
fn a_plan_runs_the_plan_row_for_the_actor_without_confirm() {
    let world = world("plan");
    let mut request = body("anna-token", &["web", "start"]);
    request["confirm"] = json!("web");
    let request: PlanRequest = serde_json::from_value(request).expect("plan");
    let (code, answer) = answered(world.store.plan(&world.signin, &request));
    assert_eq!((code, &answer["status"]), (200, &json!("ok")));
    assert_eq!(answer["steps"], json!([["step", "Start the container"]]));
    assert_eq!(
        runs(&world),
        ["sys_change ct plan web start as anna request - stdin -"]
    );
    assert_eq!(world.calls.calls().len(), 1, "a plan refreshes nothing");
}

#[test]
fn a_start_passes_confirm_on_and_refreshes_its_topics() {
    let world = world("confirm");
    let mut request = body("anna-token", &["web", "stop"]);
    request["confirm"] = json!("web");
    assert_eq!(answered(start(&world, request)).0, 200);
    assert_eq!(
        world.calls.calls(),
        [
            "sys_change ct start web stop --confirm web as anna request - stdin -",
            "refresh_topics @instances"
        ]
    );
}

#[test]
fn a_package_operation_gets_the_role_of_the_person() {
    let principal = Principal {
        user: "anna".to_owned(),
        realm: "local".to_owned(),
        role: Role::Admin,
        token: None,
    };
    let change: PlanRequest = serde_json::from_value(
        json!({"credential": {"kind": "cookie", "token": "t", "csrf": "c"},
            "client": "192.168.1.5", "area": "ops", "args": ["demo greet"]}),
    )
    .expect("plan");
    assert_eq!(
        handle::command(&principal, "plan", &change),
        ["ops", "plan", "demo greet", "--role", "admin"]
    );
}

#[test]
fn a_repeat_start_runs_once_and_another_input_is_refused() {
    let world = world("repeat");
    let first = answered(start(&world, keyed("anna-token", &["web", "start"])));
    let again = answered(start(&world, keyed("anna-token", &["web", "start"])));
    assert_eq!(first, again);
    assert_eq!(runs(&world).len(), 1);
    let (code, answer) = answered(start(&world, keyed("anna-token", &["db", "start"])));
    assert_eq!(
        (code, &answer["code"]),
        (409, &json!("job.request-id-reused"))
    );
    assert_eq!(runs(&world).len(), 1);
    // after 24 hours the id is free again
    world.store.requests.age_for_test(Duration::from_hours(25));
    assert_eq!(
        answered(start(&world, keyed("anna-token", &["web", "start"]))).0,
        200
    );
    assert_eq!(runs(&world).len(), 2);
}

#[test]
fn two_actors_with_one_key_get_two_jobs() {
    let world = world("actors");
    answered(start(&world, keyed("anna-token", &["web", "start"])));
    answered(start(&world, keyed("ben-token", &["web", "start"])));
    let runs = runs(&world);
    assert_eq!(runs.len(), 2);
    let id = |line: &String| line.split(" request ").nth(1).map(str::to_owned);
    assert_ne!(runs.first().and_then(id), runs.last().and_then(id));
}

#[test]
fn a_run_without_its_own_status_runs_again() {
    let world = world("timeout");
    for _ in 0..2 {
        let (_, answer) = answered(start(&world, keyed("anna-token", &["db", "start"])));
        assert_eq!(answer["code"], json!("run.timeout"));
    }
    assert_eq!(runs(&world).len(), 2);
}

#[test]
fn the_socket_line_refuses_unknown_fields() {
    let mut line = body("anna-token", &["web", "start"]);
    line["op"] = json!("plan");
    assert!(serde_json::from_value::<Request>(line.clone()).is_ok());
    line["request_id"] = json!(KEY);
    assert!(serde_json::from_value::<Request>(line.clone()).is_err());
    line["op"] = json!("start");
    assert!(serde_json::from_value::<Request>(line.clone()).is_ok());
    line["command"] = json!("reboot");
    assert!(serde_json::from_value::<Request>(line).is_err());
}
