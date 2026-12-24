//! The rows of a preset: the options of its `[machine]` and `[settings]` tables, in the order of the file, as scripts/preset.py `rows` prints
//! them (`literal` for machine.toml, the text itself or `json.dumps` for a setting), and whether each is set already (`machine_has`,
//! `setting_get` of the plan).
//!
//! What the script lets through and this refuses (`preset.unreadable`): a float that Python and Rust would write differently (an exponent,
//! `inf`, `nan`), a date, a setting that is not a text, a flag or a whole number, a setting text that holds a line break.

use super::plan::PresetRefusal;
use crate::system::Host;
use crate::{Error, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use toml::{Table, Value};

/// One option of a preset.
pub(super) struct Row {
    /// The name of the option.
    pub(super) key: String,
    /// The value as the plan shows it and a start writes it.
    pub(super) value: String,
    /// True for an option of machine.toml, false for a runtime setting.
    pub(super) in_machine: bool,
}

impl Row {
    /// Whether the option is set already: a key of machine.toml that is there (not commented out), a setting with a value.
    pub(super) fn is_set(&self, host: &Host) -> Result<bool> {
        if self.in_machine {
            let text = host.machine().current_text()?;
            let table = text
                .as_deref()
                .and_then(|text| text.replace("\r\n", "\n").parse::<Table>().ok());
            return Ok(table.is_some_and(|table| table.contains_key(&self.key)));
        }
        Ok(host
            .parts()
            .setting(&self.key)?
            .is_some_and(|value| !value.is_empty()))
    }
}

fn unreadable() -> Error {
    PresetRefusal::Unreadable.refused("the preset could not be read")
}

/// The title of the plan: `title_en`, else `title`, else the name. None when one of them is not a text.
pub(super) fn title(table: &Table, name: &str) -> Option<String> {
    if let Some(recipes) = table.get("recipes") {
        let list = recipes.as_array()?;
        list.iter().all(Value::is_str).then_some(())?;
    }
    if let Some(english) = table.get("title_en") {
        let text = english.as_str()?;
        if !text.is_empty() {
            return Some(text.to_string());
        }
    }
    match table.get("title") {
        None => Some(name.to_string()),
        Some(value) => value.as_str().map(str::to_string),
    }
}

#[derive(Deserialize)]
struct Items {
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    key: String,
    store: String,
}

/// The store (`machine` or `settings`) of every option of the schema.
fn stores(host: &Host) -> Result<BTreeMap<String, String>> {
    let text = host.machine().items_text()?.ok_or_else(unreadable)?;
    let items: Items = serde_json::from_str(&text).map_err(|_cause| unreadable())?;
    Ok(items
        .items
        .into_iter()
        .map(|item| (item.key, item.store))
        .collect())
}

/// The rows of the preset: machine.toml first, then the settings, each in the order of the file.
pub(super) fn rows(table: &Table, host: &Host) -> Result<Vec<Row>> {
    let stores = stores(host)?;
    let mut rows = Vec::new();
    for (name, in_machine) in [("machine", true), ("settings", false)] {
        let options = match table.get(name) {
            None => continue,
            Some(Value::Table(options)) => options,
            Some(_) => return Err(unreadable()),
        };
        for (key, value) in options {
            // the option must be one of the schema, in the table of its store
            let store = stores.get(key).ok_or_else(unreadable)?;
            if (store == "settings") == in_machine {
                return Err(unreadable());
            }
            let value = if in_machine {
                literal(value)
            } else {
                setting_text(value)
            };
            rows.push(Row {
                key: key.clone(),
                value: value.ok_or_else(unreadable)?,
                in_machine,
            });
        }
    }
    Ok(rows)
}

/// `literal` of scripts/preset.py: a value as a line of machine.toml holds it.
fn literal(value: &Value) -> Option<String> {
    Some(match value {
        Value::Boolean(flag) => flag.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Float(number) => float_text(*number)?,
        Value::String(text) => serde_json::to_string(text).ok()?,
        Value::Array(items) => {
            let parts: Option<Vec<String>> = items.iter().map(literal).collect();
            format!("[{}]", parts?.join(", "))
        }
        Value::Table(table) => {
            let parts: Option<Vec<String>> = table
                .iter()
                .map(|(key, item)| literal(item).map(|text| format!("{key} = {text}")))
                .collect();
            format!("{{ {} }}", parts?.join(", "))
        }
        Value::Datetime(_) => return None,
    })
}

/// `str(x)` of Python for a float, where Rust writes the same: not an exponent, not infinite, not `nan`.
fn float_text(number: f64) -> Option<String> {
    let size = number.abs();
    (number.is_finite() && (size == 0.0 || (1e-4..1e16).contains(&size)))
        .then(|| format!("{number:?}"))
}

/// A setting as the script writes it: a text as it is, a flag and a whole number as `json.dumps` does.
fn setting_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.contains(['\n', '\r']) => Some(text.clone()),
        Value::Boolean(flag) => Some(flag.to_string()),
        Value::Integer(number) => Some(number.to_string()),
        Value::String(_)
        | Value::Float(_)
        | Value::Array(_)
        | Value::Table(_)
        | Value::Datetime(_) => None,
    }
}
