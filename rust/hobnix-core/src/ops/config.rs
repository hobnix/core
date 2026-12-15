//! `config list`: every option of the schema with its current value, its default and its help. The lines are those of `hs sys config list`
//! (`list` of scripts/config-read.sh, which runs scripts/config-list.py), byte for byte (tests/config-list-rust.sh compares them).
//!
//! The options come from `config/items.gen.json`, which `schema-gen.py write` makes from `config/schema.toml` (ADR 0046 C3); the options
//! of the installed capability packages come from `schema.overlay.json`.

use super::pyformat::{clean, inline, is_py_space};
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};
use serde::Deserialize;
use serde_json::Value as Json;
use toml::{Table, Value};

#[cfg(test)]
mod tests;

/// The operation `config list`.
pub(crate) struct ConfigList;

/// The lines, each ended by a newline.
pub(crate) struct OptionRows(String);

impl SysLines for OptionRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// An option of `config/items.gen.json`.
#[derive(Deserialize)]
struct CoreOption {
    section: String,
    key: String,
    /// The line of the example that holds the option, without its `# `.
    value: String,
    doc: String,
    settable: bool,
    secret: bool,
    store: String,
    legacy: String,
}

#[derive(Deserialize)]
struct CoreOptions {
    items: Vec<CoreOption>,
}

/// An option as the listing needs it, from the schema or from an installed package.
struct ListedOption {
    section: String,
    key: String,
    example: Value,
    help: String,
    settable: bool,
    secret: bool,
    store: String,
    legacy: String,
}

/// The longest help text of a line.
const LONGEST_HELP: usize = 400;
/// The box-drawing double line of the section headers in the comment of an option.
const SECTION_RULE: &str = "═══";

impl Read for ConfigList {
    type Input = NoInput;
    type Output = OptionRows;

    const DECLARATION: Declaration = Declaration {
        name: "config list",
        summary: "Every option of machine.toml with its value, default and help",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<OptionRows> {
        let machine = host.machine();
        let values = machine_values(machine.current_text()?.as_deref())?;
        let items = machine.items_text()?.ok_or_else(|| {
            Error::missing(
                "config/items.gen.json is not there (python3 scripts/schema-gen.py write makes it)",
            )
        })?;
        let mut options = core_options(&items)?;
        options.extend(overlay_options(machine.overlay_text()?.as_deref())?);
        let mut lines = String::new();
        for option in &options {
            lines.push_str(&line(option, &values, host)?);
        }
        Ok(OptionRows(lines))
    }
}

/// The table of `machine.toml`, as `load_file` of scripts/machine-toml.py reads it (a file saved on Windows too); no file is no values.
fn machine_values(text: Option<&str>) -> Result<Table> {
    let Some(text) = text else {
        return Ok(Table::new());
    };
    text.replace("\r\n", "\n")
        .parse::<Table>()
        .map_err(|error| Error::missing(format!("machine.toml does not parse: {error}")))
}

fn core_options(text: &str) -> Result<Vec<ListedOption>> {
    let parsed: CoreOptions = serde_json::from_str(text)
        .map_err(|error| Error::failed(format!("config/items.gen.json cannot be read: {error}")))?;
    parsed
        .items
        .into_iter()
        .map(|option| {
            let example = option
                .value
                .parse::<Table>()
                .ok()
                .and_then(|table| table.get(&option.key).cloned())
                .ok_or_else(|| {
                    Error::failed(format!(
                        "config/items.gen.json: the value of {} is not TOML",
                        option.key
                    ))
                })?;
            Ok(ListedOption {
                section: option.section,
                key: option.key,
                example,
                help: help_text(&option.doc),
                settable: option.settable,
                secret: option.secret,
                store: option.store,
                legacy: option.legacy,
            })
        })
        .collect()
}

/// The options of the installed capability packages, as `overlay_items` of scripts/config-list.py takes them. A file that is not there or not
/// JSON has none. The script ends with a Python error (exit code 1) on JSON that is not an object, on `items` that is anything but a list
/// (an empty text, list or object excepted) and on an entry of the list that is not an object; so does this.
fn overlay_options(file: Option<&str>) -> Result<Vec<ListedOption>> {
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

/// The prose of the paragraph: its comment lines without the indented examples, on one line, at most 400 characters (`help_text`).
fn help_text(doc: &str) -> String {
    let prose: Vec<&str> = doc
        .split('\n')
        .map(|line| line.strip_prefix('#').unwrap_or(line))
        .filter(|text| {
            !text.trim_matches(is_py_space).is_empty()
                && !text.contains(SECTION_RULE)
                && !text.starts_with("  ")
        })
        .map(|text| text.trim_matches(is_py_space))
        .collect();
    clean(&prose.join(" ")).chars().take(LONGEST_HELP).collect()
}

/// The name of the kind of a value, as `kind` of the script has it.
fn kind(value: &Value) -> &'static str {
    match value {
        Value::Boolean(_) => "bool",
        Value::Integer(_) | Value::Float(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "list",
        Value::Table(_) | Value::Datetime(_) => "table",
    }
}

/// `show`: a flag as `true` or `false`, a text as it is, anything else as inline TOML (a date cannot be written: exit code 2, as the script).
fn show(value: &Value) -> Result<String> {
    match value {
        Value::Boolean(flag) => Ok(flag.to_string()),
        Value::String(text) => Ok(text.clone()),
        Value::Integer(_)
        | Value::Float(_)
        | Value::Array(_)
        | Value::Table(_)
        | Value::Datetime(_) => {
            inline(value).ok_or_else(|| Error::missing("a date or time cannot be shown"))
        }
    }
}

/// One line of the listing.
fn line(option: &ListedOption, values: &Table, host: &Host) -> Result<String> {
    let in_machine = option.store == "machine";
    let setting = if in_machine {
        None
    } else {
        host.parts()
            .setting_with_legacy(&option.key, &option.legacy)?
    };
    let (current, default) = if option.secret {
        let is_set = if in_machine {
            values.contains_key(&option.key)
        } else {
            setting.is_some()
        };
        (
            if is_set { "(set)" } else { "(not set)" }.to_string(),
            String::new(),
        )
    } else {
        let current = match values.get(&option.key) {
            Some(value) if in_machine => show(value)?,
            _ => setting.unwrap_or_default(),
        };
        (current, show(&option.example)?)
    };
    let columns = [
        option.section.as_str(),
        option.key.as_str(),
        &clean(&current),
        &clean(&default),
        kind(&option.example),
        &option.help,
        if option.settable { "yes" } else { "no" },
        &option.store,
    ];
    Ok(columns.join("\t") + "\n")
}
