//! The rows a package may carry: `_ext_filter_ix` of scripts/lib/registry-load.sh (its awk), for the rows it prints. A refused row is left
//! out. Pass 1 accepts the rows without the rule for `start`; pass 2 applies that rule against the paths pass 1 accepted.

use std::collections::{BTreeMap, BTreeSet};

/// What the filter needs to know about one package.
pub(super) struct Package<'a> {
    pub(super) name: &'a str,
    pub(super) dir: &'a str,
    /// The first words it owns beyond `ext <name>`.
    pub(super) owned: &'a BTreeSet<String>,
    /// A word it owns that another package has too: word to that package.
    pub(super) taken: &'a BTreeMap<String, String>,
    /// Its manifest says `protocol = [...]`.
    pub(super) protocol: bool,
}

/// The first words of the core registry: `user <first word>` and `sys <second word>`.
pub(super) fn core_first(core_text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for line in core_text.lines() {
        if line.starts_with('#') || line.trim_matches([' ', '\t', '\r']).is_empty() {
            continue;
        }
        let mut columns = line.split('\t');
        let kind = columns.next().unwrap_or_default();
        let words: Vec<&str> = columns
            .next()
            .unwrap_or_default()
            .split(' ')
            .filter(|w| !w.is_empty())
            .collect();
        if kind == "user" {
            if let Some(first) = words.first() {
                found.insert(format!("user {first}"));
            }
        } else if kind == "sys"
            && let Some(second) = words.get(1)
        {
            found.insert(format!("sys {second}"));
        }
    }
    found
}

const RESERVED: [&str; 7] = [
    "list", "enable", "disable", "status", "start", "stop", "svc-run",
];
const SCRIPT_REASON: &str =
    "the script must be a path under scripts/ or @/file in the package, without ..";

fn has_dot_dot(script: &str) -> bool {
    script.split('/').any(|part| part == "..")
}

/// Why the row is refused, `None` when it is accepted (without the rule for `start`).
fn refusal(
    package: &Package<'_>,
    core_first: &BTreeSet<String>,
    fields: &[&str],
) -> Option<String> {
    let kind = fields.first().copied().unwrap_or_default();
    let path = fields.get(1).copied().unwrap_or_default();
    let script = fields.get(2).copied().unwrap_or_default();
    let words: Vec<&str> = path.split(' ').filter(|w| !w.is_empty()).collect();
    let word = |index: usize| words.get(index).copied().unwrap_or_default();
    let name = package.name;
    if RESERVED.contains(&name) {
        return Some(format!("the name {name} is reserved"));
    }
    match kind {
        "user" => {
            if package.owned.contains(word(0)) && words.len() >= 2 {
                if core_first.contains(&format!("user {}", word(0))) {
                    return Some("the word is also a core command".to_string());
                }
                if package.taken.contains_key(word(0)) {
                    return Some("the word is also used by another package".to_string());
                }
            } else if word(0) != "ext" || word(1) != name || words.len() < 3 {
                return Some("a user row must be: ext <name> <command>".to_string());
            }
        }
        "sys" => {
            let owned = word(0) == "sys" && package.owned.contains(word(1)) && words.len() >= 3;
            if owned {
                if core_first.contains(&format!("sys {}", word(1))) {
                    return Some("the word is also a core command".to_string());
                }
                if package.taken.contains_key(word(1)) {
                    return Some("the word is also used by another package".to_string());
                }
            } else if word(0) != "sys" || word(1) != "ext" || word(2) != name || words.len() < 4 {
                return Some("a sys row must be: sys ext <name> <command>".to_string());
            }
        }
        _ => return Some("the kind must be user or sys".to_string()),
    }
    if fields.len() < 6 {
        return Some("a row has at least 6 columns".to_string());
    }
    if script.is_empty() || has_dot_dot(script) || script.starts_with('/') {
        return Some(SCRIPT_REASON.to_string());
    }
    if script.starts_with('@') && !(script.starts_with("@/") && script.len() > 2) {
        return Some(SCRIPT_REASON.to_string());
    }
    if script.starts_with("rust:") {
        return Some("rust: rows belong to the core registry".to_string());
    }
    let flags = fields.get(6).copied().unwrap_or_default();
    if flags.split(',').any(|flag| flag.starts_with("legacy:")) {
        return Some("a legacy: flag belongs to the core registry".to_string());
    }
    None
}

/// The path of the plan row that a `start` row needs (every `start` word replaced by `plan`, one at a time), or none.
fn plan_paths(path: &str) -> Vec<String> {
    let words: Vec<&str> = path.split(' ').filter(|w| !w.is_empty()).collect();
    (0..words.len())
        .filter(|at| words.get(*at) == Some(&"start"))
        .map(|at| {
            words
                .iter()
                .enumerate()
                .map(|(index, word)| if index == at { "plan" } else { word })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// The rows of a package's `commands.tsv` that are accepted, as the lines that go into the registry.
pub(super) fn accepted_rows(
    package: &Package<'_>,
    core_first: &BTreeSet<String>,
    commands: &str,
) -> Vec<String> {
    let lines: Vec<String> = commands
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim_matches([' ', '\t', '\r']).is_empty())
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
        .collect();
    let mut accepted_paths: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::new();
    for pass in 1..=2 {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for line in &lines {
            let fields: Vec<&str> = line.split('\t').collect();
            let path = fields.get(1).copied().unwrap_or_default();
            let mut reason = refusal(package, core_first, &fields);
            let is_sys = fields.first() == Some(&"sys");
            if reason.is_none() && is_sys && pass == 2 {
                let missing = plan_paths(path)
                    .iter()
                    .any(|plan| !accepted_paths.contains(plan));
                if missing {
                    reason = Some("a start row needs its plan row".to_string());
                }
            }
            if reason.is_none() && seen.contains(path) {
                reason = Some("the words are used twice".to_string());
            }
            if reason.is_some() {
                continue;
            }
            seen.insert(path.to_string());
            if pass == 1 {
                accepted_paths.insert(path.to_string());
            } else {
                out.push(finished(package, &fields));
            }
        }
    }
    out
}

/// The row as it goes into the registry: `@/file` made a path in the package, the flag `proto` added for a package with a protocol.
fn finished(package: &Package<'_>, fields: &[&str]) -> String {
    let mut columns: Vec<String> = fields.iter().map(|field| (*field).to_string()).collect();
    let mut changed = false;
    if let Some(script) = columns
        .get(2)
        .and_then(|rest| rest.strip_prefix("@/"))
        .map(str::to_string)
        && let Some(slot) = columns.get_mut(2)
    {
        *slot = format!("{}/{script}", package.dir);
        changed = true;
    }
    let has_proto = columns
        .get(6)
        .is_some_and(|flags| flags.split(',').any(|flag| flag == "proto"));
    if package.protocol && !has_proto {
        while columns.len() < 7 {
            columns.push(String::new());
        }
        if let Some(flags) = columns.get_mut(6) {
            *flags = if flags.is_empty() || flags == "-" {
                "proto".to_string()
            } else {
                format!("{flags},proto")
            };
            changed = true;
        }
    }
    if changed {
        columns.join("\t")
    } else {
        fields.join("\t")
    }
}
