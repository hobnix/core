//! The line editor of `machine.toml` (`machine-toml.py set` and `unset`): one option changes, the comments and every other line stay. The
//! text in, the text out; the file, the copy and the lock belong to the caller.
//!
//! A value is written as the Python tool writes it (`inline`, `emit`): `json.dumps` for texts, `repr` for numbers, a list of long items
//! over several lines. Not the same as the Python tool, which is a hardware step: a TOML value only the Python grammar reads
//! (`tomllib` against the `toml` crate: a TOML 1.1 spelling or an integer over 64 bits), the keys of a table in the order of the file
//! (the same here: `preserve_order`), and a key that starts with `# ` (the Python pattern lets it through, here it is not a key).

use std::error::Error;
use std::fmt::{self, Write};
use toml::{Table, Value};

/// What a list item may be before a list goes over several lines (`emit`).
const LONGEST_LINE: usize = 88;
const LONGEST_ITEM: usize = 40;

/// Why an edit did not happen.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum EditError {
    /// The key is not an option name (`[A-Za-z][A-Za-z0-9]*`).
    NotAKey(String),
    /// The text is not a TOML value.
    NotAValue(String),
    /// The value has a type the file cannot hold in one line (a date).
    CannotWrite,
    /// The file does not parse as TOML.
    FileUnparsable(String),
    /// The edited file would not parse; nothing is written.
    WouldNotParse(String),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::NotAKey(key) => write!(f, "{key} is not a key"),
            EditError::NotAValue(why) => {
                write!(f, "not a TOML value ({why}); strings need quotes")
            }
            EditError::CannotWrite => f.write_str("cannot write a value of this type"),
            EditError::FileUnparsable(why) => write!(f, "the file does not parse: {why}"),
            EditError::WouldNotParse(why) => {
                write!(f, "the result would not parse ({why}); nothing written")
            }
        }
    }
}

impl Error for EditError {}

fn is_key(key: &str) -> bool {
    let mut letters = key.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && letters.all(|letter| letter.is_ascii_alphanumeric())
}

