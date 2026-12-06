//! Bearer tokens, the role of each row and the audit actor (#1430 step 4b), with the answers of web-serve.py.

use super::*;
use hobnix_core::api::socket::{AuthOutcome, AuthRequest};
use hobnix_core::auth::{ApiToken, Role, token_hash, token_id};

pub(super) const DAY: i64 = 86_400;

pub(super) fn now() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs(),
    )
    .unwrap()
}

pub(super) fn api_token(seed: u8) -> String {
    ApiToken::from_random([seed; 32]).expose().to_owned()
}

/// Writes the token file with one row per `(token, owner, role, expires)`.
pub(super) fn tokens(world: &World, rows: &[(&str, &str, &str, i64)]) {
    let rows: Vec<Value> = rows
        .iter()
        .map(|(token, owner, role, expires)| {
            json!({"id": token_id(token), "name": format!("n{}", token_id(token)), "owner": owner,
                   "realm": "local", "role": role, "hash": token_hash(token), "created": now() - DAY,
                   "expires": expires})
        })
        .collect();
    fs::write(
        world.folder.join("api-tokens.json"),
        json!({"tokens": rows}).to_string(),
    )
    .unwrap();
}

fn ask(
    world: &World,
    credential: Value,
    words: &[&str],
    change: bool,
    client: &str,
) -> AuthOutcome {
    let mut line = json!({"client": client, "words": words, "change": change});
    line["credential"] = credential;
    let request: AuthRequest = serde_json::from_value(line).unwrap();
    world.signin.check(&request)
}

fn bearer(token: &str) -> Value {
    json!({"kind": "bearer", "header": format!("Bearer {token}")})
}

fn refusal(outcome: &AuthOutcome) -> (u16, &str, Option<u64>, bool) {
    match outcome {
        AuthOutcome::Refused {
            status,
            error,
            retry_after,
            bearer,
            ..
        } => (*status, error.as_str(), *retry_after, *bearer),
        AuthOutcome::Allowed { .. } => panic!("allowed: {outcome:?}"),
    }
}

#[test]
fn a_token_runs_with_the_lower_role_and_names_itself_in_the_audit() {
    let world = world("token-ok", "signin").unwrap();
    let token = api_token(7);
    tokens(&world, &[(&token, "adminuser", "app-manager", now() + DAY)]);
    let outcome = ask(
        &world,
        bearer(&token),
        &["ct", "restart", "web"],
        true,
        "10.0.0.2",
    );
    let id = token_id(&token);
    assert_eq!(
        outcome,
        AuthOutcome::Allowed {
            user: "adminuser".to_owned(),
            realm: "local".to_owned(),
            role: Role::AppManager,
            actor: format!("adminuser_via_token_{id}"),
        }
    );
    // a token never gets the token rows, and changes only its areas, whatever its role
    for (words, change) in [
        (&["token", "list"][..], false),
        (&["system", "reboot"][..], true),
    ] {
        let refused = ask(&world, bearer(&token), words, change, "10.0.0.2");
        assert_eq!(
            refusal(&refused),
            (403, "A token cannot use this.", None, false)
        );
        assert!(matches!(
            refused,
            AuthOutcome::Refused {
                required: Some(Role::Admin),
                role: Some(Role::AppManager),
                ..
            }
        ));
    }
}

#[test]
fn refused_tokens_answer_as_python() {
    let world = world("token-bad", "signin").unwrap();
    let (good, old, orphan) = (api_token(1), api_token(2), api_token(3));
    tokens(
        &world,
        &[
            (&good, "adminuser", "admin", now() + DAY),
            (&old, "adminuser", "admin", now() - 1),
            (&orphan, "someone", "admin", now() + DAY),
        ],
    );
    let wrong = format!("{}{}", good.get(..11).unwrap(), "A".repeat(35));
    let cases = [
        ("Bearer nope".to_owned(), "That is not a token."),
        (format!("Bearer {wrong}"), "That token is not valid."),
        (format!("Bearer {old}"), "That token has expired."),
        (
            format!("bearer  {orphan} "),
            "The owner of that token can no longer sign in.",
        ),
    ];
    for (i, (header, text)) in cases.iter().enumerate() {
        let credential = json!({"kind": "bearer", "header": header});
        let outcome = ask(
            &world,
            credential,
            &["ct", "list"],
            false,
            &format!("10.0.1.{i}"),
        );
        assert_eq!(refusal(&outcome), (401, *text, None, true));
    }
    let argv = fs::read_to_string(world.folder.join("argv")).unwrap_or_default();
    assert!(!argv.contains("hn_"), "{argv}");
}

