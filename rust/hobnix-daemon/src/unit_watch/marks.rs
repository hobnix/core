//! Which topics a line of `busctl monitor --json=short` marks, as scripts/unit-watch.py read it: the rules of
//! scripts/lib/unit-topics.tsv, the unit from the object path (systemd escapes every byte outside `[A-Za-z0-9]` as `_xx`), and the
//! property `ActiveState` of the interface `org.freedesktop.systemd1.Unit` when the payload has it.

use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

/// The object paths of the units.
const PREFIX: &str = "/org/freedesktop/systemd1/unit/";
/// The interface whose `ActiveState` is read; a signal of another interface of the unit (Service, Mount ...) is no state change.
const UNIT_INTERFACE: &str = "org.freedesktop.systemd1.Unit";
/// The state a unit has when it is not running; it is forgotten then, so that the units remembered are those not inactive.
const INACTIVE: &str = "inactive";

/// One `watch` row: the units it matches, whether only a change into or out of `failed` counts, and the topics it marks.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    pattern: String,
    only_failed: bool,
    topics: Vec<String>,
}

/// The `watch` rows of lib/unit-topics.tsv.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules(Vec<Rule>);

impl Rules {
    /// The `watch` rows of the text of the file; comments, empty lines, `timed` rows and short rows are skipped.
    pub fn parse(text: &str) -> Rules {
        let rules = text
            .lines()
            .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
            .filter_map(
                |line| match line.split('\t').collect::<Vec<_>>().as_slice() {
                    ["watch", pattern, when, topics, ..] => Some(Rule {
                        pattern: (*pattern).to_string(),
                        only_failed: *when == "failed",
                        topics: topics
                            .split(',')
                            .filter(|topic| !topic.is_empty())
                            .map(str::to_string)
                            .collect(),
                    }),
                    _ => None,
                },
            )
            .collect();
        Rules(rules)
    }

    fn matching<'a>(&'a self, unit: &'a str) -> impl Iterator<Item = &'a Rule> + 'a {
        self.0
            .iter()
            .filter(move |rule| fnmatch(rule.pattern.as_bytes(), unit.as_bytes()))
    }
}

/// What a signal of a unit says about its state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// The payload cannot be read: its topics are marked anyway (a wrong refresh is cheap, a missed one waits for the collector).
    Unknown,
    /// The payload is read and `ActiveState` did not change (`SubState`, timestamps): nothing to mark.
    Unchanged,
    /// The new `ActiveState`.
    State(String),
}

/// The unit and what its signal says, or None for a line that is no signal of a unit's own interface.
pub fn parse(line: &str) -> Option<(String, Seen)> {
    let message: Value = serde_json::from_str(line).ok()?;
    let message = message.as_object()?;
    let escaped = message.get("path")?.as_str()?.strip_prefix(PREFIX)?;
    match message.get("member") {
        None | Some(Value::Null) => {}
        Some(member) if member.as_str() == Some("PropertiesChanged") => {}
        Some(_) => return None,
    }
    let unit = unescape(escaped);
    let data = message
        .get("payload")
        .and_then(|payload| payload.get("data"));
    let seen = match data {
        Some(Value::Array(data)) => match data.as_slice() {
            [interface, ..] if interface.as_str() != Some(UNIT_INTERFACE) => return None,
            [_, Value::Object(properties), ..] => active_state(properties),
            // no interface, or properties that are no object
            [..] => Seen::Unknown,
        },
        // a text is indexed by its first letter in unit-watch.py, which is never the interface
        Some(Value::String(_)) => return None,
        _ => Seen::Unknown,
    };
    Some((unit, seen))
}

/// `ActiveState` of the changed properties, which busctl writes as `{"type": "s", "data": "<state>"}`.
fn active_state(properties: &serde_json::Map<String, Value>) -> Seen {
    let value = properties.get("ActiveState");
    let value = match value {
        Some(Value::Object(variant)) => variant.get("data"),
        other => other,
    };
    value
        .and_then(Value::as_str)
        .map_or(Seen::Unchanged, |state| Seen::State(state.to_string()))
}

