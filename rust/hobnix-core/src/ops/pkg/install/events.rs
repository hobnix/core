//! The events file of a package (`rows` and `tsv_text` of `scripts/lib/pkg_events.py`): one line per `[[events]]` table of its manifest.
//! The manifest was checked before (`pkg.py stage-check`).

use toml::{Table, Value};

const DEFAULT_RETENTION: &str = "audit";

/// The text of the events file; None when the package declares no events.
pub(super) fn text(package: &str, manifest: &Table) -> Option<String> {
    let events = manifest.get("events").and_then(Value::as_array)?;
    if events.is_empty() {
        return None;
    }
    let mut text = format!(
        "# Events of the package {package} (written by hs pkg from its package.toml [[events]]; never edit by hand). \
         scripts/lib/pkg_events.py\n# kind\tlevel\tpayload keys\tlabel\ticon\tmeaning\tcategory\tpriority\ttitle\tmessage\n"
    );
    for event in events.iter().filter_map(Value::as_table) {
        text.push_str(&row(package, event).join("\t"));
        text.push('\n');
    }
    Some(text)
}

fn row(package: &str, event: &Table) -> [String; 11] {
    let notify = event.get("notify").and_then(Value::as_table);
    let of = |table: Option<&Table>, key: &str, missing: &str| {
        table
            .and_then(|table| table.get(key))
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .unwrap_or(missing)
            .to_string()
    };
    let said = |key: &str, missing: &str| of(Some(event), key, missing);
    let payload: Vec<&str> = event
        .get("payload")
        .and_then(Value::as_array)
        .map(|keys| keys.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let payload = if payload.is_empty() {
        "-".to_string()
    } else {
        payload.join(",")
    };
    [
        format!("pkg.{package}.{}", said("kind", "")),
        said("level", ""),
        payload,
        said("label", ""),
        said("icon", "-"),
        said("meaning", ""),
        of(notify, "category", "-"),
        of(notify, "priority", "-"),
        of(notify, "title", "-"),
        of(notify, "message", "-"),
        said("retention", DEFAULT_RETENTION),
    ]
}
