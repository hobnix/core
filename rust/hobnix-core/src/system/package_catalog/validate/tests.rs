use super::*;
use serde_json::json;

fn entry() -> Value {
    json!({
        "kind": "recipe", "version": "1.2.3", "commit": "a".repeat(40), "tree": format!("sha256:{}", "b".repeat(64)),
        "requires_core": ">=13", "path": "recipes/x", "yanked": false, "core": false, "needs": [],
        "meta": {"title": "X", "tags": [], "icon": "assets/0123456789abcdef.webp"}
    })
}

fn index(entry: &Value) -> Value {
    json!({
        "format": 1, "serial": 3, "generated": "2026-12-01T00:00:00Z", "expires": "2026-12-15T00:00:00Z",
        "repo": "official", "packages": {"x": entry}
    })
}

#[test]
fn a_good_index_has_no_problem() {
    assert_eq!(problems(&index(&entry())), Vec::<String>::new());
}

#[test]
fn unknown_fields_are_ignored() {
    let mut document = index(&entry());
    document["extra"] = json!(1);
    document["packages"]["x"]["binaries"] = json!("not checked here");
    assert!(problems(&document).is_empty());
}

#[test]
fn each_broken_field_is_found() {
    for (key, value) in [
        ("kind", json!("game")),
        ("version", json!("1.2")),
        ("commit", json!("abc")),
        ("tree", json!("sha256:zz")),
        ("requires_core", json!("13")),
        ("path", json!("../x")),
        ("yanked", json!("no")),
        ("needs", json!([1])),
        ("meta", json!(1)),
    ] {
        let mut broken = entry();
        broken[key] = value;
        assert!(!problems(&index(&broken)).is_empty(), "{key}");
    }
}

#[test]
fn the_document_is_checked() {
    for (key, value) in [
        ("format", json!(2)),
        ("serial", json!(-1)),
        ("generated", json!("yesterday")),
        ("expires", json!("2026-11-01T00:00:00Z")),
        ("repo", json!("core")),
        ("packages", json!([])),
    ] {
        let mut broken = index(&entry());
        broken[key] = value;
        assert!(!problems(&broken).is_empty(), "{key}");
    }
    assert!(!problems(&json!([])).is_empty());
}

#[test]
fn meta_needs_a_title_and_assets_of_the_right_shape() {
    let mut untitled = entry();
    untitled["meta"]["title"] = json!("");
    assert!(!problems(&index(&untitled)).is_empty());
    let mut shots = entry();
    shots["meta"]["screenshots"] = json!(["assets/x.png"]);
    assert!(!problems(&index(&shots)).is_empty());
}

#[test]
fn a_last_line_feed_is_accepted_as_python_does() {
    let mut document = index(&entry());
    document["repo"] = json!("official\n");
    assert!(problems(&document).is_empty());
}

#[test]
fn the_level_may_follow_the_sign_after_white_space() {
    assert!(is_match(REQUIRES, ">=13"));
    assert!(is_match(REQUIRES, ">=  13"));
    assert!(is_match(REQUIRES, ">=\u{3000}7"));
    assert!(!is_match(REQUIRES, ">=0"));
    assert!(!is_match(REQUIRES, ">="));
}
