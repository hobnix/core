//! What a run of `scripts/health-check.sh` sends: the problems that are not acknowledged, then the message (`--dry-run` shows it, `report` sends it). The decision is the script's:
//! a message goes when the set of keys changed since the last message (`health.state`), or when the same set has stood for a day.

use super::Problem;
use crate::Result;
use crate::system::Host;

/// Unchanged problems are sent again after this many seconds (`remind` of the script).
const REMIND_SECONDS: i64 = 86_400;

/// What a dry run says: the lines before the message, and the message that would go (None: nothing is to be sent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DryRun {
    /// The text to print first.
    pub lines: String,
    /// The words of `notify.sh --dry-run`: title, message, priority and category.
    pub message: Option<[String; 4]>,
}

/// What follows a colon of `rest` (the `*:` of a pattern such as `zfs:*:missing` lets the star take any text, colons too).
fn after_colons(rest: &str) -> impl Iterator<Item = &str> {
    rest.match_indices(':')
        .filter_map(|(at, _)| rest.get(at + 1..))
}

/// The keys of the `case` of the script that point at the guided workflow of a storage incident: the first key that matches
/// decides; `zfs:*:scrub-*` and `zfs:*:missing` match and do nothing, and the next key is looked at.
fn is_storage_problem(keys: &[&str]) -> bool {
    for key in keys {
        if let Some(rest) = key.strip_prefix("zfs:") {
            let is_quiet = after_colons(rest).any(|tail| tail.starts_with("scrub-"))
                || rest.ends_with(":missing");
            if is_quiet {
                continue;
            }
            return true;
        }
        let is_bulk = key.strip_prefix("bulk:").is_some_and(|rest| {
            after_colons(rest)
                .any(|tail| tail.starts_with(|first: char| first.is_ascii_uppercase()))
        });
        let is_disk = key.strip_prefix("disk:").is_some_and(|rest| {
            [":smart", ":bad", ":pending"]
                .iter()
                .any(|ending| rest.ends_with(ending))
        });
        if is_bulk || *key == "bulk:no-parity" || is_disk {
            return true;
        }
    }
    false
}

fn priority(keys: &[&str]) -> &'static str {
    let is_urgent = keys.iter().any(|key| {
        key.strip_prefix("forecast:")
            .is_some_and(|rest| rest.ends_with(":urgent"))
    });
    if is_urgent { "urgent" } else { "high" }
}

fn body(heading: &str, texts: &[&str], incident: &str) -> String {
    let mut lines = vec![heading];
    lines.extend_from_slice(texts);
    if !incident.is_empty() {
        lines.push(incident);
    }
    lines.join("\n")
}

/// `health.state`: the time of the last message (0 when it is no number) and the keys it listed, sorted by their bytes. The script sorts in
/// the C locale too, so the same set is the same text whoever wrote the file.
fn last_message(host: &Host) -> Result<(i64, String)> {
    let state = host
        .health_state()
        .message_state_text()?
        .unwrap_or_default();
    let mut state_lines = state.split('\n');
    let first = state_lines.next().unwrap_or_default();
    let is_number = !first.is_empty() && first.bytes().all(|byte| byte.is_ascii_digit());
    let last = if is_number {
        first.parse().unwrap_or(0)
    } else {
        0
    };
    let mut old: Vec<&str> = state_lines.filter(|key| !key.is_empty()).collect();
    old.sort_unstable();
    Ok((last, old.join("\n")))
}

/// What the run does after the problems.
pub(super) struct Decision {
    /// The text to print before the message is sent.
    pub(super) lines: String,
    /// Title, message, priority and category of the message; None when nothing is to be sent.
    pub(super) message: Option<[String; 4]>,
    /// The keys of the open problems, sorted by their bytes, one a line: what `health.state` keeps.
    pub(super) keys: String,
}

