//! `notify send --dry-run`: what `scripts/notify.sh --dry-run` prints about a push message, without sending, holding or writing anything. The
//! routing is `route_*` of scripts/lib/notify-route.sh and `wanted_channels` of notify.sh. The sending itself is a later step; until then
//! the script does it (ADR 0034: it stays a script that works without this program).

mod body;
pub(crate) mod deliver;
#[cfg(test)]
mod tests;

use crate::Result;
use crate::system::Host;
use regex::Regex;
use std::cmp::Ordering;

/// What the words of `notify.sh` ask for.
#[derive(Debug, Clone, Default)]
pub struct SendWords {
    /// `--flush`: what the quiet hours held back.
    pub flush: bool,
    /// `--category`; empty when not given.
    pub category: String,
    /// The title, the message and the priority, as given.
    pub args: Vec<String>,
    /// `--payload-file`; empty when not given.
    pub payload_file: String,
    /// `HS_NOTIFY_KEYS`: the problems this message is about, comma separated; empty when none.
    pub keys: String,
    /// `HS_NOTIFY_STRICT` is set: a message that no channel took ends with 1.
    pub is_strict: bool,
}

/// `route_rank`: `min` 1, `low` 2, `high` 4, `urgent` 5, anything else 3.
pub(super) fn rank(priority: &str) -> u8 {
    match priority {
        "min" => 1,
        "low" => 2,
        "high" => 4,
        "urgent" => 5,
        _ => 3,
    }
}

/// `chan_class`: the class of the channels that carry a message of this category.
pub(super) fn class_of(category: &str) -> &'static str {
    match category {
        "alarm" | "lock" | "problem" => "alarm",
        "heartbeat" => "heartbeat",
        _ => "status",
    }
}

/// `_route_min`: `HH:MM` as minutes since midnight.
fn minutes(text: &str) -> Option<u32> {
    let (hours, rest) = text.split_once(':')?;
    let well_formed =
        |part: &str| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit());
    if !well_formed(hours) || !well_formed(rest) {
        return None;
    }
    let (hours, minutes) = (hours.parse::<u32>().ok()?, rest.parse::<u32>().ok()?);
    (hours <= 23 && minutes <= 59 && hours / 10 <= 2).then_some(hours * 60 + minutes)
}

/// `route_quiet_now`: whether the quiet hours (`HH:MM-HH:MM`, may cross midnight) hold now.
pub(super) fn is_quiet(host: &Host) -> Result<bool> {
    let route = host.notify_route();
    let spec = route.quiet_hours()?;
    let shape = Regex::new("^([0-9:]+)-([0-9:]+)$");
    let Some(parts) = shape.ok().and_then(|shape| {
        shape
            .captures(&spec)
            .map(|found| (found[1].to_string(), found[2].to_string()))
    }) else {
        return Ok(false);
    };
    let (Some(from), Some(to), Some(now)) = (
        minutes(&parts.0),
        minutes(&parts.1),
        minutes(&route.now_hm()?),
    ) else {
        return Ok(false);
    };
    Ok(match from.cmp(&to) {
        Ordering::Equal => false,
        Ordering::Less => now >= from && now < to,
        Ordering::Greater => now >= from || now < to,
    })
}

/// `wanted_channels`: the enabled channels that carry the class, have the quiet rule (or any, for `all`) and want a message of this priority.
pub(super) fn wanted(host: &Host, priority: &str, mode: &str, class: &str) -> Result<Vec<String>> {
    let channels = host.notify_channels();
    let mut going = Vec::new();
    for name in channels.names()? {
        let Some(channel) = channels.load(&name)? else {
            continue;
        };
        if channel.enabled != "yes" || !channel.categories_are(class) {
            continue;
        }
        if mode != "all" && channel.quiet != mode {
            continue;
        }
        if class != "heartbeat" && priority != "urgent" && rank(priority) < rank(&channel.minprio) {
            continue;
        }
        going.push(name);
    }
    Ok(going)
}

/// What the words of a message come to, before any channel is asked.
struct Routed {
    title: String,
    message: String,
    category: String,
    icon: &'static str,
    priority: String,
    class: &'static str,
    is_quiet: bool,
    is_held: bool,
}

/// The routing of the words; None when they are not usable (the script prints its usage and ends with 1). A flush is a message of `flush`.
fn route(host: &Host, words: &SendWords) -> Result<Option<Routed>> {
    let flush = ["flush".to_string(), "flush".to_string()];
    let args: &[String] = if words.flush {
        if !words.args.is_empty() {
            return Ok(None);
        }
        &flush
    } else {
        &words.args
    };
    let [title, message, rest @ ..] = args else {
        return Ok(None);
    };
    if rest.len() > 1 {
        return Ok(None);
    }
    let given = rest.first().map_or("", String::as_str);
    let category = if words.category.is_empty() {
        body::category_for(if given.is_empty() { "default" } else { given }).to_string()
    } else {
        words.category.clone()
    };
    let (icon, default_priority) = body::category_facts(&category);
    let priority = if given.is_empty() {
        default_priority
    } else {
        given
    }
    .to_string();
    let class = class_of(&category);
    let is_quiet = is_quiet(host)?;
    let is_held = is_quiet && rank(&priority) < 4 && class != "heartbeat";
    Ok(Some(Routed {
        title: title.clone(),
        message: message.clone(),
        category,
        icon,
        priority,
        class,
        is_quiet,
        is_held,
    }))
}

/// The lines `notify.sh --dry-run` prints; None when the words are not usable (the script prints its usage and ends with 1).
///
/// # Errors
/// What the reads of the machine report.
pub fn dry_run(host: &Host, words: &SendWords) -> Result<Option<String>> {
    if words.flush && words.args.is_empty() {
        let held = host.notify_route().held_count()?;
        return Ok(Some(format!("held: {held} message(s)\n")));
    }
    let Some(routed) = route(host, words)? else {
        return Ok(None);
    };
    let going = wanted(
        host,
        &routed.priority,
        if routed.is_held { "ignore" } else { "all" },
        routed.class,
    )?;
    let mut lines = vec![if host.notify_channels().names()?.is_empty() {
        "No notifyUrl set, would only write to the journal:".to_string()
    } else if let Some(first) = going.first() {
        format!("Would send to {first}:")
    } else {
        "Would send to no channel:".to_string()
    }];
    lines.push(format!("  {:<10}{}", "title:", routed.title));
    lines.push(format!("  {:<10}{}", "priority:", routed.priority));
    lines.push(format!(
        "  {:<10}{} ({})",
        "category:", routed.category, routed.icon
    ));
    if routed.is_held {
        lines.push("  route:    held until the quiet hours end".to_string());
    }
    lines.extend(
        going
            .iter()
            .skip(1)
            .map(|name| format!("  also to:  {name}")),
    );
    let text = body::body(host, &routed.message, &routed.category)?;
    let mut answer: String = lines.into_iter().map(|line| line + "\n").collect();
    // `sed` of the script keeps a missing line break at the end of its input: the last line of the body has none, and an empty body no line
    if !text.is_empty() {
        let indented: Vec<String> = text.split('\n').map(|line| format!("  {line}")).collect();
        answer.push_str(&indented.join("\n"));
    }
    Ok(Some(answer))
}
