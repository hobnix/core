//! `rebuild pending`: the `machine.toml` changes that wait for one `hs rebuild`. The lines are those of scripts/pending-rebuild.sh, byte
//! for byte (tests/pending-rebuild-rust.sh compares them).

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use std::collections::BTreeSet;
use toml::{Table, Value};

#[cfg(test)]
mod tests;

/// The operation `rebuild pending`.
pub(crate) struct RebuildPending;

/// What the column holds for a key that the file does not have.
const NO_VALUE: &str = "-";
/// A value is cut here, with three dots at the end.
const LONGEST: usize = 60;
const KEPT: usize = 57;

/// The lines, each ended by a newline; none when nothing waits.
pub(crate) struct Pending(String);

impl SysLines for Pending {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for RebuildPending {
    type Input = NoInput;
    type Output = Pending;

    const DECLARATION: Declaration = Declaration {
        name: "rebuild pending",
        summary: "The machine.toml changes that wait for a rebuild",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<Pending> {
        let machine = host.machine();
        // no file, no copy or a file that does not parse: nothing is listed (`hs config check` says why elsewhere)
        let (Some(now), Some(built)) = (machine.current_text()?, machine.built_text()?) else {
            return Ok(Pending(String::new()));
        };
        let (Ok(now), Ok(built)) = (now.parse::<Table>(), built.parse::<Table>()) else {
            return Ok(Pending(String::new()));
        };
        Ok(Pending(differences(&built, &now)))
    }
}

/// One line for each key that differs, sorted by key: `key`, the value the system was built with, the value now.
fn differences(built: &Table, now: &Table) -> String {
    let keys: BTreeSet<&String> = built.keys().chain(now.keys()).collect();
    let mut lines = String::new();
    for key in keys {
        let (was, is) = (built.get(key), now.get(key));
        if was != is {
            for word in [key, "\t", &shown(was), "\t", &shown(is), "\n"] {
                lines.push_str(word);
            }
        }
    }
    lines
}

/// A value as compact JSON, cut at 60 characters; `-` for a key that is not there.
fn shown(value: Option<&Value>) -> String {
    let Some(value) = value else {
        return NO_VALUE.to_string();
    };
    let mut text = String::new();
    json(value, &mut text);
    if text.chars().count() > LONGEST {
        text = text.chars().take(KEPT).collect::<String>() + "...";
    }
    text
}

/// `json.dumps(value, separators=(',', ':'), ensure_ascii=False)`: tables in the order of the file, a text with the escapes of JSON and
/// every other character as it is. A date is written as its text in quotes (Python cannot write one at all).
fn json(value: &Value, out: &mut String) {
    match value {
        Value::String(text) => quoted(text, out),
        Value::Integer(number) => out.push_str(&number.to_string()),
        Value::Float(number) => out.push_str(&number.to_string()),
        Value::Boolean(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Datetime(date) => quoted(&date.to_string(), out),
        Value::Array(items) => {
            out.push('[');
            for (place, item) in items.iter().enumerate() {
                if place > 0 {
                    out.push(',');
                }
                json(item, out);
            }
            out.push(']');
        }
        Value::Table(table) => {
            out.push('{');
            for (place, (key, item)) in table.iter().enumerate() {
                if place > 0 {
                    out.push(',');
                }
                quoted(key, out);
                out.push(':');
                json(item, out);
            }
            out.push('}');
        }
    }
}

/// A JSON text: `"` and `\` and the control characters are escaped, as Python does (`\n`, `\t`, `\r`, `\b`, `\f`, else `\u00xx`).
fn quoted(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            control if control < ' ' => {
                // below 0x20 the code is two hexadecimal digits
                let code = u32::from(control);
                out.push_str("\\u00");
                out.extend(char::from_digit(code / 16, 16));
                out.extend(char::from_digit(code % 16, 16));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}
