//! The schemas of what a `sys` row prints (docs/api/sys.toml) and the lines of a plan or a start.

use serde_json::{Value, json};
use toml::Table;

const CHANGE_KEYS: [&str; 17] = [
    "status",
    "reason",
    "heading",
    "needs",
    "step",
    "note",
    "warn",
    "danger",
    "section",
    "text",
    "command",
    "confirm_name",
    "long",
    "option",
    "fix",
    "unit",
    "id",
];
/// `status<TAB>...` in scripts/*-change.sh (needs: exit 2); tests/openapi.sh cross-checks.
const STATUS: [&str; 5] = ["done", "needs", "ok", "refused", "started"];

/// Put `key` into a schema object.
pub(crate) fn set(schema: &mut Value, key: &str, value: Value) {
    if let Some(object) = schema.as_object_mut() {
        object.insert(key.to_string(), value);
    }
}

pub(crate) fn field() -> Value {
    json!({"$ref": "#/components/schemas/Field"})
}

pub(crate) fn text_of<'a>(shape: &'a Table, key: &str) -> Option<&'a str> {
    shape.get(key).and_then(toml::Value::as_str)
}

pub(crate) fn described(shape: &Table) -> bool {
    shape.contains_key("columns") || shape.contains_key("records")
}

fn column(name: &str, enums: Option<&toml::Value>) -> Value {
    let mut schema = field();
    set(&mut schema, "title", json!(name));
    if let Some(values) = enums {
        set(&mut schema, "enum", json!(values));
    }
    schema
}

pub(crate) fn row_of(items: &[Value]) -> Value {
    let count = items.len();
    json!({"type": "array", "prefixItems": items, "minItems": count, "maxItems": count})
}

/// The schema of a tsv output from a sys.toml entry (columns or records).
pub(crate) fn shape_schema(shape: &Table) -> Value {
    let enums = shape.get("enums").and_then(toml::Value::as_table);
    let of = |key: &str| enums.and_then(|table| table.get(key));
    let strings = |value: &toml::Value| -> Vec<String> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    };
    if let Some(columns) = shape.get("columns") {
        let items: Vec<Value> = strings(columns)
            .iter()
            .map(|name| column(name, of(name)))
            .collect();
        return json!({"type": "array", "items": row_of(&items)});
    }
    let options: Vec<Value> = shape
        .get("records")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .map(|(tag, fields)| {
            let mut items = vec![json!({"const": tag})];
            items.extend(
                strings(fields)
                    .iter()
                    .map(|name| column(name, of(&format!("{tag}.{name}")).or_else(|| of(name)))),
            );
            row_of(&items)
        })
        .collect();
    json!({"type": "array", "items": {"oneOf": options}})
}

pub(crate) fn change_lines() -> Vec<Value> {
    let mut lines: Vec<Value> = CHANGE_KEYS
        .iter()
        .map(|key| {
            let mut value = field();
            match *key {
                "status" => set(&mut value, "enum", json!(STATUS)),
                "long" => set(&mut value, "enum", json!(["yes", "no"])),
                "unit" => set(&mut value, "pattern", json!(r"^hs-[A-Za-z0-9@._-]{1,80}$")),
                _ => {}
            }
            row_of(&[json!({"const": key}), value])
        })
        .collect();
    let mut other = row_of(&[json!({"type": "string"}), field()]);
    set(
        &mut other,
        "x-hs-note",
        json!("see parse_change in scripts/web-serve.py"),
    );
    lines.push(other);
    lines
}
