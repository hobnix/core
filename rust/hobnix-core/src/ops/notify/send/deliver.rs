//! `notify send`: what `scripts/notify.sh` does with a message that is not a dry run: the journal, the channels in turn, what the quiet hours
//! hold back and send later, the bookkeeping of every send (`.results`, `.told`, the events). A failure of one channel never stops the
//! others, and a message that cannot be delivered ends with 0 unless the caller is strict.

use super::{Routed, SendWords, class_of, route, wanted};
use crate::Result;
use crate::system::{Delivery, Host};

/// The exit code of a message that no channel took when the caller wants to know (`HS_NOTIFY_STRICT`).
const EXIT_NOT_DELIVERED: u8 = 1;

/// What one call of `deliver` is about.
struct Message<'a> {
    title: &'a str,
    text: &'a str,
    category: &'a str,
    priority: &'a str,
    /// `respect`, `ignore` or `all`.
    mode: &'a str,
    /// None: the class of the category.
    class: Option<&'a str>,
    payload_file: &'a str,
}

/// `deliver`: the channels (all, or those with the quiet rule) that carry the class, in turn. True when no channel wanted the message or at
/// least one took it.
fn deliver(host: &Host, message: &Message<'_>, keys: &str) -> Result<bool> {
    let channels = host.notify_channels();
    let route = host.notify_route();
    let class = message.class.unwrap_or_else(|| class_of(message.category));
    let mut attempted = 0usize;
    let mut told: Vec<String> = Vec::new();
    for name in wanted(host, message.priority, message.mode, class)? {
        let Some(channel) = channels.load(&name)? else {
            continue;
        };
        attempted += 1;
        let delivery = Delivery {
            category: message.category,
            payload_file: message.payload_file,
            priority: message.priority,
            title: message.title,
            message: message.text,
        };
        let answer = channels.send(&channel, &delivery)?;
        if answer.as_ref().is_some_and(|answer| answer.is_good) {
            told.push(name.clone());
            channels.record_result(&name, "ok", "")?;
            drop(
                host.scripts()
                    .emit_event("notify.sent", &name, message.title, None, None),
            );
            continue;
        }
        let said = answer.map(|answer| answer.said).unwrap_or_default();
        let reason = if said.is_empty() { "no answer" } else { &said };
        channels.record_result(&name, "failed", reason)?;
        drop(host.scripts().emit_event(
            "notify.failed",
            &name,
            &[message.title, ": ", reason].concat(),
            None,
            None,
        ));
        route.journal(&format!(
            "could not send '{}' to channel {name}: {}",
            message.title,
            said.replace('\n', " ")
        ))?;
    }
    // the problems this message is about: who took it is kept per problem
    if !keys.is_empty() {
        channels.record_told(keys, &told)?;
    }
    Ok(!told.is_empty() || attempted == 0)
}

/// `flush_held`: what the quiet hours held back goes out first, as one message, as soon as the window is over.
fn flush_held(host: &Host, keys: &str) -> Result<()> {
    let route = host.notify_route();
    if route.held_count()? == 0 {
        return Ok(());
    }
    let Some((title, text)) = route.held_digest()? else {
        return Ok(());
    };
    route.journal(&format!("[default] {title}"))?;
    let full_title = [route.machine_name()?.as_str(), ": ", &title].concat();
    let message = Message {
        title: &full_title,
        text: &text,
        category: "info",
        priority: "default",
        mode: "respect",
        class: Some("digest"),
        payload_file: "",
    };
    if deliver(host, &message, keys)? {
        route.clear_held()?;
    }
    Ok(())
}

/// The message as the journal gets it: no markdown, one line.
fn journal_line(routed: &Routed) -> String {
    let plain = routed.message.replace('`', "").replace("**", "");
    format!(
        "[{}] {}: {}",
        routed.priority,
        routed.title,
        plain.replace('\n', "; ")
    )
}

/// Sends the message of `words` as `notify.sh` does; the exit code, or None when the words are not usable (the script prints its usage and
/// ends with 1).
///
/// # Errors
/// What the reads of the machine report.
pub fn send(host: &Host, words: &SendWords) -> Result<Option<u8>> {
    let Some(routed) = route(host, words)? else {
        return Ok(None);
    };
    let keys = words.keys.as_str();
    let outcome = |taken: bool| {
        if taken || !words.is_strict {
            0
        } else {
            EXIT_NOT_DELIVERED
        }
    };
    if words.flush {
        if !routed.is_quiet {
            flush_held(host, keys)?;
        }
        return Ok(Some(0));
    }
    let message = |mode, class| Message {
        title: &routed.title,
        text: &routed.message,
        category: &routed.category,
        priority: &routed.priority,
        mode,
        class,
        payload_file: &words.payload_file,
    };
    let route_facts = host.notify_route();
    if routed.class != "heartbeat" {
        route_facts.journal(&journal_line(&routed))?;
    }
    if routed.class == "heartbeat" {
        // every 15 minutes, not held, not in the journal; the channels that carry it get it at once
        let taken = deliver(host, &message("all", Some("heartbeat")), keys)?;
        return Ok(Some(outcome(taken)));
    }
    if routed.is_held {
        // a failure to keep it is not looked at: `|| true`
        route_facts.hold(
            &routed.title,
            &routed.message,
            &routed.priority,
            &routed.category,
        )?;
        drop(
            host.scripts()
                .emit_event("notify.held", &routed.category, &routed.title, None, None),
        );
        // the channels that ignore the quiet hours get it now
        deliver(host, &message("ignore", None), keys)?;
        return Ok(Some(0));
    }
    if !routed.is_quiet {
        flush_held(host, keys)?;
    }
    let taken = deliver(host, &message("all", None), keys)?;
    Ok(Some(outcome(taken)))
}