#[test]
fn the_address_and_the_token_id_are_throttled() {
    let world = world("token-limit", "signin").unwrap();
    let token = api_token(4);
    tokens(&world, &[(&token, "adminuser", "admin", now() + DAY)]);
    for _ in 0..5 {
        ask(&world, bearer("hn_short"), &[], false, "10.0.2.1");
    }
    let locked = ask(&world, bearer(&token), &[], false, "10.0.2.1");
    assert_eq!(
        refusal(&locked),
        (429, "Too many tries. Wait 30 seconds.", Some(30), false)
    );
    let wrong = format!("{}{}", token.get(..11).unwrap(), "B".repeat(35));
    for i in 0..60 {
        ask(&world, bearer(&wrong), &[], false, &format!("10.0.3.{i}"));
    }
    let id_locked = ask(&world, bearer(&token), &[], false, "10.0.4.1");
    assert_eq!(
        refusal(&id_locked),
        (
            429,
            "Too many wrong tries for this token. Wait 300 seconds.",
            Some(300),
            true
        )
    );
}

#[test]
fn a_revoked_token_ends_at_the_next_request() {
    let world = world("token-revoke", "signin").unwrap();
    let (token, other) = (api_token(5), api_token(6));
    tokens(&world, &[(&token, "adminuser", "viewer", now() + DAY)]);
    let first = ask(&world, bearer(&token), &["ct", "list"], false, "10.0.5.1");
    assert!(matches!(
        first,
        AuthOutcome::Allowed {
            role: Role::Viewer,
            ..
        }
    ));
    tokens(&world, &[(&other, "adminuser", "admin", now() + DAY)]);
    let after = ask(&world, bearer(&token), &["ct", "list"], false, "10.0.5.1");
    assert_eq!(
        refusal(&after),
        (401, "That token is not valid.", None, true)
    );
}

#[test]
fn a_viewer_session_is_refused_an_admin_row() {
    let world = world("token-viewer", "signin").unwrap();
    let cookie = token(&login(&world, "domain", "anna", PASSWORD));
    let session = json!({"kind": "cookie", "token": cookie});
    let read = ask(
        &world,
        session.clone(),
        &["ct", "list"],
        false,
        "192.168.1.5",
    );
    assert!(
        matches!(read, AuthOutcome::Allowed { role: Role::Viewer, ref actor, .. } if actor == "HOME_anna")
    );
    let csrf = hobnix_core::auth::csrf_for(&cookie);
    let with_csrf = json!({"kind": "cookie", "token": cookie, "csrf": csrf});
    let admin = ask(
        &world,
        with_csrf,
        &["system", "reboot"],
        true,
        "192.168.1.5",
    );
    assert_eq!(
        refusal(&admin),
        (
            403,
            "Your role (viewer) may not do this. It needs admin.",
            None,
            false
        )
    );
    assert!(matches!(
        admin,
        AuthOutcome::Refused {
            required: Some(Role::Admin),
            role: Some(Role::Viewer),
            ..
        }
    ));
    let no_row = ask(
        &world,
        session.clone(),
        &["nothing", "here"],
        false,
        "192.168.1.5",
    );
    assert_eq!(refusal(&no_row).0, 403);
    let forged = ask(&world, session, &["ct", "list"], true, "192.168.1.5");
    assert_eq!(refusal(&forged), (403, "csrf", None, false));
    let gone = ask(
        &world,
        json!({"kind": "cookie", "token": "x"}),
        &[],
        false,
        "192.168.1.5",
    );
    assert_eq!(refusal(&gone), (401, "not signed in", None, false));
}
