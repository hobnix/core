use super::*;
use crate::web_socket::auth::{AuthSettings, Signin};
use crate::web_socket::page::{PagePlaces, now_seconds};
use hobnix_core::api::socket::AuthOutcome;
use hobnix_core::auth::{csrf_for, session_hash};
use hobnix_core::log::Level;
use hobnix_core::system::Config;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "fedcba9876543210fedcba9876543210fedcba98";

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
    let folder = std::env::temp_dir().join(format!("hobnixd-rest-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("generated")).unwrap();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(folder.join("sys-roles.tsv"), "# words\trole\n").unwrap();
    let now = now_seconds();
    let session = |user: &str| json!({"user": user, "realm": "local", "role": "admin", "created": now, "seen": now});
    let sessions = json!({
        session_hash("anna-token"): session("anna"),
        session_hash("vera-token"): session("vera"),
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
    let signin = Signin::start(
        AuthSettings::from_vars(vars),
        PagePlaces::from_vars(vars, &folder),
        Config::from_env(),
        Journal::new(Level::Error),
    )
    .expect("signin");
    World { folder, signin }
}

fn store(world: &World) -> RestStore {
    let folder = world.folder.display().to_string();
    let settings = RestSettings::from_vars(|name| (name == "HS_STATE_DIR").then(|| folder.clone()));
    RestStore::new(settings, Journal::new(Level::Error))
}

fn ask(token: &str, csrf: &str, route: RestRoute) -> RestRequest {
    RestRequest {
        credential: serde_json::from_value(json!({"kind": "cookie", "token": token, "csrf": csrf}))
            .expect("credential"),
        client: "192.168.1.5".to_owned(),
        route,
    }
}

fn get(token: &str, route: RestRoute) -> RestRequest {
    ask(token, "", route)
}

fn post(token: &str, route: RestRoute) -> RestRequest {
    ask(token, &csrf_for(token), route)
}

fn body(outcome: ChangeOutcome) -> (u16, Value) {
    match outcome {
        ChangeOutcome::Answer { code, body } => (code, body),
        ChangeOutcome::Refused { .. } => panic!("refused"),
    }
}

fn status(outcome: &ChangeOutcome) -> Option<u16> {
    match outcome {
        ChangeOutcome::Refused {
            refusal: AuthOutcome::Refused { status, .. },
        } => Some(*status),
        ChangeOutcome::Answer { .. } | ChangeOutcome::Refused { .. } => None,
    }
}

fn set(rev: Value) -> RestRoute {
    RestRoute::ChangesSeenSet { rev }
}

#[test]
fn no_session_is_a_401_and_a_post_needs_its_csrf_token() {
    let world = world("gates");
    let rest = store(&world);
    let no_layout = rest.answer(&world.signin, &get("nobody", RestRoute::SettingsLayout));
    assert_eq!(status(&no_layout), Some(401));
    let no_seen = rest.answer(&world.signin, &get("nobody", RestRoute::ChangesSeen));
    assert_eq!(status(&no_seen), Some(401));
    let forged = rest.answer(
        &world.signin,
        &ask("anna-token", "forged", set(json!(REVISION))),
    );
    assert_eq!(status(&forged), Some(403));
    // a get does not need the token
    let seen = rest.answer(&world.signin, &get("anna-token", RestRoute::ChangesSeen));
    assert_eq!(body(seen), (200, json!({"rev": ""})));
}

#[test]
fn the_layout_is_the_object_of_the_overlay_or_nothing() {
    let world = world("layout");
    let rest = store(&world);
    let layout = || body(rest.answer(&world.signin, &get("anna-token", RestRoute::SettingsLayout)));
    assert_eq!(layout(), (200, json!({})), "no file");
    let file = world.folder.join("generated/layout.overlay.json");
    std::fs::write(&file, r#"{"pages": {"tdarr": "storage"}}"#).unwrap();
    assert_eq!(layout(), (200, json!({"pages": {"tdarr": "storage"}})));
    for unusable in ["[1, 2]", "not json", "\"text\"", ""] {
        std::fs::write(&file, unusable).unwrap();
        assert_eq!(layout(), (200, json!({})), "{unusable:?}");
    }
}

#[test]
fn a_revision_seen_is_kept_per_user() {
    let world = world("seen");
    let rest = store(&world);
    let seen = |token: &str| body(rest.answer(&world.signin, &get(token, RestRoute::ChangesSeen)));
    assert_eq!(seen("vera-token"), (200, json!({"rev": ""})));
    let set_by =
        |token: &str, rev: &str| body(rest.answer(&world.signin, &post(token, set(json!(rev)))));
    assert_eq!(set_by("anna-token", REVISION), (200, json!({"ok": true})));
    assert_eq!(seen("anna-token"), (200, json!({"rev": REVISION})));
    assert_eq!(
        seen("vera-token"),
        (200, json!({"rev": ""})),
        "another user has seen nothing"
    );
    assert_eq!(set_by("vera-token", OTHER), (200, json!({"ok": true})));
    assert_eq!(seen("anna-token"), (200, json!({"rev": REVISION})));
    assert_eq!(seen("vera-token"), (200, json!({"rev": OTHER})));
}

#[test]
fn only_40_lower_case_hex_digits_are_a_revision() {
    let world = world("bad");
    let rest = store(&world);
    for bad in [
        json!(REVISION.to_uppercase()),
        json!(REVISION.chars().skip(1).collect::<String>()),
        json!(format!("{REVISION}0")),
        json!("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"),
        json!(""),
        json!(5),
        json!(null),
        json!([REVISION]),
    ] {
        let outcome = rest.answer(&world.signin, &post("anna-token", set(bad.clone())));
        assert_eq!(
            body(outcome),
            (400, json!({"error": "That revision is not allowed."})),
            "{bad}"
        );
    }
    let seen = rest.answer(&world.signin, &get("anna-token", RestRoute::ChangesSeen));
    assert_eq!(body(seen), (200, json!({"rev": ""})), "nothing was kept");
}

#[test]
fn the_revisions_are_in_a_private_file_that_the_next_start_reads() {
    let world = world("file");
    let rest = store(&world);
    rest.answer(&world.signin, &post("anna-token", set(json!(REVISION))));
    let file = world.folder.join("web-changes-seen.json");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert!(
        !world.folder.join("web-changes-seen.json.tmp").exists(),
        "moved into place"
    );
    let again = store(&world);
    let seen = again.answer(&world.signin, &get("anna-token", RestRoute::ChangesSeen));
    assert_eq!(body(seen), (200, json!({"rev": REVISION})));
    // a file of Python with an entry that is no revision: the entry is dropped, the others stay
    std::fs::write(
        &file,
        json!({"anna": REVISION, "vera": "short", "x": 5}).to_string(),
    )
    .unwrap();
    let python = store(&world);
    let anna = python.answer(&world.signin, &get("anna-token", RestRoute::ChangesSeen));
    let vera = python.answer(&world.signin, &get("vera-token", RestRoute::ChangesSeen));
    assert_eq!(body(anna), (200, json!({"rev": REVISION})));
    assert_eq!(body(vera), (200, json!({"rev": ""})));
}

#[test]
fn a_file_set_empty_means_memory_only() {
    let world = world("memory");
    let folder = world.folder.display().to_string();
    let settings = RestSettings::from_vars(|name| match name {
        "HS_STATE_DIR" => Some(folder.clone()),
        "HS_WEB_CHANGES_SEEN_FILE" => Some(String::new()),
        _ => None,
    });
    let rest = RestStore::new(settings, Journal::new(Level::Error));
    rest.answer(&world.signin, &post("anna-token", set(json!(REVISION))));
    assert!(!world.folder.join("web-changes-seen.json").exists());
    let seen = rest.answer(&world.signin, &get("anna-token", RestRoute::ChangesSeen));
    assert_eq!(body(seen), (200, json!({"rev": REVISION})));
}
