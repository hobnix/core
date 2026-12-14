//! The session operations with fake helpers: shell scripts that check their input and print `OK`/`ERR`, as the Python tests do. Each
//! script records its arguments, so a test can see that no password reached them.

use super::*;
use crate::journal::Journal;
use crate::web_socket::page::PagePlaces;
use hobnix_core::api::socket::{SigninAnswer, SigninRequest};
use hobnix_core::log::Level;
use hobnix_core::system::Config;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

mod bearer;
mod socket;

const PASSWORD: &str = "right pass%word";
/// A few rows of scripts/lib/sys-roles.tsv.
const ROLES: &str =
    "# words\trole\nct list\tviewer\nct restart <name>\tapp-manager\nsystem reboot\tadmin\n";

struct World {
    folder: PathBuf,
    signin: Signin,
}

fn script(folder: &Path, name: &str, body: &str) -> String {
    let path = folder.join(name);
    let text = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}/argv'\n{body}\n",
        folder.display()
    );
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path.display().to_string()
}

fn world(name: &str, routes: &str) -> Option<World> {
    let folder = std::env::temp_dir().join(format!("hobnixd-auth-{name}-{}", std::process::id()));
    fs::remove_dir_all(&folder).unwrap_or_default();
    fs::create_dir_all(folder.join("settings")).unwrap();
    fs::write(folder.join("settings/webRustRoutes"), routes).unwrap();
    fs::write(folder.join("sys-roles.tsv"), ROLES).unwrap();
    let chkpwd = script(
        &folder,
        "chkpwd",
        &format!("[ \"$(cat | tr -d '\\000')\" = '{PASSWORD}' ]"),
    );
    let ntlm = script(
        &folder,
        "ntlm",
        &format!(
            "read -r line; if [ \"$line\" = 'HOME\\anna {}' ]; then echo OK; else echo ERR; fi",
            password::pct(PASSWORD)
        ),
    );
    let wbinfo = script(
        &folder,
        "wbinfo",
        "case \"$1\" in --group-info) case \"$2\" in *hn-viewers) echo 'hn-viewers:x:2001:';; *) exit 1;; esac;; -r) echo 2001;; *) exit 0;; esac",
    );
    let vars = |var: &str| -> Option<String> {
        match var {
            "HS_WEB_WORKGROUP" => Some("HOME".to_owned()),
            "HS_WEB_FAIL_DELAY" => Some("0".to_owned()),
            "HS_WEB_CHKPWD" => Some(chkpwd.clone()),
            "HS_WEB_NTLM_AUTH" => Some(ntlm.clone()),
            "HS_WEB_WBINFO" => Some(wbinfo.clone()),
            "HS_WEB_SHADOW" => Some(folder.join("shadow").display().to_string()),
            "HS_WEB_SESSION_FILE" => Some(folder.join("sessions.json").display().to_string()),
            "HS_LOCKED_MARKER" => Some(folder.join("locked").display().to_string()),
            "HS_TOKEN_FILE" => Some(folder.join("api-tokens.json").display().to_string()),
            "HS_WEB_ROLES_FILE" => Some(folder.join("sys-roles.tsv").display().to_string()),
            _ => None,
        }
    };
    let settings = AuthSettings::from_vars(vars);
    let page = PagePlaces::from_vars(vars, &folder);
    let signin = Signin::start(
        settings,
        page,
        Config::from_env(),
        Journal::new(Level::Error),
    )?;
    Some(World { folder, signin })
}

fn request(value: Value) -> SigninRequest {
    serde_json::from_value(value).unwrap()
}

fn login(world: &World, realm: &str, user: &str, password: &str) -> SigninAnswer {
    world.signin.answer(request(
        json!({"op": "login", "realm": realm, "user": user, "password": password,
        "client": "192.168.1.5", "ua": "Firefox"}),
    ))
}

fn token(answer: &SigninAnswer) -> String {
    answer.cookie.as_ref().unwrap().value.expose().to_owned()
}

#[test]
fn without_signin_in_the_routes_there_is_no_sign_in() {
    assert!(world("off", "skeleton").is_none());
}

