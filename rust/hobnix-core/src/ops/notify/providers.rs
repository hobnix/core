//! `notify providers`: the providers and the settings of each, as `hs sys notify providers` prints them (`--providers` of
//! scripts/notify-channel.sh): provider, key, label, kind, required or optional, pattern (`-` when none), the message classes it carries.
//! The lines are those of the script, byte for byte (tests/notify-providers-rust.sh compares them). Read only.

use super::{carried_classes, dash, settings_of};
use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Host, ProviderInfo};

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

fn provider_lines(provider: &ProviderInfo, lines: &mut String) {
    let caps = carried_classes(provider.caps.as_deref());
    let settings = settings_of(&provider.fields);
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
