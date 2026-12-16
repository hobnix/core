//! `POST /api/unlock` on the daemon: every gate by name, the throttle and the sentences, with a stand-in `hs` that reads the passphrase.

use super::*;
use crate::web_socket::auth::{AuthSettings, Signin};
use crate::web_socket::page::{PagePlaces, now_seconds};
use hobnix_core::api::socket::Presented;
use hobnix_core::auth::{csrf_for, session_hash};
use hobnix_core::log::Level;
use hobnix_core::system::Config;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

struct Locked {
    folder: PathBuf,
    signin: Signin,
}

impl Drop for Locked {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).unwrap_or_default();
    }
}

/// An `hs` that takes the passphrase on its input: `right` unlocks, `slow` takes a second, anything else does not open the vault; it
/// always repeats what it was given.
const FAKE_HS: &str = "#!/bin/sh\nread line\ncase \"$line\" in\n  right) echo 'unlocked'; exit 0;;\n  slow) sleep 1; echo 'unlocked'; exit 0;;\n  *) echo \"The vault did not open: $line\"; exit 1;;\nesac\n";

fn locked(name: &str, is_locked: bool) -> Locked {
    let folder = std::env::temp_dir().join(format!("hobnixd-unlock-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&folder).unwrap_or_default();
    std::fs::create_dir_all(folder.join("settings")).unwrap();
    std::fs::write(folder.join("settings/webRustRoutes"), "signin").unwrap();
    std::fs::write(folder.join("sys-roles.tsv"), "# words\trole\n").unwrap();
    if is_locked {
        std::fs::write(folder.join("locked"), "").unwrap();
    }
    let hs = folder.join("fake-hs");
    std::fs::write(&hs, FAKE_HS).unwrap();
    std::fs::set_permissions(&hs, std::fs::Permissions::from_mode(0o755)).unwrap();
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
            "HS_WEB_FAIL_DELAY" => Some("0".to_owned()),
            _ => None,
        }
    };
    let path = std::env::var("PATH").unwrap_or_default();
    let config = Config::from_variables([
        ("PATH", path),
        ("HS_WEB_HS", hs.display().to_string()),
        ("HS_WEB_UNLOCK_IN_UNIT", "0".to_owned()),
    ]);
    let signin = Signin::start(
        AuthSettings::from_vars(vars),
        PagePlaces::from_vars(vars, &folder),
        config,
        Journal::new(Level::Error),
    )
    .expect("signin");
    Locked { folder, signin }
}

fn rest() -> RestStore {
    RestStore::new(
        RestSettings::from_vars(|_| Some(String::new())),
        Journal::new(Level::Error),
    )
}

fn unlock(token: &str, csrf: &str, passphrase: Option<&str>) -> RestRequest {
    RestRequest {
        credential: serde_json::from_value(json!({"kind": "cookie", "token": token, "csrf": csrf}))
            .expect("credential"),
        client: "192.168.1.5".to_owned(),
        route: RestRoute::Unlock {
            passphrase: passphrase.and_then(Presented::new),
        },
    }
}

fn typed(world: &Locked, passphrase: &str) -> (u16, Value) {
    let request = unlock("anna-token", &csrf_for("anna-token"), Some(passphrase));
    match rest().answer(&world.signin, &request) {
        ChangeOutcome::Answer { code, body } => (code, body),
        ChangeOutcome::Refused { .. } => panic!("refused"),
    }
}

fn refused_status(outcome: &ChangeOutcome) -> Option<u16> {
    match outcome {
        ChangeOutcome::Refused {
            refusal: hobnix_core::api::socket::AuthOutcome::Refused { status, .. },
        } => Some(*status),
        ChangeOutcome::Answer { .. } | ChangeOutcome::Refused { .. } => None,
    }
}

#[test]
fn no_session_a_bad_csrf_token_and_a_viewer_are_refused_before_the_passphrase_is_looked_at() {
    let world = locked("gates", true);
    let store = rest();
    let nobody = store.answer(&world.signin, &unlock("nobody", "x", Some("right")));
    assert_eq!(refused_status(&nobody), Some(401));
    let forged = store.answer(
        &world.signin,
        &unlock("anna-token", "forged", Some("right")),
    );
    assert_eq!(refused_status(&forged), Some(403));
    let viewer = store.answer(
        &world.signin,
        &unlock("vera-token", &csrf_for("vera-token"), Some("right")),
    );
    assert_eq!(
        refused_status(&viewer),
        Some(403),
        "only an admin has a row for unlock"
    );
}

#[test]
fn a_passphrase_is_one_line_of_up_to_256_characters() {
    let world = locked("shape", true);
    let long = "x".repeat(257);
    let fine = "\u{e9}".repeat(256);
    for bad in [
        None,
        Some(""),
        Some(long.as_str()),
        Some("a\nb"),
        Some("a\u{7f}"),
        Some("tab\there"),
    ] {
        let request = unlock("anna-token", &csrf_for("anna-token"), bad);
        let outcome = rest().answer(&world.signin, &request);
        assert_eq!(
            outcome,
            ChangeOutcome::Answer {
                code: 400,
                body: json!({"status": "failed", "reason": "Enter the passphrase (one line, up to 256 characters)."})
            },
            "{bad:?}"
        );
    }
    // 256 characters of two bytes each are fine: the limit counts characters
    assert_eq!(
        typed(&world, &fine).0,
        422,
        "it is a passphrase, and the vault does not open for it"
    );
}

#[test]
fn an_unlocked_storage_is_a_409() {
    let world = locked("not-locked", false);
    assert_eq!(
        typed(&world, "right"),
        (
            409,
            json!({"status": "failed", "reason": "The storage is not locked."})
        )
    );
}

#[test]
fn the_right_passphrase_unlocks_and_the_wrong_one_is_a_422_that_never_repeats_it() {
    let world = locked("answers", true);
    let (code, body) = typed(&world, "right");
    assert_eq!(
        (code, body),
        (
            200,
            json!({"status": "ok", "reason": "Unlocked. The services are starting."})
        )
    );
    let (wrong, said) = typed(&world, "hunter2");
    assert_eq!(
        (wrong, &said["status"], &said["reason"]),
        (422, &json!("failed"), &json!("Wrong passphrase."))
    );
    assert!(!said.to_string().contains("hunter2"));
}

#[test]
fn five_wrong_passphrases_lock_the_address_for_a_while_and_a_right_one_clears_the_count() {
    let world = locked("throttle", true);
    for _ in 0..4 {
        assert_eq!(typed(&world, "wrong").0, 422);
    }
    // a right passphrase in between clears the count
    assert_eq!(typed(&world, "right").0, 200);
    for _ in 0..5 {
        assert_eq!(typed(&world, "wrong").0, 422);
    }
    let (code, body) = typed(&world, "right");
    assert_eq!(code, 429, "{body}");
    assert_eq!(body["status"], "failed");
    let wait = body["retry_after"].as_u64().expect("seconds");
    assert!((1..=30).contains(&wait), "{wait}");
    assert_eq!(
        body["reason"],
        format!("Too many tries. Wait {wait} seconds.")
    );
}

#[test]
fn a_second_unlock_while_one_runs_is_busy() {
    let world = locked("busy", true);
    std::thread::scope(|scope| {
        let slow = scope.spawn(|| typed(&world, "slow"));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(
            typed(&world, "right"),
            (
                409,
                json!({"status": "busy", "reason": "An unlock is already running."})
            )
        );
        assert_eq!(slow.join().unwrap().0, 200);
    });
}
