//! The words of `live.sh refresh` for the resources of a core change (`<kind>:<name>`, lib/event-topics.tsv rows `resource.<kind>`).

use super::super::error::{SystemError, SystemErrorKind, SystemName};
use crate::locks::InstanceName;

/// The resource kinds that lib/event-topics.tsv gives a row `resource.<kind>` (tests check it). state-db.py reads `<kind>:<name>`
/// only for these; any other word with a colon is a counter of its own (`reads:jobs-records`), so another kind is never sent.
pub(super) const REFRESH_KINDS: &[&str] = &["instance"];

/// The arguments of `live.sh` for `resources`, and the kinds that could not be named. No resource, or one that cannot be named,
/// asks for every topic (`--all`).
pub(super) fn arguments(resources: &[String]) -> (Vec<&str>, Vec<String>) {
    let unknown = unknown_kinds(resources);
    let mut args = vec!["refresh"];
    if resources.is_empty() || !unknown.is_empty() {
        args.push("--all");
    } else {
        args.extend(resources.iter().map(String::as_str));
    }
    (args, unknown)
}

/// Ok when every resource was named; else one error that names only the kinds. Every topic was asked for already; the caller logs
/// the error as one problem of the job (one journal line).
pub(super) fn unnamed(unknown: &[String]) -> Result<(), SystemError> {
    if unknown.is_empty() {
        return Ok(());
    }
    Err(SystemError::new(
        SystemName::Scripts,
        "refresh every topic, as no row resource.<kind> names its topics, for",
        unknown.join(","),
        SystemErrorKind::Refused,
    ))
}

/// The kinds of the words in `resources` that cannot be sent as they are: a kind without a row, or a name that is not `*` nor an
/// instance name. Each kind once, in order; a kind that is not a plain word is `?`, so no caller text reaches the journal.
fn unknown_kinds(resources: &[String]) -> Vec<String> {
    let mut unknown: Vec<String> = Vec::new();
    for word in resources {
        let (kind, name) = word.split_once(':').unwrap_or((word.as_str(), ""));
        let named = name == "*" || InstanceName::try_from(name.to_string()).is_ok();
        if REFRESH_KINDS.contains(&kind) && named {
            continue;
        }
        let plain = !kind.is_empty()
            && kind.len() <= 32
            && kind
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        let shown = if plain { kind } else { "?" }.to_string();
        if !unknown.contains(&shown) {
            unknown.push(shown);
        }
    }
    unknown
}

/// The longest topic word that is sent; a longer one is no topic of lib/live-topics.tsv or lib/event-topics.tsv.
const TOPIC_LIMIT: usize = 128;

/// The arguments of `live.sh` for `topics` (`refresh <topic>...`), and how many words were left out: a word is sent only when it is
/// a plain topic, `event:<kind>`, `<kind>:<name>` or `@<group>` (letters, digits and `@:._-`, not starting with `-`), so that nothing
/// a unit name brings in reaches the script as an option.
pub(super) fn topic_arguments(topics: &[String]) -> (Vec<&str>, usize) {
    let mut args = vec!["refresh"];
    let mut left_out = 0_usize;
    for topic in topics {
        let plain = !topic.is_empty()
            && topic.len() <= TOPIC_LIMIT
            && !topic.starts_with('-')
            && topic
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"@:._-".contains(&byte));
        if plain {
            args.push(topic.as_str());
        } else {
            left_out = left_out.saturating_add(1);
        }
    }
    (args, left_out)
}

/// Ok when every topic was sent; else one error with the count of the words left out, never the words.
pub(super) fn sent_all(left_out: usize) -> Result<(), SystemError> {
    if left_out == 0 {
        return Ok(());
    }
    Err(SystemError::new(
        SystemName::Scripts,
        "refresh the topics, leaving out words that are no topic",
        left_out.to_string(),
        SystemErrorKind::Refused,
    ))
}
