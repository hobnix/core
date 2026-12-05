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

fn list<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v[key].as_array().expect(key)
}

fn text(v: &Value) -> &str {
    v.as_str().expect("a text")
}

#[test]
fn session_hash_sid_and_csrf() {
    let v = vectors();
    for case in list(&v, "session") {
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
    let v = vectors();
    for case in list(&v, "api_token") {
        let hexed = text(&case["bytes"]);
        let mut bytes = [0u8; 32];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = u8::from_str_radix(hexed.get(i * 2..i * 2 + 2).expect("two hex digits"), 16)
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
    let v = vectors();
    for case in list(&v, "actor") {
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
    let v = vectors();
    for case in list(&v, "role_need") {
        let words: Vec<&str> = list(case, "words").iter().map(text).collect();
        assert_eq!(table.need(&words).word(), text(&case["need"]), "{case}");
        let row = table.best(&words).map(|(_, row)| row.join(" "));
        assert_eq!(row.as_deref(), case["row"].as_str(), "{case}");
    }
    assert_eq!(RoleTable::parse("").need(&["ct", "list"]), Role::Admin);
}

#[test]
fn session_roles_and_token_sets() {
    let v = vectors();
    for case in list(&v, "session_role") {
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
        let want: Vec<&str> = list(&v, key).iter().map(text).collect();
        assert_eq!(set, want.as_slice(), "{key}");
    }
    assert!(role_ok(Role::Admin, Role::Viewer) && !role_ok(Role::Viewer, Role::AppManager));
}

#[test]
fn token_checks_say_the_python_sentences() {
    let v = vectors();
    for case in list(&v, "token_check") {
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
    let v = vectors();
    for case in list(&v, "session_life") {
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
        let f = |k: &str| case[k].as_f64().expect(k);
        let live = rec.is_live(
            f("now"),
            f("idle"),
            f("max_age"),
            case["locked"].as_bool().expect("locked"),
        );
        assert_eq!(live, case["live"].as_bool().expect("live"), "{case}");
    }
}

#[test]
fn the_files_of_python_load_and_keep_their_keys() {
    let v = vectors();
    let sessions: Value = serde_json::from_str(text(&v["session_file"])).expect("sessions.json");
    for (key, row) in sessions.as_object().expect("an object") {
        let rec: SessionRecord = serde_json::from_value(row.clone()).expect("a session row");
        assert_eq!(&serde_json::to_value(&rec).expect("json"), row, "{key}");
    }
    let tokens: Value = serde_json::from_str(text(&v["token_file"])).expect("api-tokens.json");
    for row in list(&tokens, "tokens") {
        let rec: TokenRecord = serde_json::from_value(row.clone()).expect("a token row");
        assert!(rec.scopes.is_empty());
        let mut back = serde_json::to_value(&rec).expect("json");
        assert_eq!(
            back.as_object_mut().and_then(|o| o.remove("scopes")),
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