/// systemd's escaping of a bus path segment undone: every `_xx` (hex) is that byte.
fn unescape(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some((&first, tail)) = rest.split_first() {
        let decoded = match tail {
            [high, low, after @ ..] if first == b'_' => hex(*high)
                .zip(hex(*low))
                .map(|(high, low)| (high * 16 + low, after)),
            _ => None,
        };
        if let Some((byte, after)) = decoded {
            out.push(byte);
            rest = after;
        } else {
            out.push(first);
            rest = tail;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(digit: u8) -> Option<u8> {
    char::from(digit)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}

/// Python's `fnmatch.fnmatchcase`: `*`, `?` and `[...]` (with `!` and ranges); an unclosed `[` is a plain letter.
fn fnmatch(pattern: &[u8], name: &[u8]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some((b'*', rest)) => {
            (0..=name.len()).any(|skip| name.get(skip..).is_some_and(|tail| fnmatch(rest, tail)))
        }
        Some((b'?', rest)) => name
            .split_first()
            .is_some_and(|(_, tail)| fnmatch(rest, tail)),
        Some((b'[', rest)) => match (class(rest), name.split_first()) {
            (Some((is_in, after)), Some((letter, tail))) => is_in(*letter) && fnmatch(after, tail),
            (Some(_), None) => false,
            (None, _) => literal(b'[', rest, name),
        },
        Some((letter, rest)) => literal(*letter, rest, name),
    }
}

fn literal(letter: u8, rest: &[u8], name: &[u8]) -> bool {
    name.split_first()
        .is_some_and(|(first, tail)| *first == letter && fnmatch(rest, tail))
}

/// The class after a `[`: a test for one letter and the pattern after the `]`; None when it is not closed.
fn class(rest: &[u8]) -> Option<(impl Fn(u8) -> bool, &[u8])> {
    let (negated, body) = match rest.split_first() {
        Some((b'!', body)) => (true, body),
        _ => (false, rest),
    };
    // a `]` right after the `[` (or `[!`) is a member
    let close = body
        .iter()
        .skip(1)
        .position(|letter| *letter == b']')
        .map(|at| at + 1)?;
    let members = body.get(..close)?.to_vec();
    let after = body.get(close + 1..)?;
    let is_in = move |letter: u8| {
        let mut found = false;
        let mut at = 0;
        while let Some(&first) = members.get(at) {
            if let (Some(b'-'), Some(&last)) = (members.get(at + 1), members.get(at + 2)) {
                found |= (first..=last).contains(&letter);
                at += 3;
            } else {
                found |= first == letter;
                at += 1;
            }
        }
        found != negated
    };
    Some((is_in, after))
}

/// The last `ActiveState` of each unit a rule matches, and the topics a signal marks.
#[derive(Debug, Default)]
pub struct Watcher {
    rules: Rules,
    last: HashMap<String, String>,
}

impl Watcher {
    /// A watcher that has seen nothing yet.
    pub fn new(rules: Rules) -> Watcher {
        Watcher {
            rules,
            last: HashMap::new(),
        }
    }

    /// The topics one signal marks, or None when it is no change (the same state again, or no new `ActiveState`). Some with no
    /// topic is a change of a unit no rule names. A unit no rule matches is not remembered; one that turns inactive is forgotten.
    pub fn topics_for(&mut self, unit: &str, seen: &Seen) -> Option<BTreeSet<String>> {
        let state = match seen {
            Seen::Unchanged => return None,
            Seen::Unknown => None,
            Seen::State(state) => Some(state.as_str()),
        };
        let old = self.last.get(unit).cloned();
        if let Some(state) = state {
            if old.as_deref() == Some(state) {
                return None;
            }
            if state == INACTIVE {
                self.last.remove(unit);
            } else if self.rules.matching(unit).next().is_some() {
                self.last.insert(unit.to_string(), state.to_string());
            }
        }
        let instance = instance(unit);
        let mut topics = BTreeSet::new();
        for rule in self.rules.matching(unit) {
            let failed = |value: Option<&str>| value == Some("failed");
            if rule.only_failed && state.is_some() && !failed(state) && !failed(old.as_deref()) {
                continue;
            }
            for topic in &rule.topics {
                match (topic.contains("%i"), instance) {
                    (false, _) => topics.insert(topic.clone()),
                    (true, Some(instance)) => topics.insert(topic.replace("%i", instance)),
                    (true, None) => false,
                };
            }
        }
        Some(topics)
    }
}

/// The instance of a template unit: `hs-ext-svc@confinefx.service` gives `confinefx`; None without `@` or with an empty instance.
fn instance(unit: &str) -> Option<&str> {
    let (_, after) = unit.split_once('@')?;
    let instance = after.rsplit_once('.').map_or(after, |(name, _)| name);
    (!instance.is_empty()).then_some(instance)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_as_fnmatch_does() {
        let cases = [
            ("hs-job-*.service", "hs-job-pool-1.service", true),
            ("hs-job-*.service", "hs-jobs.service", false),
            ("b[u]lk-mount.service", "bulk-mount.service", true),
            ("b[!u]lk-mount.service", "bulk-mount.service", false),
            ("zfs-scrub*.service", "zfs-scrub@tank.service", true),
            ("[a-c]?", "bx", true),
            ("[a-c]?", "dx", false),
            ("a[b", "a[b", true),
            ("[]]", "]", true),
            ("*", "", true),
        ];
        for (pattern, name, expected) in cases {
            assert_eq!(
                fnmatch(pattern.as_bytes(), name.as_bytes()),
                expected,
                "{pattern} {name}"
            );
        }
    }

    #[test]
    fn a_path_segment_is_unescaped() {
        assert_eq!(unescape("hs_2djob_2da_2eservice"), "hs-job-a.service");
        assert_eq!(unescape("a_2"), "a_2");
        assert_eq!(unescape("_zz_40"), "_zz@");
    }

    #[test]
    fn the_instance_is_between_the_at_and_the_suffix() {
        assert_eq!(instance("hs-ext-svc@confinefx.service"), Some("confinefx"));
        assert_eq!(instance("hs-ext-svc@.service"), None);
        assert_eq!(instance("docker.service"), None);
    }

    #[test]
    fn units_that_turn_inactive_are_forgotten() {
        let rules = Rules::parse("watch\ths-job-*.service\tall\tjobs-running\tr\n");
        let mut watcher = Watcher::new(rules);
        let state = |word: &str| Seen::State(word.to_string());
        assert!(
            watcher
                .topics_for("hs-job-a.service", &state("active"))
                .is_some()
        );
        assert!(
            watcher
                .topics_for("hs-job-a.service", &state("active"))
                .is_none()
        );
        assert!(
            watcher
                .topics_for("hs-job-a.service", &state("inactive"))
                .is_some()
        );
        assert!(watcher.last.is_empty());
        assert!(
            watcher
                .topics_for("sshd.service", &state("active"))
                .is_some()
        );
        assert!(watcher.last.is_empty());
    }
}
