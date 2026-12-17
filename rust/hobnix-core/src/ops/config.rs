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

mod apply;
mod check;
mod extra;
mod ipv4;
#[cfg(test)]
mod ipv4_tests;
mod layout;
#[cfg(test)]
mod layout_tests;
mod overlay;
mod prepare;
mod refusal;
mod set;
mod sync;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_apply;
#[cfg(test)]
mod tests_many;
#[cfg(test)]
mod tests_set;
#[cfg(test)]
mod tests_setting;
#[cfg(test)]
mod tests_sync;

pub(crate) use apply::ConfigApply;
pub use apply::SEPARATOR as APPLY_SEPARATOR;
pub use refusal::ConfigRefusal;
pub(crate) use set::ConfigSet;
pub(crate) use sync::ConfigSync;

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
    #[serde(default)]
    choices: Vec<Json>,
    min: Option<Json>,
    pattern: Option<String>,
    hint: Option<String>,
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
    rule: Rule,
}

/// What `hs config set` checks a value against (`rule` of scripts/schema-gen.py).
#[derive(Default)]
struct Rule {
    /// The allowed values, as Python's `str` writes them.
    choices: Vec<String>,
    /// The least value, as text.
    min: Option<String>,
    /// An extended regular expression the value must match.
    pattern: String,
    /// What a refusal says the value should be.
    hint: String,
}

/// `str(x)` of Python for a value that came from JSON.
fn python_text(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        Json::Bool(flag) => if *flag { "True" } else { "False" }.to_string(),
        Json::Null => "None".to_string(),
        Json::Number(_) | Json::Array(_) | Json::Object(_) => value.to_string(),
    }
}

/// The rule of an option from its members.
fn rule_of(
    choices: &[Json],
    min: Option<&Json>,
    pattern: Option<&str>,
    hint: Option<&str>,
) -> Rule {
    Rule {
        choices: choices.iter().map(python_text).collect(),
        min: min.map(python_text),
        pattern: pattern.unwrap_or_default().to_string(),
        hint: hint.unwrap_or_default().to_string(),
    }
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
        let mut lines = String::new();
        for option in &all_options(host)? {
            lines.push_str(&line(option, &values, host)?);
        }
        Ok(OptionRows(lines))
    }
}

/// Every option: those of the schema, then those of the installed capability packages.
fn all_options(host: &Host) -> Result<Vec<ListedOption>> {
    let machine = host.machine();
    let items = machine.items_text()?.ok_or_else(|| {
        Error::missing(
            "config/items.gen.json is not there (python3 scripts/schema-gen.py write makes it)",
        )
    })?;
    let mut options = core_options(&items)?;
    options.extend(overlay::overlay_options(
        machine.overlay_text()?.as_deref(),
    )?);
    Ok(options)
}

/// What `machine_get <key>` prints of a file: a flag as `true` or `false`, a text as it is, a list one item to a line, a number as Python
/// writes it, a table as JSON; without the line ends at its end (`$(...)`). None when the file does not parse or has no such option.
pub(super) fn machine_lines(text: &str, key: &str) -> Option<String> {
    let table = text.replace("\r\n", "\n").parse::<Table>().ok()?;
    let value = table.get(key)?;
    let lines = match value {
        Value::Array(items) => items.iter().map(scalar_line).collect::<Vec<_>>().join("\n"),
        single @ (Value::Boolean(_)
        | Value::String(_)
        | Value::Integer(_)
        | Value::Float(_)
        | Value::Table(_)
        | Value::Datetime(_)) => scalar_line(single),
    };
    Some(lines.trim_end_matches('\n').to_string())
}

fn scalar_line(value: &Value) -> String {
    match value {
        Value::Boolean(flag) => flag.to_string(),
        Value::String(text) => text.clone(),
        Value::Integer(number) => number.to_string(),
        Value::Float(number) => crate::system::float_of(*number),
        Value::Array(_) | Value::Table(_) | Value::Datetime(_) => {
            serde_json::to_string(value).unwrap_or_default()
        }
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
                rule: rule_of(
                    &option.choices,
                    option.min.as_ref(),
                    option.pattern.as_deref(),
                    option.hint.as_deref(),
                ),
            })
        })
        .collect()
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
