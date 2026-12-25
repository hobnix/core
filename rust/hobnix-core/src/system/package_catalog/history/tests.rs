use super::*;
use serde_json::json;

fn row(version: &str) -> Value {
    json!({"version": version, "date": "2026-11-01T00:00:00Z", "commit": "a".repeat(40),
           "tree": format!("sha256:{}", "b".repeat(64)), "requires_core": ">=2", "path": "p", "yanked": false})
}

fn versions(entry: &Value) -> Vec<String> {
    older_versions(entry)
        .iter()
        .filter_map(|row| row.get("version").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

#[test]
fn rows_are_newest_first_once_each_and_below_the_current_one() {
    let entry = json!({"version": "2.0.0", "path": "p",
                       "versions": [row("1.2.0"), row("1.10.0"), row("1.2.0"), row("2.0.0"), row("3.0.0"), "x"]});
    assert_eq!(versions(&entry), ["1.10.0", "1.2.0"]);
}

#[test]
fn at_most_ten_rows_are_kept() {
    let rows: Vec<Value> = (0..30).map(|patch| row(&format!("1.0.{patch}"))).collect();
    let entry = json!({"version": "2.0.0", "path": "p", "versions": rows});
    assert_eq!(versions(&entry).len(), 10);
}

#[test]
fn an_upper_bound_below_the_level_or_of_another_kind_leaves_the_row_out() {
    for (high, is_kept) in [
        (json!(2), true),
        (json!(null), true),
        (json!(1), false),
        (json!(-1), false),
        (json!(2.5), false),
        (json!(true), false),
        (json!("3"), false),
        (json!(u64::MAX), true),
    ] {
        let mut old = row("1.0.0");
        old["requires_core_max"] = high.clone();
        let entry = json!({"version": "2.0.0", "path": "p", "versions": [old]});
        assert_eq!(versions(&entry).len() == 1, is_kept, "{high}");
    }
}

#[test]
fn a_date_in_another_shape_is_left_out() {
    assert_eq!(first_published(&json!({"date": "yesterday"})), None);
    assert_eq!(
        first_published(&json!({"date": "2026-11-01T00:00:00Z"})),
        Some("2026-11-01T00:00:00Z")
    );
}
