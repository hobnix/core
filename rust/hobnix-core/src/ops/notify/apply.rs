//! `notify add`, `notify set` and `notify test` of an allowed plan: what `hs sys notify start` does for them, as `cmd_add`, `cmd_set` and
//! `cmd_test` of scripts/notify-channel.sh do it: the same files with the same text and the same order of writes. The text of a channel file
//! holds its secrets, so it is a [`Secret`]; it reaches the provider's `check` on its input and the disk, nowhere else.
//!
//! There is no lock, as in the script (the lock is an item of 0.16, #1775).

use super::plan::{NotifyAction, NotifyRequest};
use super::{Setting, carried_classes, settings_of};
use crate::Secret;
use crate::system::{Channel, Delivery, Host};
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

/// The fixed settings of a channel, in the order the file holds them.
const FIXED: [&str; 5] = ["provider", "enabled", "minprio", "quiet", "categories"];
/// The classes of a new channel that names none.
const DEFAULT_CLASSES: [&str; 3] = ["alarm", "status", "digest"];
/// The classes in the order the file holds them.
const CLASSES: [&str; 4] = ["alarm", "status", "heartbeat", "digest"];

/// Why a start stops; the text is the reason the answer gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyStartError {
    /// The channel is not there.
    Unknown(String),
    /// The provider of the channel is not there.
    NoProvider(String),
    /// A required setting is empty.
    Needed(String),
    /// The provider refuses the settings; the text is its own line, or empty.
    Unusable(String),
    /// The folder or the marker of the channels cannot be written.
    ListNotWritten,
    /// The channel file cannot be written.
    NotWritten,
    /// The test message was not taken; the text is what the provider said.
    NotSent(String),
}

impl fmt::Display for NotifyStartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotifyStartError::Unknown(name) => write!(f, "There is no channel called {name}."),
            NotifyStartError::NoProvider(name) => write!(f, "There is no provider called {name}."),
            NotifyStartError::Needed(key) => write!(f, "The setting {key} is needed."),
            NotifyStartError::Unusable(said) if said.is_empty() => {
                f.write_str("The settings are not usable.")
            }
            NotifyStartError::Unusable(said) => f.write_str(said),
            NotifyStartError::ListNotWritten => {
                f.write_str("The channel list could not be written.")
            }
            NotifyStartError::NotWritten => f.write_str("The channel could not be written."),
            NotifyStartError::NotSent(said) => {
                write!(f, "The test message did not arrive: {said}")
            }
        }
    }
}

impl Error for NotifyStartError {}

/// The settings of a channel while they are put together.
type Values = BTreeMap<String, Secret>;

/// The lines of the stored file (`while read -r kv`): empty lines and comments are left out, a line without `=` is its own key and value.
fn stored_values(text: &str) -> Values {
    text.split('\n')
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split_once('=').unwrap_or((line, line)))
        .map(|(key, value)| (key.to_string(), Secret::new(value)))
        .collect()
}

/// `^[a-z][a-zA-Z0-9_]*$`: the keys the file keeps besides the fixed ones.
fn is_key(key: &str) -> bool {
    let mut characters = key.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn put(values: &mut Values, key: &str, value: &str) {
    values.insert(key.to_string(), Secret::new(value));
}

fn get<'a>(values: &'a Values, key: &str) -> &'a str {
    values.get(key).map_or("", Secret::expose)
}

/// The classes of the file: the given ones in the fixed order, else those of a new channel the provider can carry, else all three.
fn categories(values: &mut Values, request: &NotifyRequest, carried: &str) {
    let has = |list: &str, class: &str| list.split(',').any(|word| word == class);
    let chosen: Vec<&str> = if !request.categories.is_empty() {
        CLASSES
            .into_iter()
            .filter(|class| has(&request.categories, class))
            .collect()
    } else if request.action == NotifyAction::Add {
        DEFAULT_CLASSES
            .into_iter()
            .filter(|class| has(carried, class))
            .collect()
    } else {
        Vec::new()
    };
    if !chosen.is_empty() || request.action == NotifyAction::Add {
        put(values, "categories", &chosen.join(","));
    }
    if get(values, "categories").is_empty() {
        put(values, "categories", &DEFAULT_CLASSES.join(","));
    }
}

/// The text of the file: the fixed keys first, then the others sorted. A fixed key that is not there makes the file unusable (the script
/// ends on an unbound variable).
fn file_text(values: &Values) -> Result<Secret, NotifyStartError> {
    let mut lines: Vec<String> = Vec::new();
    for key in FIXED {
        let value = values.get(key).ok_or(NotifyStartError::NotWritten)?;
        lines.push(format!("{key}={}\n", value.expose()));
    }
    lines.extend(
        values
            .iter()
            .filter(|(key, _)| !FIXED.contains(&key.as_str()) && is_key(key))
            .map(|(key, value)| format!("{key}={}\n", value.expose())),
    );
    Ok(Secret::new(lines.concat()))
}

