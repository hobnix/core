//! `release plan`: what switching the update channel would do, when it is allowed (the `plan` of scripts/release-change.sh, byte for byte,
//! tests/release-plan-rust.sh compares them). The refusals are not worded here: the front end hands such a call to the script, which only
//! reads for a plan. Nothing is fetched and nothing is changed; `release start` stays in the script.

use super::{Aim, channel_of, state_of, target_of};
use crate::ops::effect::NOW;
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::{Git, Host};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// The operation `release plan`.
pub(crate) struct ReleasePlan;

/// The channel the plan is for.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ChannelInput {
    /// `stable`, `beta` or `edge`.
    pub(crate) channel: String,
}

/// The lines, each ended by a newline.
pub(crate) struct PlanLines(String);

impl SysLines for PlanLines {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// The line that says what the next update does on the new channel.
fn next_update(new: &str, git: &dyn Git, target: &Aim, installed: &str) -> String {
    let reference = target.reference();
    match state_of(git, target) {
        "none" => format!(
            "note\tThere is no release tag for {new} yet: the next update follows the current branch as before.\n"
        ),
        "unknown" => format!(
            "note\tThe checkout has not fetched {reference} yet: the next update looks for it.\n"
        ),
        "current" => format!(
            "note\tNo update is waiting: this server runs {reference} already ({installed}).\n"
        ),
        "kept" => format!(
            "note\tThe installed version {installed} stays: {reference} is older, so there is no downgrade. Updates continue when the channel catches up.\n"
        ),
        _ => {
            // the label of `uc_target`: the tag, or the name of the branch without its remote
            let label = match target {
                Aim::Branch => "develop",
                Aim::Tag(_) | Aim::Nothing => reference,
            };
            format!("step\tthe next update installs {label} (now {installed})\n")
        }
    }
}

/// `uc_rank`: a higher number is a newer channel.
fn rank(channel: &str) -> u8 {
    match channel {
        "beta" => 1,
        "edge" => 2,
        _ => 0,
    }
}

/// What the channel aims at, when the plan may name it: the tags can be listed and a tag is signed with a trusted key.
fn allowed_target(git: &dyn Git, channel: &str) -> Result<Aim> {
    if !matches!(git.version_tags(), Ok(Some(_))) {
        return Err(Error::refused("git cannot list the tags of the checkout"));
    }
    let target = target_of(git, channel);
    if let Aim::Tag(tag) = &target
        && !git.is_signed_release(tag).unwrap_or(false)
    {
        return Err(Error::refused(format!(
            "The signature of {} is not valid for a trusted release key.",
            target.reference()
        )));
    }
    Ok(target)
}

fn plan(new: &str, host: &Host) -> Result<String> {
    let git = host.git();
    let old = channel_of(host)?;
    if new == old {
        return Err(Error::refused(format!(
            "The server is on the channel {new} already."
        )));
    }
    let target = allowed_target(git, new)?;
    let installed = git
        .describe()
        .ok()
        .flatten()
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "?".to_string());
    let mut lines = format!(
        "status\tok\nheading\tswitch the update channel from {old} to {new}\n\
         step\tset updateChannel to {new} (nothing is installed by this step)\n"
    );
    lines.push_str(&next_update(new, git, &target, &installed));
    if matches!(target, Aim::Tag(_)) {
        for word in [
            "note\tThe signature of ",
            target.reference(),
            " was checked against the release keys.\n",
        ] {
            lines.push_str(word);
        }
    }
    if new != "stable" {
        lines.push_str("note\tBeta and edge are never applied by themselves: the update waits until a person starts it.\n");
    }
    if rank(new) > rank(old) {
        for word in [
            "danger\tThe channel ",
            new,
            " can break things: use it only on a server whose data may be lost.\nconfirm_name\t",
            new,
            "\n",
        ] {
            lines.push_str(word);
        }
    }
    for word in [
        "note\t",
        NOW,
        " Nothing is rebuilt by this step.\ncommand\ths config set updateChannel ",
        new,
        "\nlong\tno\n",
    ] {
        lines.push_str(word);
    }
    Ok(lines)
}

impl Read for ReleasePlan {
    type Input = ChannelInput;
    type Output = PlanLines;

    const DECLARATION: Declaration = Declaration {
        name: "release plan",
        summary: "What switching the update channel would do",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "channel",
        kind: FieldKind::Text,
        help: "stable, beta or edge",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &ChannelInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &ChannelInput, host: &Host) -> Result<PlanLines> {
        let channel = input.channel.as_str();
        if !super::CHANNELS.contains(&channel) {
            return Err(Error::refused("unknown channel (stable, beta or edge)"));
        }
        plan(channel, host).map(PlanLines)
    }
}
