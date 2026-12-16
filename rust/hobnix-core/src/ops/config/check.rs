//! What `check_key` of scripts/config-change.sh does with a value: its shape by the type of the option, then the rule of the schema (allowed
//! values, least value, pattern). The sentences are the script's, word for word.

use super::refusal::{ConfigRefusal, refuse};
use super::{ListedOption, kind};
use crate::Result;
use regex::Regex;

/// A value that passed: whether it switches the option off, and the TOML text that is written for it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Checked {
    pub(super) is_off: bool,
    pub(super) toml: String,
}

/// `dhcp_norm`: `from to` of `[100, 199]`, `100-199` or `100 199`; None when it is not two words.
fn dhcp_words(value: &str) -> Option<(String, String)> {
    let spaced: String = value
        .chars()
        .map(|letter| {
            if matches!(letter, '[' | ']' | ',' | '-') {
                ' '
            } else {
                letter
            }
        })
        .collect();
    let mut words = spaced.split_whitespace();
    let (first, second) = (words.next()?, words.next()?);
    words
        .next()
        .is_none()
        .then(|| (first.to_string(), second.to_string()))
}

/// The two numbers of `dhcpRange` as `[from, to]`.
fn dhcp_range(value: &str) -> Result<String> {
    let invalid = || {
        refuse(
            ConfigRefusal::ValueInvalid,
            "dhcpRange must be two numbers from 1 to 254, the first smaller, e.g. 100 199",
        )
    };
    let (first, second) = dhcp_words(value).ok_or_else(invalid)?;
    let number = |text: &str| {
        (text.len() <= 3 && !text.is_empty() && text.chars().all(|digit| digit.is_ascii_digit()))
            .then(|| text.parse::<u32>().ok())
            .flatten()
    };
    match (number(&first), number(&second)) {
        (Some(from), Some(to)) if from >= 1 && from < to && to <= 254 => {
            Ok(format!("[{from}, {to}]"))
        }
        _ => Err(invalid()),
    }
}

/// The shape of the value by the type of the option.
fn by_type(option: &ListedOption, key: &str, value: &str) -> Result<String> {
    match kind(&option.example) {
        "bool" => match value {
            "true" | "false" => Ok(value.to_string()),
            _ => Err(refuse(
                ConfigRefusal::ValueInvalid,
                format!("'{key}' must be true or false."),
            )),
        },
        "number" => {
            let digits = !value.is_empty()
                && value.len() <= 6
                && value.chars().all(|digit| digit.is_ascii_digit());
            if digits {
                Ok(value.to_string())
            } else {
                Err(refuse(
                    ConfigRefusal::ValueInvalid,
                    format!("'{key}' must be a whole number."),
                ))
            }
        }
        "string" => {
            if value.contains(['"', '\\']) {
                return Err(refuse(
                    ConfigRefusal::ValueInvalid,
                    "Quotes and backslashes are not allowed in a value.",
                ));
            }
            Ok(format!("\"{value}\""))
        }
        "list" if key == "dhcpRange" => dhcp_range(value),
        _ => Err(refuse(
            ConfigRefusal::NotScalar,
            format!("'{key}' is a list or table: edit machine.toml on the server."),
        )),
    }
}

/// The rule of the schema: allowed values, least value and pattern, in that order.
fn by_rule(option: &ListedOption, key: &str, value: &str) -> Result<()> {
    let rule = &option.rule;
    let invalid = |text: String| refuse(ConfigRefusal::ValueInvalid, text);
    if !rule.choices.is_empty() {
        let choices = rule.choices.join(" ");
        if !format!(" {choices} ").contains(&format!(" {value} ")) {
            return Err(invalid(format!("'{key}' must be one of: {choices}.")));
        }
    }
    if let Some(least) = rule.min.as_deref().filter(|least| !least.is_empty()) {
        // `[ "$value" -lt "$min" ]` with its errors dropped: a value that is no whole number is not less
        let below = match (value.trim().parse::<i64>(), least.trim().parse::<i64>()) {
            (Ok(number), Ok(least)) => number < least,
            _ => false,
        };
        if below {
            return Err(invalid(format!("'{key}' must be {least} or more.")));
        }
    }
    if !rule.pattern.is_empty() {
        // a pattern `grep -E` cannot compile matches nothing
        let matches = Regex::new(&rule.pattern).is_ok_and(|pattern| pattern.is_match(value));
        if !matches {
            let hint = if rule.hint.is_empty() {
                "valid"
            } else {
                &rule.hint
            };
            return Err(invalid(format!("'{key}' must be {hint}.")));
        }
    }
    Ok(())
}

/// The checks of `check_key` up to the state of the file: one line, an empty value switches off, else the shape and the rule.
pub(super) fn checked(option: &ListedOption, key: &str, value: &str) -> Result<Checked> {
    if value.chars().any(|letter| letter.is_ascii_control()) {
        return Err(refuse(
            ConfigRefusal::ValueInvalid,
            "A value is one line without control characters.",
        ));
    }
    if value.is_empty() {
        return Ok(Checked {
            is_off: true,
            toml: String::new(),
        });
    }
    let toml = by_type(option, key, value)?;
    by_rule(option, key, value)?;
    Ok(Checked {
        is_off: false,
        toml,
    })
}