/// The settings before the change: of the stored file for `set`, the start of a new channel for `add`.
fn before(host: &Host, request: &NotifyRequest) -> Result<Values, NotifyStartError> {
    if request.action == NotifyAction::Set {
        let text = host
            .notify_channels()
            .conf_text(&request.name)
            .ok()
            .flatten()
            .ok_or_else(|| NotifyStartError::Unknown(request.name.clone()))?;
        return Ok(stored_values(text.expose()));
    }
    let mut values = Values::new();
    for (key, value) in [
        ("provider", request.provider.as_str()),
        ("enabled", "yes"),
        ("minprio", "min"),
        ("quiet", "respect"),
    ] {
        put(&mut values, key, value);
    }
    Ok(values)
}

/// The words of the request laid over the settings.
fn change(values: &mut Values, request: &NotifyRequest, carried: &str) {
    for (key, value) in [
        ("minprio", &request.min_priority),
        ("quiet", &request.quiet),
        ("enabled", &request.enabled),
    ] {
        if !value.is_empty() {
            put(values, key, value);
        }
    }
    categories(values, request, carried);
    for pair in &request.sets {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        put(values, key, value);
    }
    if let Some(secret) = &request.secret {
        for key in &request.secrets {
            put(values, key, &secret.expose().replace('\r', ""));
        }
    }
}

/// Every required setting of the provider has a value, and the provider says the channel is usable.
fn usable(
    host: &Host,
    channel: &Channel,
    fields: &BTreeMap<&str, Setting<'_>>,
) -> Result<(), NotifyStartError> {
    for (key, field) in fields {
        let is_given = channel
            .settings
            .get(*key)
            .is_some_and(|value| !value.expose().is_empty());
        if field.needed == "required" && !is_given {
            return Err(NotifyStartError::Needed((*key).to_string()));
        }
    }
    let shown: Vec<&str> = fields
        .iter()
        .filter(|(_, field)| field.kind == "text")
        .map(|(key, _)| *key)
        .collect();
    let checked = host
        .notify_channels()
        .check_channel(channel, &shown)
        .ok()
        .flatten()
        .ok_or_else(|| NotifyStartError::Unusable(String::new()))?;
    if checked.is_good {
        Ok(())
    } else {
        Err(NotifyStartError::Unusable(checked.said))
    }
}

/// `apply` of the script: builds the file, has the provider check it, writes the list and then the file.
fn write_channel(host: &Host, request: &NotifyRequest) -> Result<(), NotifyStartError> {
    let channels = host.notify_channels();
    let is_migrated = || match channels.migrate() {
        Ok(true) => Ok(()),
        _ => Err(NotifyStartError::ListNotWritten),
    };
    // `cmd_set` writes the list before it looks at anything
    if request.action == NotifyAction::Set {
        is_migrated()?;
    }
    let mut values = before(host, request)?;
    let provider = get(&values, "provider").to_string();
    let no_provider = || NotifyStartError::NoProvider(provider.clone());
    let info = host
        .notify_providers()
        .describe(&provider)
        .ok()
        .flatten()
        .ok_or_else(no_provider)?;
    let fields = settings_of(&info.fields);
    if fields.is_empty() {
        return Err(no_provider());
    }
    change(&mut values, request, &carried_classes(info.caps.as_deref()));
    let text = file_text(&values)?;
    let channel = channels
        .conf_channel(&request.name, &text)
        .map_err(|_cause| NotifyStartError::NotWritten)?;
    usable(host, &channel, &fields)?;
    is_migrated()?;
    match channels.write(&request.name, &text) {
        Ok(true) => Ok(()),
        _ => Err(NotifyStartError::NotWritten),
    }
}

/// `cmd_test`: one message to the channel whatever its minimum priority, classes and the quiet hours; the result is kept.
fn test_channel(host: &Host, name: &str) -> Result<(), NotifyStartError> {
    let channels = host.notify_channels();
    let channel = channels
        .load(name)
        .ok()
        .flatten()
        .ok_or_else(|| NotifyStartError::Unknown(name.to_string()))?;
    let hostname = host
        .health_state()
        .host_name()
        .ok()
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "server".to_string());
    let delivery = Delivery {
        category: "info",
        payload_file: "",
        priority: "default",
        title: &format!("{hostname}: test message"),
        message: &format!("This is a test of the notification channel {name}."),
    };
    let answer = channels.send(&channel, &delivery).ok().flatten();
    // a result that cannot be kept changes nothing about the answer
    match answer {
        Some(answer) if answer.is_good => {
            drop(channels.record_result(name, "ok", ""));
            Ok(())
        }
        other => {
            let said = other
                .map(|taken| taken.said)
                .filter(|said| !said.is_empty())
                .unwrap_or_else(|| "no answer".to_string());
            drop(channels.record_result(name, "failed", &said));
            Err(NotifyStartError::NotSent(said))
        }
    }
}

/// Does `add`, `set` or `test` for a request whose plan allows it; the other actions are operations of their own (`ops/notify/start.rs`).
///
/// # Errors
/// Why it stopped; the text is the reason of the answer.
pub fn start_notify(host: &Host, request: &NotifyRequest) -> Result<(), NotifyStartError> {
    match request.action {
        NotifyAction::Add | NotifyAction::Set => write_channel(host, request),
        NotifyAction::Test => test_channel(host, &request.name),
        NotifyAction::Remove | NotifyAction::Migrate => Err(NotifyStartError::NotWritten),
    }
}

#[cfg(test)]
mod tests;
