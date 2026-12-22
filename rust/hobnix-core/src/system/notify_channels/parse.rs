//! One channel as `chan_load_text` of scripts/lib/channels.sh reads it, and the channels derived from the old settings.

use super::ChannelSource;
use crate::Secret;
use std::collections::BTreeMap;
use std::fmt;

/// A channel with its references to settings resolved.
pub struct Channel {
    /// The name of the channel.
    pub name: String,
    /// Where it is defined.
    pub source: ChannelSource,
    /// The provider; `ntfy` when the file names none.
    pub provider: String,
    /// `yes` or `no` as the file says; `yes` when it says nothing.
    pub enabled: String,
    /// The lowest priority it carries: `min`, `low`, `default`, `high` or `urgent`.
    pub minprio: String,
    /// `respect` waits for the end of the quiet hours, `ignore` sends at once.
    pub quiet: String,
    /// The message classes, comma separated.
    pub categories: String,
    /// Every other setting, by key. A value may be a secret.
    pub settings: BTreeMap<String, Secret>,
}

impl Channel {
    /// `chan_carries`: whether the comma separated message classes name `class`.
    #[must_use]
    pub fn categories_are(&self, class: &str) -> bool {
        self.categories.split(',').any(|word| word == class)
    }
}

/// No setting is shown.
impl fmt::Debug for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Channel")
            .field("name", &self.name)
            .field("source", &self.source)
            .field("provider", &self.provider)
            .field("settings", &self.settings.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl Channel {
    /// What the provider gets on its input: one `key=value` line for each setting, the settings every channel has among them.
    pub(crate) fn provider_input(&self) -> Secret {
        let mut lines = String::new();
        let fixed = [
            ("provider", &self.provider),
            ("enabled", &self.enabled),
            ("minprio", &self.minprio),
            ("quiet", &self.quiet),
            ("categories", &self.categories),
            ("name", &self.name),
        ];
        for (key, value) in fixed {
            push_line(&mut lines, key, value);
        }
        for (key, value) in &self.settings {
            push_line(&mut lines, key, value.expose());
        }
        Secret::new(lines)
    }
}

impl Channel {
    /// What a provider gets on its input to send a message: the settings, then the category and the file of the event, which a provider
    /// reads as `CH_CATEGORY` and `CH_PAYLOAD_FILE`.
    pub(crate) fn delivery_input(&self, delivery: &super::Delivery<'_>) -> Secret {
        let mut lines = self.provider_input().expose().to_string();
        push_line(&mut lines, "CATEGORY", delivery.category);
        if !delivery.payload_file.is_empty() {
            push_line(&mut lines, "PAYLOAD_FILE", delivery.payload_file);
        }
        Secret::new(lines)
    }
}

/// `^[a-z][a-zA-Z0-9_]*$`.
fn is_key(key: &str) -> bool {
    let mut characters = key.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// `value` unless it is empty, then `standard` (`: "${CH[key]:=standard}"`).
fn or_standard(value: Option<String>, standard: &str) -> String {
    value
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| standard.to_string())
}

/// The channel `name` from the text of its file; `resolve` gives the text of a setting.
pub(crate) fn parse_conf(
    name: &str,
    source: ChannelSource,
    text: &str,
    resolve: &dyn Fn(&str) -> String,
) -> Channel {
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    // `read -r line || [ -n "$line" ]`: the last line counts without its newline
    for line in text.split('\n') {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // a line without `=` is its own key and its own value, as the two parameter expansions of the script give
        let (key, value) = line.split_once('=').unwrap_or((line, line));
        if !is_key(key) {
            continue;
        }
        let value = match value.strip_prefix("@setting:") {
            Some(setting) => resolve(setting).trim_end_matches('\n').to_string(),
            None => value.to_string(),
        };
        values.insert(key.to_string(), value);
    }
    let mut take = |key: &str, standard: &str| or_standard(values.remove(key), standard);
    let provider = take("provider", "ntfy");
    let enabled = take("enabled", "yes");
    let minprio = take("minprio", "min");
    let quiet = take("quiet", "respect");
    let categories = take("categories", "alarm,status,digest");
    // the name is the one asked for, whatever a line `name=` says
    values.remove("name");
    Channel {
        name: name.to_string(),
        source,
        provider,
        enabled,
        minprio,
        quiet,
        categories,
        settings: values
            .into_iter()
            .map(|(key, value)| (key, Secret::new(value)))
            .collect(),
    }
}

/// The text of a channel derived from the old settings (`_chan_derived_conf`); None when that setting is empty or the name is another.
pub(crate) fn derived_conf(name: &str, setting: &dyn Fn(&str) -> String) -> Option<String> {
    let (guard, text) = match name {
        "main" => (
            "notifyUrl",
            "provider=ntfy\nenabled=yes\nminprio=min\nquiet=respect\ncategories=alarm,status,digest\nurl=@setting:notifyUrl\n",
        ),
        "second" => (
            "notifyUrlSecond",
            "provider=ntfy\nenabled=yes\nminprio=@setting:notifySecondMinPriority\nquiet=respect\ncategories=alarm,status,digest\nurl=@setting:notifyUrlSecond\n",
        ),
        "heartbeat" => (
            "heartbeatUrl",
            "provider=ntfy\nenabled=yes\nminprio=min\nquiet=ignore\ncategories=heartbeat\nurl=@setting:heartbeatUrl\n",
        ),
        _ => return None,
    };
    (!setting(guard).trim_end_matches('\n').is_empty()).then(|| text.to_string())
}

/// One line `key=value`.
fn push_line(lines: &mut String, key: &str, value: &str) {
    for word in [key, "=", value, "\n"] {
        lines.push_str(word);
    }
}
