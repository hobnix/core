//! `notify providers`: the providers and the settings of each, as `hs sys notify providers` prints them (`--providers` of
//! scripts/notify-channel.sh): provider, key, label, kind, required or optional, pattern (`-` when none), the message classes it carries.
//! The lines are those of the script, byte for byte (tests/notify-providers-rust.sh compares them). Read only.

use super::{dash, tab_fields};
use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Host, ProviderInfo};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

/// The operation `notify providers`.
pub(crate) struct NotifyProviders;

/// The lines, each ended by a newline.
pub(crate) struct ProviderRows(String);

impl SysLines for ProviderRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// What a provider that has no `caps` carries.
const DEFAULT_CAPS: &str = "alarm status digest";

impl Read for NotifyProviders {
    type Input = NoInput;
    type Output = ProviderRows;

    const DECLARATION: Declaration = Declaration {
        name: "notify providers",
        summary: "The providers a notification channel can use and their settings",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<ProviderRows> {
        let mut lines = String::new();
        for provider in host.notify_providers().providers()? {
            provider_lines(&provider, &mut lines);
        }
        Ok(ProviderRows(lines))
    }
}

/// One setting of a provider: label, kind, whether it is needed and its pattern.
struct Setting<'a> {
    label: &'a str,
    kind: &'a str,
    needed: &'a str,
    pattern: &'a str,
}

fn provider_lines(provider: &ProviderInfo, lines: &mut String) {
    let caps = match provider.caps.as_deref() {
        Some(text) if !text.is_empty() => text,
        _ => DEFAULT_CAPS,
    }
    .replace(' ', ",");
    // a key that comes twice keeps its last line; the keys are listed in the order of the bytes
    let mut settings: BTreeMap<&str, Setting<'_>> = BTreeMap::new();
    // a last line without a newline is not read
    let mut rows: Vec<&str> = provider.fields.split('\n').collect();
    rows.pop();
    for row in rows {
        let [key, label, kind, needed, pattern] = tab_fields::<5>(row);
        if !key.is_empty() {
            settings.insert(
                key,
                Setting {
                    label,
                    kind,
                    needed,
                    pattern,
                },
            );
        }
    }
    for (key, setting) in &settings {
        for word in [
            provider.name.as_str(),
            "\t",
            key,
            "\t",
            setting.label,
            "\t",
            setting.kind,
            "\t",
            setting.needed,
            "\t",
            dash(setting.pattern),
            "\t",
            &caps,
            "\n",
        ] {
            lines.push_str(word);
        }
    }
}
