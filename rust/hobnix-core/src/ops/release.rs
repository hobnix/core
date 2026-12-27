//! `release show`: the update channel, the version installed and what the next `hs update` would install on each channel. The lines are those of
//! scripts/release-channel.sh with scripts/lib/update-channel.sh, byte for byte (tests/release-channel-rust.sh compares them). Nothing is
//! fetched and nothing is changed.

use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Git, Host, Revision};
use crate::{Error, Result};
use std::cmp::Ordering;

pub(crate) mod plan;
#[cfg(test)]
mod tests;

/// The operation `release show`.
pub(crate) struct ReleaseShow;

/// The lines, each ended by a newline.
pub(crate) struct ReleaseRows(String);

impl SysLines for ReleaseRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// What a column holds when there is no value.
const NO_VALUE: &str = "-";
/// The branch of the `edge` channel.
const EDGE_BRANCH: &str = "origin/develop";
/// The channels, the order of the offers.
const CHANNELS: [&str; 3] = ["stable", "beta", "edge"];

impl Read for ReleaseShow {
    type Input = NoInput;
    type Output = ReleaseRows;

    const DECLARATION: Declaration = Declaration {
        name: "release show",
        summary: "The update channel and what the next update does",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<ReleaseRows> {
        let git = host.git();
        let channel = channel_of(host)?;
        // the script prints the first two lines and ends with exit code 1 when Git cannot list tags; the read comes as one, so it is the code
        if !matches!(git.version_tags(), Ok(Some(_))) {
            return Err(Error::failed("git cannot list the tags of the checkout"));
        }
        let installed = git
            .describe()
            .ok()
            .flatten()
            .filter(|text| !text.is_empty());
        let mut lines = format!(
            "channel\t{channel}\ninstalled\t{}\n",
            installed.as_deref().unwrap_or(NO_VALUE)
        );
        let mut chosen = String::new();
        for name in CHANNELS {
            let target = target_of(git, name);
            let state = state_of(git, &target);
            for word in ["offer\t", name, "\t", target.reference(), "\t", state, "\n"] {
                lines.push_str(word);
            }
            if name == channel {
                let signed = match &target {
                    Aim::Tag(tag) => yes_no(git.is_signed_release(tag).unwrap_or(false)),
                    Aim::Branch | Aim::Nothing => NO_VALUE,
                };
                chosen = format!(
                    "ref\t{}\nstate\t{state}\nsigned\t{signed}\n",
                    target.reference()
                );
            }
        }
        lines.push_str(&chosen);
        Ok(ReleaseRows(lines))
    }
}

fn yes_no(flag: bool) -> &'static str {
    if flag { "yes" } else { "no" }
}

/// The setting `updateChannel`; anything unknown is `stable`.
fn channel_of(host: &Host) -> Result<&'static str> {
    Ok(match host.parts().setting("updateChannel")?.as_deref() {
        Some("beta") => "beta",
        Some("edge") => "edge",
        _ => "stable",
    })
}

/// What `hs update` aims at on a channel (`uc_target`).
enum Aim {
    Tag(Revision),
    Branch,
    Nothing,
}

impl Aim {
    /// The ref as the row writes it: the tag, the branch, or `-` when there is no tag yet.
    fn reference(&self) -> &str {
        match self {
            Aim::Tag(tag) => tag.as_str(),
            Aim::Branch => EDGE_BRANCH,
            Aim::Nothing => NO_VALUE,
        }
    }
}

fn target_of(git: &dyn Git, channel: &str) -> Aim {
    if channel == "edge" {
        return Aim::Branch;
    }
    let tags = git.version_tags().ok().flatten().unwrap_or_default();
    newest_tag(&tags, channel == "beta")
        .and_then(|name| Revision::parse(&name))
        .map_or(Aim::Nothing, Aim::Tag)
}

/// `uc_target` of the state: `none` without a target, `unknown` when the checkout does not have the ref, `current` when `HEAD` is the target,
/// `kept` when the target is part of `HEAD` (no downgrade), else `update` (`uc_state`).
fn state_of(git: &dyn Git, target: &Aim) -> &'static str {
    let reference = match target {
        Aim::Tag(tag) => tag.clone(),
        Aim::Branch => match Revision::parse(EDGE_BRANCH) {
            Some(branch) => branch,
            None => return "none",
        },
        Aim::Nothing => return "none",
    };
    let Some(wanted) = git.commit_of(&reference).ok().flatten() else {
        return "unknown";
    };
    let Some(head) = git.head_commit().ok().flatten() else {
        return "unknown";
    };
    if wanted == head {
        "current"
    } else if git.is_ancestor(&wanted, &head).unwrap_or(false) {
        "kept"
    } else {
        "update"
    }
}

/// A version tag the way `_uc_newest` takes it apart.
struct VersionTag<'a> {
    numbers: [&'a str; 3],
    is_release: bool,
    beta: &'a str,
    name: &'a str,
}

/// `^v[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$` (and without the beta part when `with_beta` is false).
fn parse_version(name: &str, with_beta: bool) -> Option<VersionTag<'_>> {
    let rest = name.strip_prefix('v')?;
    let (core, beta) = match rest.split_once("-beta.") {
        Some((core, beta)) if with_beta && is_digits(beta) => (core, Some(beta)),
        Some(_) => return None,
        None => (rest, None),
    };
    let mut parts = core.split('.');
    let numbers = [parts.next()?, parts.next()?, parts.next()?];
    if parts.next().is_some() || !numbers.iter().all(|part| is_digits(part)) {
        return None;
    }
    Some(VersionTag {
        numbers,
        is_release: beta.is_none(),
        beta: beta.unwrap_or("0"),
        name,
    })
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// `sort -n` of two numbers written as digits: by value, whatever the zeros in front.
fn by_value(left: &str, right: &str) -> Ordering {
    let (left, right) = (left.trim_start_matches('0'), right.trim_start_matches('0'));
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

/// The newest tag by semantic version order (a release `v1.4.0` is above `v1.4.0-beta.2`); `with_beta` lets beta tags count. Equal versions
/// differ by the line `sort` falls back to: the words of the tag as `_uc_newest` writes them.
fn newest_tag(tags: &[String], with_beta: bool) -> Option<String> {
    // `tr -d '\r'`
    let cleaned: Vec<String> = tags.iter().map(|tag| tag.replace('\r', "")).collect();
    cleaned
        .iter()
        .filter_map(|tag| parse_version(tag, with_beta))
        .max_by(|left, right| {
            let numbers = left
                .numbers
                .iter()
                .zip(&right.numbers)
                .map(|(one, other)| by_value(one, other))
                .find(|order| order.is_ne())
                .unwrap_or(Ordering::Equal);
            numbers
                .then_with(|| left.is_release.cmp(&right.is_release))
                .then_with(|| by_value(left.beta, right.beta))
                .then_with(|| line(left).cmp(&line(right)))
        })
        .map(|tag| tag.name.to_string())
}

/// The line of `_uc_newest` before `sort`: three numbers, `rel`, the beta number and the tag.
fn line(tag: &VersionTag<'_>) -> String {
    let [major, minor, patch] = tag.numbers;
    format!(
        "{major} {minor} {patch} {} {} {}",
        u8::from(tag.is_release),
        tag.beta,
        tag.name
    )
}