/// The line `key = value` of a text, as `json.dumps(ensure_ascii=False)` writes a string.
fn text_of(text: &str) -> String {
    let mut quoted = String::from('"');
    for letter in text.chars() {
        match letter {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            '\u{8}' => quoted.push_str("\\b"),
            '\u{c}' => quoted.push_str("\\f"),
            control if control < ' ' => {
                write!(quoted, "\\u{:04x}", u32::from(control)).unwrap_or_default();
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

/// Python's `repr` of a float: the shortest digits that read back, with an exponent below 1e-4 and from 1e16.
pub(crate) fn float_of(number: f64) -> String {
    if number.is_nan() {
        return "nan".to_string();
    }
    if number.is_infinite() {
        return if number < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    let scientific = format!("{number:e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if (-4..16).contains(&exponent) || number == 0.0 {
        let plain = format!("{number}");
        return if plain.contains('.') {
            plain
        } else {
            format!("{plain}.0")
        };
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{mantissa}e{sign}{:02}", exponent.abs())
}

fn is_bare(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-')
}

/// `inline`: the value on one line.
fn inline(value: &Value) -> Result<String, EditError> {
    Ok(match value {
        Value::Boolean(flag) => flag.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Float(number) => float_of(*number),
        Value::String(text) => text_of(text),
        Value::Array(items) => {
            let written: Result<Vec<String>, EditError> = items.iter().map(inline).collect();
            format!("[{}]", written?.join(", "))
        }
        Value::Table(table) if table.is_empty() => "{}".to_string(),
        Value::Table(table) => {
            let written: Result<Vec<String>, EditError> = table
                .iter()
                .map(|(name, item)| {
                    let name = if is_bare(name) {
                        name.clone()
                    } else {
                        text_of(name)
                    };
                    inline(item).map(|item| format!("{name} = {item}"))
                })
                .collect();
            format!("{{ {} }}", written?.join(", "))
        }
        Value::Datetime(_) => return Err(EditError::CannotWrite),
    })
}

/// `emit`: the lines of the option; a long list goes over several lines. `off` comments the first line out, as the Python tool does.
pub(crate) fn emit(key: &str, value: &Value, off: bool) -> Result<Vec<String>, EditError> {
    let mut line = format!("{key} = {}", inline(value)?);
    if let Value::Array(items) = value {
        let long_item = items.iter().any(|item| {
            item.as_str()
                .is_some_and(|text| text.chars().count() > LONGEST_ITEM)
        });
        if !items.is_empty() && (line.chars().count() > LONGEST_LINE || long_item) {
            let body: Result<String, EditError> = items
                .iter()
                .map(|item| inline(item).map(|item| format!("  {item},\n")))
                .collect();
            line = format!("{key} = [\n{}]", body?);
        }
    }
    let line = if off { format!("# {line}") } else { line };
    Ok(line.split('\n').map(str::to_string).collect())
}

/// The last line of the statement that starts at line `start`: arrays and tables can span lines (`stmt_end`).
fn statement_end(lines: &[String], start: usize) -> usize {
    let mut depth: i32 = 0;
    for (index, line) in lines.iter().enumerate().skip(start) {
        let mut quote: Option<char> = None;
        let mut letters = line.chars();
        while let Some(letter) = letters.next() {
            match (quote, letter) {
                (Some('"'), '\\') => {
                    letters.next();
                }
                (Some(open), close) if open == close => quote = None,
                (None, '"' | '\'') => quote = Some(letter),
                (None, '#') => break,
                (None, '[' | '{') => depth += 1,
                (None, ']' | '}') => depth -= 1,
                (Some(_) | None, _) => {}
            }
        }
        if depth <= 0 {
            return index;
        }
    }
    lines.len().saturating_sub(1)
}

/// The text as the tool reads a file: a file saved on Windows has `\r\n`.
fn parsed(text: &str) -> Result<(String, Table), EditError> {
    let text = text.replace("\r\n", "\n");
    let table = toml::from_str::<Table>(&text)
        .map_err(|error| EditError::FileUnparsable(error.to_string()))?;
    Ok((text, table))
}

/// `edit`: the option's line (the active one, else the commented one) becomes `new_lines`, else they are added after a blank line.
fn edit(text: &str, key: &str, new_lines: Vec<String>) -> Result<String, EditError> {
    let (text, _) = parsed(text)?;
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    let active = format!("{key} = ");
    let commented = format!("# {key} = ");
    let found = lines
        .iter()
        .position(|line| line.starts_with(&active))
        .or_else(|| lines.iter().position(|line| line.starts_with(&commented)));
    if let Some(start) = found {
        let end = statement_end(&lines, start);
        lines.splice(start..=end, new_lines);
    } else {
        lines.push(String::new());
        lines.extend(new_lines);
    }
    let edited = lines.join("\n") + "\n";
    toml::from_str::<Table>(&edited)
        .map_err(|error| EditError::WouldNotParse(error.to_string()))?;
    Ok(edited)
}

/// `set`: the text of the file with `key` set to the TOML value `raw`.
///
/// # Errors
///
/// [`EditError`]: the key or the value is wrong, the file does not parse, or the result would not.
pub(crate) fn set_text(text: &str, key: &str, raw: &str) -> Result<String, EditError> {
    if !is_key(key) {
        return Err(EditError::NotAKey(key.to_string()));
    }
    let value = toml::from_str::<Table>(&format!("v = {raw}"))
        .map_err(|error| EditError::NotAValue(error.to_string()))?
        .remove("v")
        .ok_or_else(|| EditError::NotAValue("no value".to_string()))?;
    edit(text, key, emit(key, &value, false)?)
}

/// `unset`: the text of the file with the line of `key` commented out; None when the file has no such top-level option.
///
/// # Errors
///
/// [`EditError`]: the file does not parse, or the result would not.
pub(crate) fn unset_text(text: &str, key: &str) -> Result<Option<String>, EditError> {
    let (_, values) = parsed(text)?;
    let Some(value) = values.get(key) else {
        return Ok(None);
    };
    edit(text, key, emit(key, value, true)?).map(Some)
}

#[cfg(test)]
mod tests;
