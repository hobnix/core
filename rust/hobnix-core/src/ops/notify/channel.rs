//! `notify channel`: one channel as key and value lines, as `hs sys notify channel <name>` prints them (`--show` of scripts/notify-channel.sh).
//! A secret is `set` or `-`, never its value. The lines are those of the script, byte for byte (tests/notify-channels-rust.sh compares them).
//! Read only. An unknown channel is refused with exit code 1.

use super::channels::{outside_of, ready_of};
use super::{dash, settings_of};
use crate::Secret;
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// The operation `notify channel`.
pub(crate) struct NotifyChannel;

/// Which channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChannelInput {
    /// The name of the channel.
    pub(crate) name: String,
}

/// The lines, each ended by a newline.
pub(crate) struct ChannelLines(String);

impl SysLines for ChannelLines {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for NotifyChannel {
    type Input = ChannelInput;
    type Output = ChannelLines;

    const DECLARATION: Declaration = Declaration {
        name: "notify channel",
        summary: "One notification channel with its settings; a secret is only set or not",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "name",
        kind: FieldKind::Text,
        help: "The name of the channel",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &ChannelInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &ChannelInput, host: &Host) -> Result<ChannelLines> {
        let name = input.name.as_str();
        let channel = host
            .notify_channels()
            .load(name)?
            .ok_or_else(|| Error::refused(format!("There is no channel called {name}.")))?;
        let outside = outside_of(host, &channel)?;
        let ready = ready_of(host, &channel)?;
        let mut lines = String::new();
        let head = [
            ("name", name),
            ("provider", &channel.provider),
            ("enabled", &channel.enabled),
            ("minprio", &channel.minprio),
            ("quiet", &channel.quiet),
            ("source", channel.source.word()),
            ("outside", outside),
            ("ready", ready),
            ("categories", dash(&channel.categories)),
        ];
        for (key, value) in head {
            push_pair(&mut lines, key, value);
        }
        // a provider that is not there has no settings to show
        let info = host.notify_providers().describe(&channel.provider)?;
        let fields = info.map(|info| info.fields).unwrap_or_default();
        for (key, setting) in &settings_of(&fields) {
            let value = channel
                .settings
                .get(*key)
                .map(Secret::expose)
                .unwrap_or_default();
            let shown = if setting.kind == "secret" {
                if value.is_empty() { "" } else { "set" }
            } else {
                value
            };
            push_pair(&mut lines, key, dash(shown));
        }
        Ok(ChannelLines(lines))
    }
}

/// One line `key<TAB>value`.
fn push_pair(lines: &mut String, key: &str, value: &str) {
    for word in [key, "\t", value, "\n"] {
        lines.push_str(word);
    }
}
