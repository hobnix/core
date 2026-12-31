//! How a value of a manifest becomes one field of a line, as `f()` of `show` does it with `str()` of python. A value whose python words this
//! cannot give (a float, a date, a table) is refused, not guessed.

use super::python_text;
use crate::ops::pkg::market::tsv_row;
use crate::{Error, Result};
use toml::{Table, Value as Toml};

/// `str(value)`.
fn text(value: &Toml) -> Result<String> {
    match value {
        Toml::String(text) => Ok(text.clone()),
        Toml::Integer(number) => Ok(number.to_string()),
        Toml::Boolean(flag) => Ok(python_text(Some(&(*flag).into())).unwrap_or_default()),
        Toml::Float(_) | Toml::Datetime(_) | Toml::Array(_) | Toml::Table(_) => {
            Err(Error::refused("a value of the manifest is not text"))
        }
    }
}

/// White space as `str.split()` of python takes it: that of Unicode and the four separators `\x1c` to `\x1f`.
fn is_space(letter: char) -> bool {
    letter.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&letter)
}

/// One field: a list is a comma list, white space is one space, nothing is `-`.
pub(super) fn field(value: Option<&Toml>) -> Result<String> {
    let joined = match value {
        None => String::new(),
        Some(Toml::Array(items)) => items
            .iter()
            .map(text)
            .collect::<Result<Vec<_>>>()?
            .join(","),
        Some(other) => text(other)?,
    };
    let words: Vec<&str> = joined
        .split(is_space)
        .filter(|word| !word.is_empty())
        .collect();
    Ok(if words.is_empty() {
        "-".to_string()
    } else {
        words.join(" ")
    })
}

/// Whether python takes the value as true.
pub(super) fn is_truthy(value: Option<&Toml>) -> bool {
    match value {
        None => false,
        Some(Toml::String(text)) => !text.is_empty(),
        Some(Toml::Integer(number)) => *number != 0,
        Some(Toml::Float(number)) => *number != 0.0,
        Some(Toml::Boolean(flag)) => *flag,
        Some(Toml::Array(items)) => !items.is_empty(),
        Some(Toml::Table(table)) => !table.is_empty(),
        Some(Toml::Datetime(_)) => true,
    }
}

/// The table under `key`; empty when there is none, refused when it is something else.
pub(super) fn table_of(table: &Table, key: &str) -> Result<Table> {
    match table.get(key) {
        Some(Toml::Table(inner)) => Ok(inner.clone()),
        value if !is_truthy(value) => Ok(Table::new()),
        _ => Err(Error::refused(format!("{key} of the manifest is no table"))),
    }
}

/// The list of words under `key`; empty when there is none, refused when it is no list of words.
pub(super) fn words_of(table: &Table, key: &str) -> Result<Vec<String>> {
    let refused = || Error::refused(format!("{key} of the manifest is no list of words"));
    match table.get(key) {
        Some(Toml::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(refused))
            .collect(),
        value if !is_truthy(value) => Ok(Vec::new()),
        _ => Err(refused()),
    }
}

/// One line. A package is not trusted: no field of it adds a column or a line (the script writes some of them as they are).
pub(super) fn clean_row(row: &[String]) -> String {
    let fields: Vec<&str> = row.iter().map(String::as_str).collect();
    tsv_row(&fields)
}
