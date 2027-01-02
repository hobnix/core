//! The rules of the notifier (scripts/lib/notify-rules.tsv, the drop-in folder, the `notify` of the package declarations): kind glob,
//! category, priority, title and message templates; the first rule that matches a kind wins, category `-` is matched and silent.

use super::super::KindFiles;
use super::value::python_str;
use regex::Regex;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub(super) const CATEGORIES: [&str; 7] =
    ["alarm", "lock", "problem", "ok", "start", "stop", "info"];
const PRIORITIES: [&str; 5] = ["min", "low", "default", "high", "urgent"];

/// One rule.
#[derive(Debug, Clone)]
pub(super) struct Rule {
    kind: Regex,
    pub(super) category: String,
    pub(super) priority: String,
    pub(super) title: String,
    pub(super) message: String,
}

/// `fnmatch.translate` of python: `*`, `?` and `[...]` (`[!...]` negated); a `[` without its `]` is itself.
pub(crate) fn glob(pattern: &str) -> Option<Regex> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::from("(?s)^");
    let mut at = 0;
    while let Some(&character) = chars.get(at) {
        at += 1;
        match character {
            '*' => out.push_str(".*"),
            '?' => out.push('.'),
            '[' => {
                let mut end = at;
                if chars.get(end) == Some(&'!') {
                    end += 1;
                }
                if chars.get(end) == Some(&']') {
                    end += 1;
                }
                while chars.get(end).is_some_and(|next| *next != ']') {
                    end += 1;
                }
                let Some(inside) = chars.get(at..end).filter(|_| end < chars.len()) else {
                    out.push_str("\\[");
                    continue;
                };
                let mut set: String = inside.iter().collect::<String>().replace('\\', "\\\\");
                if let Some(rest) = set.strip_prefix('!') {
                    set = format!("^{rest}");
                } else if set.starts_with('^') {
                    set = format!("\\{set}");
                }
                out.push('[');
                out.push_str(&set.replace('[', "\\["));
                out.push(']');
                at = end + 1;
            }
            other => out.push_str(&regex::escape(&other.to_string())),
        }
    }
    out.push('$');
    Regex::new(&out).ok()
}

fn is_category(text: &str) -> bool {
    text == "-" || CATEGORIES.contains(&text)
}

fn is_priority(text: &str) -> bool {
    text == "-" || PRIORITIES.contains(&text)
}

fn rule(columns: &[&str]) -> Option<Rule> {
    let [kind, category, priority, title, message, ..] = columns else {
        return None;
    };
    Some(Rule {
        kind: glob(kind)?,
        category: (*category).to_string(),
        priority: (*priority).to_string(),
        title: (*title).to_string(),
        message: (*message).to_string(),
    })
}

/// The rules of the files, in order; a line that is no rule is a warning.
fn read_rule_files(paths: &[PathBuf], warnings: &mut Vec<String>) -> Vec<Rule> {
    let mut rules = Vec::new();
    for path in paths {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        for (n, line) in text.lines().enumerate() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let columns: Vec<&str> = line.split('\t').collect();
            let fits = columns.len() >= 5
                && columns.get(1).is_some_and(|column| is_category(column))
                && columns.get(2).is_some_and(|column| is_priority(column));
            match rule(&columns).filter(|_| fits) {
                Some(found) => rules.push(found),
                None => warnings.push(format!(
                    "{}:{}: not a rule (kind, category, priority, title, message), skipped",
                    path.display(),
                    n + 1
                )),
            }
        }
    }
    rules
}

/// The rules the packages declare (`notify` in `[[events]]`), by package name.
fn package_rules(kinds: &KindFiles) -> Vec<Rule> {
    kinds
        .declarations()
        .into_values()
        .flatten()
        .filter(|declaration| {
            declaration.category != "-"
                && is_category(&declaration.category)
                && is_priority(&declaration.priority)
        })
        .filter_map(|declaration| {
            rule(&[
                &declaration.kind,
                &declaration.category,
                &declaration.priority,
                &declaration.title,
                &declaration.message,
            ])
        })
        .collect()
}

/// Drop-ins (`*.tsv` of `folder`, by name), the packages, the core file.
pub(super) fn load(
    folder: &Path,
    core: &Path,
    kinds: &KindFiles,
    warnings: &mut Vec<String>,
) -> Vec<Rule> {
    let mut drop_ins: Vec<PathBuf> = std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|extension| extension == "tsv"))
                .collect()
        })
        .unwrap_or_default();
    drop_ins.sort();
    let mut rules = read_rule_files(&drop_ins, warnings);
    rules.extend(package_rules(kinds));
    rules.extend(read_rule_files(&[core.to_path_buf()], warnings));
    rules
}

/// The first rule for `kind`; none for the kinds of the source `notify` (no loop).
pub(super) fn find<'a>(rules: &'a [Rule], kind: &str) -> Option<&'a Rule> {
    if kind.starts_with("notify.") {
        return None;
    }
    rules.iter().find(|rule| rule.kind.is_match(kind))
}

/// The template with each `{name}` replaced by its value (empty when there is none), then `\n` as a line break.
pub(super) fn render(template: &str, values: &Map<String, Value>) -> String {
    static NAME: std::sync::LazyLock<Option<Regex>> =
        std::sync::LazyLock::new(|| Regex::new(r"\{([a-z0-9_]+)\}").ok());
    let filled = match NAME.as_ref() {
        Some(name) => name
            .replace_all(template, |found: &regex::Captures<'_>| {
                found
                    .get(1)
                    .and_then(|key| values.get(key.as_str()))
                    .map(python_str)
                    .unwrap_or_default()
            })
            .into_owned(),
        None => template.to_string(),
    };
    filled.replace("\\n", "\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn globs_match_as_fnmatch_does() {
        let matches =
            |pattern: &str, kind: &str| glob(pattern).is_some_and(|matcher| matcher.is_match(kind));
        assert!(matches("pkg.*", "pkg.sabnzbd.failed"));
        assert!(matches("job.o?", "job.ok"));
        assert!(matches("job.[!x]k", "job.ok"));
        assert!(!matches("job.[o]x", "job.ok"));
        assert!(matches("a[b", "a[b"));
        assert!(!matches("job.ok", "job.okay"));
    }

    #[test]
    fn templates_take_the_values_and_line_breaks() {
        let Value::Object(values) = json!({"subject": "unit-9", "level": "info"}) else {
            unreachable!()
        };
        assert_eq!(render("{subject} done", &values), "unit-9 done");
        assert_eq!(
            render("level {level}\\nx {missing}", &values),
            "level info\nx "
        );
    }
}
