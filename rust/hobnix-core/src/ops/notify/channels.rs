//! `notify channels`: the notification channels, one per line, as `hs sys notify channels` prints them (`--list` of scripts/notify-channel.sh):
//! name, provider, enabled, minimum priority, quiet rule, outside or inside, source, ready, message classes, what the provider carries, and the
//! last send. The lines are those of the script, byte for byte (tests/notify-channels-rust.sh compares them). Read only; no secret is shown.

use super::{carried_classes, dash};
use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Channel, Host};

#[cfg(test)]
mod tests;

/// The operation `notify channels`.
pub(crate) struct NotifyChannels;

/// The lines, each ended by a newline.
pub(crate) struct ChannelRows(String);

impl SysLines for ChannelRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for NotifyChannels {
    type Input = NoInput;
    type Output = ChannelRows;

    const DECLARATION: Declaration = Declaration {
        name: "notify channels",
        summary: "The notification channels and the last send to each",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<ChannelRows> {
        let channels = host.notify_channels();
        let mut lines = String::new();
        for name in channels.names()? {
            let Some(channel) = channels.load(&name)? else {
                continue;
            };
            let caps = host.notify_providers().describe(&channel.provider)?;
            let carried = carried_classes(caps.as_ref().and_then(|info| info.caps.as_deref()));
            let last = last_send(&channels.last_results(&name)?);
            let row = [
                name.as_str(),
                &channel.provider,
                &channel.enabled,
                &channel.minprio,
                &channel.quiet,
                outside_of(host, &channel)?,
                channel.source.word(),
                ready_of(host, &channel)?,
                dash(&channel.categories),
                &carried,
                &last,
            ];
            lines.push_str(&row.join("\t"));
            lines.push('\n');
        }
        Ok(ChannelRows(lines))
    }
}

/// `chan_result_get`: the line of the last send, or dashes while nothing was sent.
pub(super) fn last_send(results: &[String]) -> String {
    if results.is_empty() {
        "-\t-\t-".to_string()
    } else {
        results.join("\n")
    }
}

/// `outside_of`: `outside` only when the provider says so and ends well.
pub(super) fn outside_of(host: &Host, channel: &Channel) -> Result<&'static str> {
    let answer = host.notify_channels().ask_provider(channel, "where")?;
    Ok(match answer {
        Some(answer) if answer.is_good && answer.text.trim_end_matches('\n') == "outside" => {
            "outside"
        }
        _ => "inside",
    })
}

/// `ready_of`: `ok` when the provider's `check` ends well.
pub(super) fn ready_of(host: &Host, channel: &Channel) -> Result<&'static str> {
    let answer = host.notify_channels().ask_provider(channel, "check")?;
    Ok(if answer.is_some_and(|answer| answer.is_good) {
        "ok"
    } else {
        "incomplete"
    })
}
