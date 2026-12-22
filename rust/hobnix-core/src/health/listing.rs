//! The list of the problems as `scripts/health-check.sh --list` prints it (`hs sys health list`): key, text, whether it is acknowledged, since when
//! it is open, the channels that took the last message, until when the acknowledgement lasts and who acknowledged it. The acknowledgements, the
//! file of the times and the file of the channels are read here; nothing is written (the script writes the file of the times at each run: a later
//! step does that).

use super::Problem;
use crate::Result;
use crate::ops::notify::tab_fields;
use crate::system::Host;
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

/// What the file of the acknowledgements says at a time.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Acks {
    /// The acknowledged keys with the end (`-` when it has none) and who acknowledged.
    pub(super) acked: BTreeMap<String, (String, String)>,
    /// The keys whose acknowledgement ran out, in the order of the file.
    pub(super) expired: Vec<String>,
}

/// The lines `while read` takes from a text: a last line without a newline is not read.
fn read_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    lines.pop();
    lines
}

/// `[[ x =~ ^[0-9]+$ ]]`.
fn is_number(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|character| character.is_ascii_digit())
}

/// `${text:--}`.
fn or_dash(text: &str) -> String {
    if text.is_empty() { "-" } else { text }.to_string()
}

/// The acknowledgements of the script: key, time, until (seconds or `-`), who and a note. One that is past its end is over.
pub(super) fn parse_acks(text: &str, now: i64) -> Acks {
    let mut acks = Acks::default();
    for line in read_lines(text) {
        let [key, _, until, who, _] = tab_fields::<5>(line);
        if key.is_empty() {
            continue;
        }
        if is_number(until) && until.parse::<i64>().is_ok_and(|end| end < now) {
            acks.expired.push(key.to_string());
            continue;
        }
        acks.acked
            .insert(key.to_string(), (or_dash(until), or_dash(who)));
    }
    acks
}

/// The file of the times: the last number of each key (`read -r sk st`; `[[ st =~ ^[0-9]+$ ]]`).
pub(super) fn parse_since(text: &str) -> BTreeMap<String, String> {
    let mut since = BTreeMap::new();
    for line in read_lines(text) {
        let [key, time] = tab_fields::<2>(line);
        if is_number(time) {
            since.insert(key.to_string(), time.to_string());
        }
    }
    since
}

/// `chan_told_get`: the third column of each row of the key that has one, a line each; `-` when there is none.
fn told(text: Option<&str>, key: &str) -> String {
    let found: Vec<&str> = text
        .into_iter()
        .flat_map(|text| text.split('\n'))
        .filter_map(|line| {
            let columns: Vec<&str> = line.split('\t').collect();
            let channels = columns.get(2).copied().unwrap_or_default();
            (columns.first() == Some(&key) && !channels.is_empty()).then_some(channels)
        })
        .collect();
    if found.is_empty() {
        "-".to_string()
    } else {
        found.join("\n")
    }
}

/// `is_acked` of scripts/health-ack.sh: `awk -F'\t' '$1 == k && !($3 ~ /^[0-9]+$/ && $3 + 0 < now)'` over every line.
pub(super) fn is_acked(text: &str, key: &str, now: i64) -> bool {
    text.split('\n').any(|line| {
        let columns: Vec<&str> = line.split('\t').collect();
        let until = columns.get(2).copied().unwrap_or_default();
        columns.first() == Some(&key)
            && !(is_number(until) && until.parse::<i64>().is_ok_and(|end| end < now))
    })
}

/// The problems with their acknowledgements, as the change scripts read the list.
pub(super) fn listed(host: &Host, problems: &[Problem], now: i64) -> Result<Vec<super::Listed>> {
    let acks = host
        .health_state()
        .acknowledgements_text()?
        .map(|text| parse_acks(&text, now))
        .unwrap_or_default();
    Ok(problems
        .iter()
        .map(|problem| super::Listed {
            key: problem.key.clone(),
            text: problem.text.clone(),
            is_acked: acks.acked.contains_key(&problem.key),
        })
        .collect())
}

/// The lines of `--list` for these problems.
pub(super) fn list_lines(host: &Host, problems: &[Problem], now: i64) -> Result<String> {
    let state = host.health_state();
    let acks = state
        .acknowledgements_text()?
        .map(|text| parse_acks(&text, now))
        .unwrap_or_default();
    let since = state
        .since_text()?
        .map(|text| parse_since(&text))
        .unwrap_or_default();
    let told_text = host.notify_channels().told_text()?;
    let mut lines = String::new();
    for problem in problems {
        let key = problem.key.as_str();
        let (until, who) = acks
            .acked
            .get(key)
            .map_or(("-".to_string(), "-".to_string()), Clone::clone);
        let first_seen = since.get(key).cloned().unwrap_or_else(|| now.to_string());
        let row = [
            key,
            &problem.text,
            if acks.acked.contains_key(key) {
                "acked"
            } else {
                "-"
            },
            &first_seen,
            &told(told_text.as_deref(), key),
            &until,
            &who,
        ];
        lines.push_str(&row.join("\t"));
        lines.push('\n');
    }
    Ok(lines)
}
