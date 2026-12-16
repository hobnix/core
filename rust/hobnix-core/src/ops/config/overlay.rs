//! The options of the installed capability packages (`schema.overlay.json`), as `overlay_items` of scripts/config-list.py takes them.

use super::{ListedOption, clean, help_text, rule_of};
use crate::{Error, Result};
use serde_json::Value as Json;
use toml::Value;

/// The options of the installed capability packages, as `overlay_items` of scripts/config-list.py takes them. A file that is not there or not
/// JSON has none. The script ends with a Python error (exit code 1) on JSON that is not an object, on `items` that is anything but a list
/// (an empty text, list or object excepted) and on an entry of the list that is not an object; so does this.
pub(super) fn overlay_options(file: Option<&str>) -> Result<Vec<ListedOption>> {
    let Some(document) = file.and_then(|text| serde_json::from_str::<Json>(text).ok()) else {
        return Ok(Vec::new());
    };
    let Json::Object(members) = &document else {
        return Err(unusable_overlay());
    };
    let items = match members.get("items") {
        None => return Ok(Vec::new()),
        Some(Json::Array(items)) => items,
        Some(Json::String(text)) if text.is_empty() => return Ok(Vec::new()),
        Some(Json::Object(inner)) if inner.is_empty() => return Ok(Vec::new()),
        Some(_) => return Err(unusable_overlay()),
    };
    let mut options = Vec::new();
    for item in items {
        if !item.is_object() {
            return Err(unusable_overlay());
        }
        options.extend(overlay_option(item));
    }
    Ok(options)
}

fn unusable_overlay() -> Error {
    Error::failed("schema.overlay.json is not a list of options")
}

/// One option of an installed package; none when it has no line to show or no key.
fn overlay_option(item: &Json) -> Option<ListedOption> {
    let store = text_field(item, "store").unwrap_or("machine");
    // an option without a default that lives in machine.toml has no line to show
    if item.get("default").is_none() && store == "machine" {
        return None;
    }
    Some(ListedOption {
        section: format!(
            "Package {}",
            text_field(item, "capability").unwrap_or_default()
        ),
        key: text_field(item, "key")?.to_string(),
        example: item
            .get("default")
            .map_or_else(|| Value::String(String::new()), to_toml),
        help: match item.get("doc") {
            Some(doc) => help_text(doc.as_str().unwrap_or_default()),
            None => clean(text_field(item, "description").unwrap_or_default()),
        },
        settable: truthy(item.get("settable")),
        secret: truthy(item.get("secret")),
        store: store.to_string(),
        legacy: text_field(item, "legacy").unwrap_or_default().to_string(),
        rule: rule_of(
            item.get("choices")
                .and_then(Json::as_array)
                .map_or(&[][..], Vec::as_slice),
            item.get("min"),
            text_field(item, "pattern"),
            text_field(item, "hint"),
        ),
    })
}

fn text_field<'a>(item: &'a Json, name: &str) -> Option<&'a str> {
    item.get(name).and_then(Json::as_str)
}

/// `bool(x)` of Python for a value that came from JSON.
fn truthy(value: Option<&Json>) -> bool {
    match value {
        None | Some(Json::Null) => false,
        Some(Json::Bool(flag)) => *flag,
        Some(Json::Number(number)) => number.as_f64().is_some_and(|float| float != 0.0),
        Some(Json::String(text)) => !text.is_empty(),
        Some(Json::Array(items)) => !items.is_empty(),
        Some(Json::Object(members)) => !members.is_empty(),
    }
}

/// A default of an installed package, which is a text of a Nix expression, as the value it would be.
fn to_toml(value: &Json) -> Value {
    match value {
        Json::Bool(flag) => Value::Boolean(*flag),
        Json::Number(number) => number.as_i64().map_or_else(
            || Value::Float(number.as_f64().unwrap_or_default()),
            Value::Integer,
        ),
        Json::String(text) => Value::String(text.clone()),
        Json::Array(items) => Value::Array(items.iter().map(to_toml).collect()),
        Json::Object(members) => Value::Table(
            members
                .iter()
                .map(|(name, item)| (name.clone(), to_toml(item)))
                .collect(),
        ),
        Json::Null => Value::String(String::new()),
    }
}
