//! The input of a package's operation and the targets made from it (ADR 0045 O6, O8).

use super::super::listed::PackageInput;
use super::super::{Access, Resource, Target};
use super::{Packaged, not_valid};
use crate::locks::InstanceName;
use crate::{Error, Result};
use serde_json::{Map, Value};

/// The longest text of an input field.
const TEXT_LIMIT: usize = 4096;

impl Packaged {
    /// The input made of the `field=value` words of a front end, each read as its field's type says. What does not fit stays text
    /// and is refused by the check.
    ///
    /// # Errors
    ///
    /// `Refused` for a word without `=` or a field given twice.
    pub fn input_from(&self, words: &[&str]) -> Result<Value> {
        let name = self.name();
        let mut input = Map::new();
        for word in words {
            let (key, text) = word
                .split_once('=')
                .ok_or_else(|| Error::refused(format!("{name}: {word} is not field=value")))?;
            let kind = self.declared.input.iter().find(|field| field.name == key);
            let value = match kind.map(|field| field.kind.as_str()) {
                Some("int") => text.parse::<i64>().map(Value::from).ok(),
                Some("bool") => text.parse::<bool>().map(Value::from).ok(),
                _ => None,
            };
            let value = value.unwrap_or_else(|| Value::from(text));
            if input.insert(key.to_string(), value).is_some() {
                return Err(Error::refused(format!("{name}: {key} is given twice")));
            }
        }
        Ok(Value::Object(input))
    }

    /// The input as the program gets it: only declared fields, each of its type, every required one there.
    pub(super) fn checked(&self, input: &Value) -> Result<Map<String, Value>> {
        let name = self.name();
        if self
            .declared
            .input
            .iter()
            .any(|field| field.kind == "secret")
        {
            // ADR 0045 A4: a secret is not in the request, and no other way to hand it over is built
            return Err(Error::refused(format!(
                "{name}: an operation with a secret input cannot be started yet"
            )));
        }
        let Value::Object(given) = input else {
            return Err(Error::refused(format!("{name}: the input is an object")));
        };
        if let Some(extra) = given
            .keys()
            .find(|key| !self.declared.input.iter().any(|field| field.name == **key))
        {
            return Err(Error::refused(format!("{name} has no field {extra}")));
        }
        for field in &self.declared.input {
            match given.get(&field.name) {
                Some(value) if fits(field, value) => {}
                Some(_) => {
                    return Err(Error::refused(format!(
                        "{name}: {} is not a {}",
                        field.name, field.kind
                    )));
                }
                None if field.required => {
                    return Err(Error::refused(format!("{name} needs {}", field.name)));
                }
                None => {}
            }
        }
        Ok(given.clone())
    }

    /// The targets of a call (O8): the templates with the input filled in.
    pub(super) fn targets(&self, input: &Map<String, Value>) -> Result<Vec<Target>> {
        let name = self.name();
        self.declared
            .targets
            .iter()
            .map(|template| {
                let Some(instance) = template.strip_prefix("instance:") else {
                    return Err(Error::refused(format!(
                        "{name}: the target {template} cannot be locked yet, so it cannot be started"
                    )));
                };
                let instance = InstanceName::try_from(filled(name, instance, input)?)?;
                Ok(Target {
                    resource: Resource::Instance(instance),
                    access: Access::Changes,
                })
            })
            .collect()
    }
}

pub(super) fn is_line(text: &str) -> bool {
    !text.is_empty() && text.len() <= TEXT_LIMIT && !text.chars().any(char::is_control)
}

fn fits(field: &PackageInput, value: &Value) -> bool {
    match field.kind.as_str() {
        "string" => value.as_str().is_some_and(is_line),
        "int" => value.is_i64(),
        "bool" => value.is_boolean(),
        "enum" => value
            .as_str()
            .is_some_and(|text| field.values.iter().any(|one| one == text)),
        "name" => value.as_str().is_some_and(is_name),
        _ => false,
    }
}

/// A checked identifier: it goes into a target, so nothing in it can name a path.
fn is_name(text: &str) -> bool {
    text.len() <= 63
        && text.starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
        && text
            .chars()
            .all(|next| next.is_ascii_lowercase() || next.is_ascii_digit() || "._-".contains(next))
}

/// The template with each `{field}` replaced by that field's text.
fn filled(operation: &str, template: &str, input: &Map<String, Value>) -> Result<String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        let (field, tail) = after
            .split_once('}')
            .ok_or_else(|| not_valid(operation, "targets"))?;
        let value = input
            .get(field)
            .and_then(Value::as_str)
            .ok_or_else(|| Error::refused(format!("{operation} needs {field}")))?;
        out.push_str(before);
        out.push_str(value);
        rest = tail;
    }
    out.push_str(rest);
    Ok(out)
}
