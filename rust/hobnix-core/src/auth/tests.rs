//! The vectors of tests/fixtures/web-signin/vectors.json (written from the Python code, #1430 step 0), byte for byte.

mod counters;
mod setup_code;

use super::*;
use serde_json::Value;

fn vectors() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/web-signin/vectors.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).expect("vectors.json"))
        .expect("vectors are JSON")
}

fn list<'a>(fixture: &'a Value, key: &str) -> &'a Vec<Value> {
    fixture[key].as_array().expect(key)
}

fn text(fixture: &Value) -> &str {
    fixture.as_str().expect("a text")
}

#[test]
fn session_hash_sid_and_csrf() {
    let fixture = vectors();
    for case in list(&fixture, "session") {
        let token = text(&case["token"]);
        assert_eq!(session_hash(token), text(&case["hash"]), "{case}");
        assert_eq!(sid(token), text(&case["sid"]), "{case}");
        assert_eq!(csrf_for(token), text(&case["csrf"]), "{case}");
        assert!(csrf_ok(token, text(&case["csrf"])));
        assert!(!csrf_ok(token, "x"));
    }
}

#[test]
fn api_token_id_and_hash() {
    let fixture = vectors();
    for case in list(&fixture, "api_token") {
        let hexed = text(&case["bytes"]);
        let mut bytes = [0u8; 32];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(hexed.get(i * 2..i * 2 + 2).expect("two hex digits"), 16)
                .expect("hex");
        }
        let token = ApiToken::from_random(bytes);
        assert_eq!(token.expose(), text(&case["token"]));
        assert!(token::is_token(token.expose()));
        assert_eq!(token_id(token.expose()), text(&case["id"]));
        assert_eq!(token_hash(token.expose()), text(&case["hash"]));
        assert!(!format!("{token:?}").contains("hn_"));
    }
}

#[test]
fn actor_names() {
    let fixture = vectors();
    for case in list(&fixture, "actor") {
        assert_eq!(actor_name(text(&case["in"])), text(&case["out"]), "{case}");
    }
    let token = Actor::Token {
        owner: "HOME_anna".into(),
        id: "abcdEF12".into(),
    };
    assert_eq!(token.audit_name(), "HOME_anna_via_token_abcdEF12");
}

#[test]
fn role_needs_of_the_real_table() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/lib/sys-roles.tsv"
    );
    let table = RoleTable::parse(&std::fs::read_to_string(path).expect("sys-roles.tsv"));
    let fixture = vectors();
    for case in list(&fixture, "role_need") {
        let words: Vec<&str> = list(case, "words").iter().map(text).collect();
        assert_eq!(table.need(&words).word(), text(&case["need"]), "{case}");
        let row = table.best(&words).map(|(_, row)| row.join(" "));
        assert_eq!(row.as_deref(), case["row"].as_str(), "{case}");
    }
    assert_eq!(RoleTable::parse("").need(&["ct", "list"]), Role::Admin);
}

#[test]
fn session_roles_and_token_sets() {
    let fixture = vectors();
    for case in list(&fixture, "session_role") {
        assert_eq!(
            Role::from_session(case["in"].as_str()).word(),
            text(&case["out"]),
            "{case}"
        );
    }
    for (key, set) in [
        ("token_denied", TOKEN_DENIED),
        ("token_change_allowed", TOKEN_CHANGE_ALLOWED),
        ("token_change_denied", TOKEN_CHANGE_DENIED),
    ] {
        let want: Vec<&str> = list(&fixture, key).iter().map(text).collect();
        assert_eq!(set, want.as_slice(), "{key}");
    }
    assert!(role_ok(Role::Admin, Role::Viewer) && !role_ok(Role::Viewer, Role::AppManager));
}

#[test]
fn token_checks_say_the_python_sentences() {
    let fixture = vectors();
    for case in list(&fixture, "token_check") {
        let got = token::check_request(
            text(&case["name"]),
            text(&case["owner"]),
            text(&case["realm"]),
            text(&case["role"]),
            case["days"].as_i64().expect("days"),
            case["cap"].as_str(),
        );
        assert_eq!(got.err().as_deref(), case["refusal"].as_str(), "{case}");
    }
}

#[test]
fn session_life() {
    let fixture = vectors();
    for case in list(&fixture, "session_life") {
        let rec = SessionRecord {
            user: "u".into(),
            realm: text(&case["realm"]).into(),
            role: None,
            created: case["created"].as_f64().expect("created"),
            seen: case["seen"].as_f64().expect("seen"),
            ip: String::new(),
            ua: String::new(),
            fp: None,
        };
        let number = |key: &str| case[key].as_f64().expect(key);
        let live = rec.is_live(
            number("now"),
            number("idle"),
            number("max_age"),
            case["locked"].as_bool().expect("locked"),
        );
        assert_eq!(live, case["live"].as_bool().expect("live"), "{case}");
    }
}

#[test]
fn the_files_of_python_load_and_keep_their_keys() {
    let fixture = vectors();
    let sessions: Value =
        serde_json::from_str(text(&fixture["session_file"])).expect("sessions.json");
    for (key, row) in sessions.as_object().expect("an object") {
        let rec: SessionRecord = serde_json::from_value(row.clone()).expect("a session row");
        assert_eq!(&serde_json::to_value(&rec).expect("json"), row, "{key}");
    }
    let tokens: Value =
        serde_json::from_str(text(&fixture["token_file"])).expect("api-tokens.json");
    for row in list(&tokens, "tokens") {
        let rec: TokenRecord = serde_json::from_value(row.clone()).expect("a token row");
        assert!(rec.scopes.is_empty());
        let mut back = serde_json::to_value(&rec).expect("json");
        assert_eq!(
            back.as_object_mut()
                .and_then(|object| object.remove("scopes")),
            Some(Value::Array(vec![]))
        );
        assert_eq!(&back, row);
    }
}

#[test]
fn secrets_are_never_in_debug() {
    let token = SessionToken::from_random([7; 32]);
    assert!(!format!("{token:?}").contains(token.expose()));
    let api = ApiToken::from_random([7; 32]);
    assert!(!format!("{api:?}").contains(api.expose()));
}