/// The decision of the script after the problems: what to say about acknowledged ones and which message goes.
pub(super) fn decide(host: &Host, open: &[&Problem], acked: usize, now: i64) -> Result<Decision> {
    let (last, old) = last_message(host)?;
    let old = old.as_str();
    let mut sorted: Vec<&str> = open.iter().map(|problem| problem.key.as_str()).collect();
    sorted.sort_unstable();
    let new = sorted.join("\n");
    let keys: Vec<&str> = open.iter().map(|problem| problem.key.as_str()).collect();
    let texts: Vec<&str> = open.iter().map(|problem| problem.text.as_str()).collect();
    let incident = if is_storage_problem(&keys) {
        host.scripts().incident_alert_line()
    } else {
        String::new()
    };
    let mut lines = String::from("\n");
    if acked > 0 {
        for word in [
            &acked.to_string(),
            " acknowledged problem(s) are not counted. See: hs health ack\n",
        ] {
            lines.push_str(word);
        }
    }
    let name = host.health_state().host_name()?;
    let count = format!("{} problem(s)", texts.len());
    let send = |title: String, text: String, priority: &str, category: &str| {
        Some([title, text, priority.to_string(), category.to_string()])
    };
    let message = if new != old && !new.is_empty() {
        send(
            format!("{name}: {count}"),
            body("**Needs attention**", &texts, &incident),
            priority(&keys),
            "problem",
        )
    } else if new != old {
        send(
            format!("{name}: all clear"),
            "**All clear.** The problems reported earlier are gone.".to_string(),
            "default",
            "ok",
        )
    } else if !new.is_empty() && now - last >= REMIND_SECONDS {
        send(
            format!("{name}: still {count}"),
            body("**Still open since the last message**", &texts, &incident),
            priority(&keys),
            "problem",
        )
    } else {
        lines.push_str("Nothing to send: unchanged since the last message.\n");
        None
    };
    Ok(Decision {
        lines,
        message,
        keys: new,
    })
}

/// The dry run: the open problems (or `No problems found.`), a blank line, the count of acknowledged ones, and the message.
pub(super) fn run(host: &Host, found: &[Problem], is_acked: &[bool], now: i64) -> Result<DryRun> {
    let open: Vec<&Problem> = found
        .iter()
        .zip(is_acked)
        .filter(|(_, acked)| !**acked)
        .map(|(problem, _)| problem)
        .collect();
    let acked = is_acked.iter().filter(|acked| **acked).count();
    let mut lines = String::new();
    if open.is_empty() {
        lines.push_str("No problems found.\n");
    }
    for problem in &open {
        lines.push_str(&problem.text);
        lines.push('\n');
    }
    let decision = decide(host, &open, acked, now)?;
    lines.push_str(&decision.lines);
    Ok(DryRun {
        lines,
        message: decision.message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_of_a_storage_incident_are_those_of_the_script() {
        for key in [
            "zfs:tank:DEGRADED",
            "bulk:d1:Missing",
            "bulk:no-parity",
            "disk:sda:smart",
            "disk:x:bad",
            "disk:x:pending",
        ] {
            assert!(is_storage_problem(&[key]), "{key}");
        }
        for key in [
            "zfs:tank:scrub-late",
            "zfs:tank:missing",
            "disk:sda:smart-failing",
            "bulk:d1:missing",
            "expiry:a:soon",
        ] {
            assert!(!is_storage_problem(&[key]), "{key}");
        }
    }

    #[test]
    fn a_quiet_zfs_key_leaves_the_next_key_to_decide() {
        assert!(is_storage_problem(&["zfs:tank:missing", "disk:sda:smart"]));
        assert!(!is_storage_problem(&["zfs:tank:missing", "expiry:a:soon"]));
    }

    #[test]
    fn a_forecast_below_seven_days_is_urgent() {
        assert_eq!(priority(&["forecast:tank:urgent"]), "urgent");
        assert_eq!(priority(&["forecast:tank:soon"]), "high");
    }
}