#[test]
fn the_local_admin_signs_in_and_out() {
    let world = world("local", "skeleton,signin").unwrap();
    let answer = login(&world, "local", "adminuser", PASSWORD);
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(answer.body["role"], "admin");
    let token = token(&answer);
    assert_eq!(token.len(), 43);
    assert_eq!(answer.body["csrf"], hobnix_core::auth::csrf_for(&token));
    let session = world
        .signin
        .answer(request(json!({"op": "session", "cookie": token})));
    assert_eq!(session.body["user"], "adminuser");
    // the login and the session answer carry the features of the server, the same ones
    assert_eq!(answer.body["features"]["live"], true);
    assert_eq!(answer.body["features"], session.body["features"]);
    assert!(answer.body["features"]["capabilities"].is_array());
    // the file is written and a restart (a new Signin) keeps the session
    let rows = session_file::load(&world.folder.join("sessions.json"));
    assert!(rows.contains_key(&hobnix_core::auth::session_hash(&token)));
    let refused = world.signin.answer(request(
        json!({"op": "logout", "cookie": token, "csrf": "wrong"}),
    ));
    assert_eq!(
        (refused.status, refused.body.clone()),
        (403, json!({"error": "csrf"}))
    );
    let csrf = hobnix_core::auth::csrf_for(&token);
    let out = world.signin.answer(request(
        json!({"op": "logout", "cookie": token, "csrf": csrf}),
    ));
    assert_eq!(out.status, 200);
    assert_eq!(
        out.cookie.as_ref().map(|character| character.max_age),
        Some(0)
    );
    let gone = world
        .signin
        .answer(request(json!({"op": "session", "cookie": token})));
    assert_eq!(
        (gone.status, gone.body),
        (401, json!({"error": "not signed in"}))
    );
    let argv = fs::read_to_string(world.folder.join("argv")).unwrap();
    assert!(!argv.contains("right"), "{argv}");
}

#[test]
fn wrong_passwords_lock_the_address() {
    let world = world("throttle", "signin").unwrap();
    for _ in 0..5 {
        let answer = login(&world, "local", "adminuser", "wrong");
        assert_eq!(
            (answer.status, answer.body),
            (401, json!({"error": "Wrong user name or password."}))
        );
    }
    let locked = login(&world, "local", "adminuser", PASSWORD);
    assert_eq!(locked.status, 429);
    assert_eq!(locked.retry_after, Some(30));
    assert_eq!(locked.body["error"], "Too many tries. Wait 30 seconds.");
}

#[test]
fn a_bad_form_is_refused_before_the_throttle() {
    let world = world("form", "signin").unwrap();
    let answer = login(&world, "other", "adminuser", PASSWORD);
    assert_eq!(
        (answer.status, answer.body),
        (400, json!({"error": "Enter a user name and a password."}))
    );
}

#[test]
fn a_domain_viewer_signs_in_and_sees_only_their_sessions() {
    let world = world("domain", "signin").unwrap();
    let admin = token(&login(&world, "local", "adminuser", PASSWORD));
    let typed = login(&world, "domain", "Anna", PASSWORD);
    assert_eq!(
        typed.status, 401,
        "the name is escaped as typed: {:?}",
        typed.body
    );
    let answer = login(&world, "domain", "anna", PASSWORD);
    assert_eq!(answer.status, 200, "{:?}", answer.body);
    assert_eq!(
        (answer.body["user"].clone(), answer.body["role"].clone()),
        (json!("HOME\\anna"), json!("viewer"))
    );
    let viewer = token(&answer);
    let list = world
        .signin
        .answer(request(json!({"op": "sessions", "cookie": viewer})));
    assert_eq!(list.body["sessions"].as_array().map(Vec::len), Some(1));
    let all = world
        .signin
        .answer(request(json!({"op": "sessions", "cookie": admin})));
    assert_eq!(all.body["sessions"].as_array().map(Vec::len), Some(2));
    // a viewer cannot end the admin's session
    let admin_id = hobnix_core::auth::sid(&admin);
    let viewer_csrf = hobnix_core::auth::csrf_for(&viewer);
    let end = world.signin.answer(request(json!({"op": "sessions-end", "cookie": viewer, "csrf": viewer_csrf, "id": admin_id, "client": "c"})));
    assert_eq!(
        (end.status, end.body),
        (404, json!({"error": "no such session"}))
    );
    let csrf = hobnix_core::auth::csrf_for(&admin);
    let others = world.signin.answer(request(
        json!({"op": "sessions-end-others", "cookie": admin, "csrf": csrf, "client": "c"}),
    ));
    assert_eq!(others.body, json!({"ok": true, "ended": 1}));
}

#[test]
fn domain_sign_in_is_refused_while_the_storage_is_locked() {
    let world = world("locked", "signin").unwrap();
    fs::write(world.folder.join("locked"), "").unwrap();
    let answer = login(&world, "domain", "anna", PASSWORD);
    assert_eq!(answer.status, 409);
}

#[test]
fn setup_is_for_the_home_network_only() {
    assert!(private_client("192.168.1.5"));
    assert!(private_client("::ffff:10.0.0.1"));
    assert!(private_client("fe80::1%eth0"));
    assert!(!private_client("8.8.8.8"));
    assert!(!private_client("garbage"));
    let world = world("setup", "signin").unwrap();
    let answer = world.signin.answer(request(
        json!({"op": "setup", "token": "ABC", "password": "x".repeat(300),
        "client": "8.8.8.8", "ua": "u"}),
    ));
    assert_eq!(answer.status, 403);
}

#[test]
fn user_names_follow_python() {
    assert!(is_user_name("anna.b-c_d"));
    assert!(!is_user_name(".anna"));
    assert!(!is_user_name(&"a".repeat(65)));
    assert!(!is_user_name("an na"));
}
