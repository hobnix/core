//! `parts pending`: the optional parts that the next `hs rebuild` switches on. The lines are those of `--pending` of scripts/parts.sh,
//! byte for byte (tests/parts-pending-rust.sh compares them, with the sort of the shell in the C locale).

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Host, PartFolder};
use std::collections::BTreeSet;
use toml::{Table, Value};

pub(crate) mod list;
pub(crate) mod switch;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_switch;

pub(crate) use list::{PartsList, is_on as capability_is_on, part_rows};
pub(crate) use switch::PartsSwitch;
pub use switch::{SwitchAction, SwitchRefusal};

/// The operation `parts pending`.
pub(crate) struct PartsPending;

/// The lines `name<TAB>on`, sorted; none when nothing waits.
pub(crate) struct PendingParts(String);

impl SysLines for PendingParts {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// The key of machine.toml that lists the parts that are switched on.
const CAPABILITIES: &str = "capabilities";
/// The longest name of a part (`^[a-z][a-z0-9-]{0,30}$`).
const LONGEST_NAME: usize = 31;

impl Read for PartsPending {
    type Input = NoInput;
    type Output = PendingParts;

    const DECLARATION: Declaration = Declaration {
        name: "parts pending",
        summary: "The parts the next rebuild switches on",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<PendingParts> {
        let wanted = switched_on(host.machine().current_text()?.as_deref());
        let built: BTreeSet<String> = host
            .parts()
            .built_capabilities()?
            .unwrap_or_default()
            // `grep -x` sees a carriage return as part of the line
            .split('\n')
            .map(str::to_string)
            .collect();
        let mut seen = BTreeSet::new();
        let mut waiting = BTreeSet::new();
        for folder in host.parts().folders()? {
            // the first root that has a part of that name counts, also when it is not switched on
            if !is_part(&folder) || !seen.insert(folder.name.clone()) {
                continue;
            }
            if wanted.contains(&folder.name) && !built.contains(&folder.name) {
                waiting.insert(folder.name);
            }
        }
        let mut lines = String::new();
        for name in &waiting {
            lines.push_str(name);
            lines.push_str("\ton\n");
        }
        Ok(PendingParts(lines))
    }
}

/// Whether the folder is a part that brings a NixOS module and is switched by machine.toml: the shell's checks, in its order.
fn is_part(folder: &PartFolder) -> bool {
    (folder.has_module_file || brings_module_in_package_toml(folder))
        && is_part_name(&folder.name)
        && !folder.name.starts_with("edge-")
}

/// A capability package (package.toml of kind `capability`, no capability.toml) as `_ext_is_cap_package` tells.
pub(super) fn is_capability_package(folder: &PartFolder) -> bool {
    let Some(package) = folder.package_toml.as_deref() else {
        return false;
    };
    folder.capability_toml.is_none()
        && has_line(package, |line| assigns(line, "kind", "\"capability\""))
}

/// A capability package that names a `module`.
fn brings_module_in_package_toml(folder: &PartFolder) -> bool {
    is_capability_package(folder)
        && folder
            .package_toml
            .as_deref()
            .is_some_and(|package| has_line(package, |line| assigns(line, "module", "")))
}

/// Whether one line of `text` is true for `matches`: `grep -E` on the lines of a file.
pub(super) fn has_line(text: &str, matches: impl Fn(&str) -> bool) -> bool {
    text.split('\n').any(matches)
}

/// `^key[[:space:]]*=[[:space:]]*value_start`: a line that assigns to `key` a value that starts so.
pub(super) fn assigns(line: &str, key: &str, value_start: &str) -> bool {
    line.strip_prefix(key)
        .map(|rest| rest.trim_start_matches(char::is_whitespace))
        .and_then(|rest| rest.strip_prefix('='))
        .is_some_and(|value| {
            value
                .trim_start_matches(char::is_whitespace)
                .starts_with(value_start)
        })
}

/// `^[a-z][a-z0-9-]{0,30}$`.
/// `^[a-z][a-z0-9-]{0,30}$`: the name of a part.
pub fn is_part_name(name: &str) -> bool {
    let mut letters = name.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && name.chars().count() <= LONGEST_NAME
        && letters
            .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-')
}

/// The lines `machine_get capabilities` prints, in the order of the file: each text of the list, a single text as it is, and `true` or
/// `false` for a flag. No file, a file that does not parse and no such key give none.
pub(super) fn capability_lines(text: Option<&str>) -> Vec<String> {
    let mut lines = Vec::new();
    // a file saved on Windows
    let Some(table) = text.and_then(|text| text.replace("\r\n", "\n").parse::<Table>().ok()) else {
        return lines;
    };
    match table.get(CAPABILITIES) {
        Some(Value::Array(items)) => items.iter().for_each(|item| add_lines(item, &mut lines)),
        Some(single) => add_lines(single, &mut lines),
        None => {}
    }
    lines
}

fn switched_on(text: Option<&str>) -> BTreeSet<String> {
    capability_lines(text).into_iter().collect()
}

fn add_lines(value: &Value, lines: &mut Vec<String>) {
    match value {
        Value::String(text) => lines.extend(text.split('\n').map(str::to_string)),
        Value::Boolean(flag) => lines.push(flag.to_string()),
        Value::Integer(_)
        | Value::Float(_)
        | Value::Datetime(_)
        | Value::Array(_)
        | Value::Table(_) => {}
    }
}
