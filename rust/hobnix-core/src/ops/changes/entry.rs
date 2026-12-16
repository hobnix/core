//! One entry of the changelog, read and checked as `parse` of scripts/lib/changelog.py does it: what fails a rule is skipped, not reported.

use crate::ops::pyformat::is_py_space;
use crate::system::Changelog;
use toml::{Table, Value};

/// A valid entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) id: String,
    pub(super) date: String,
    pub(super) kind: String,
    pub(super) title: String,
    pub(super) docs: String,
    pub(super) body: String,
}

const KINDS: [&str; 4] = ["feature", "fix", "change", "security"];
const KEYS: [&str; 5] = ["date", "type", "title", "docs", "body"];
const LONGEST_TITLE: usize = 100;
const LONGEST_BODY: usize = 1000;
/// The line breaks of `str.splitlines()` beside `\n`, which the web would break a row at.
const OTHER_BREAKS: [char; 8] = [
    '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
];

/// The entry in the file `name` with this text; None when it breaks a rule of the format.
pub(super) fn parse(name: &str, text: &str, changelog: &dyn Changelog) -> Option<Entry> {
    let (file_date, id) = name_parts(name)?;
    // `tomllib` makes `\r\n` of a file saved on Windows a `\n` before it reads
    let table: Table = text.replace("\r\n", "\n").parse().ok()?;
    if table.keys().any(|key| !KEYS.contains(&key.as_str())) {
        return None;
    }
    let mut fields = Vec::new();
    for (key, value) in &table {
        let Value::String(written) = value else {
            return None;
        };
        fields.push((key.as_str(), written.as_str()));
    }
    let field = |key: &str| {
        fields
            .iter()
            .find(|(found, _)| *found == key)
            .map(|(_, value)| *value)
    };
    let (date, kind, title) = (field("date")?, field("type")?, field("title")?);
    if !is_real_day(date) || date != file_date || !KINDS.contains(&kind) {
        return None;
    }
    let breaks_title = title.contains('\n') || title.contains(OTHER_BREAKS);
    if !(1..=LONGEST_TITLE).contains(&title.chars().count()) || title.contains('\t') || breaks_title
    {
        return None;
    }
    let body = field("body").unwrap_or_default();
    if body.chars().count() > LONGEST_BODY || body.contains('\t') || body.contains(OTHER_BREAKS) {
        return None;
    }
    let docs = field("docs");
    if docs.is_some_and(|docs| !docs_exist(docs, changelog)) {
        return None;
    }
    Some(Entry {
        id: id.to_string(),
        date: date.to_string(),
        kind: kind.to_string(),
        title: title.to_string(),
        docs: docs.unwrap_or_default().to_string(),
        body: body.to_string(),
    })
}

/// `^(\d{4}-\d{2}-\d{2})-[a-z0-9][a-z0-9-]{0,60}\.toml$`: the date of the name and the name without its ending.
fn name_parts(name: &str) -> Option<(&str, &str)> {
    let id = name.strip_suffix(".toml")?;
    let (date, slug) = (id.get(..10)?, id.get(11..)?);
    let is_slug = !slug.is_empty()
        && slug.len() <= 61
        && slug.starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
        && slug
            .chars()
            .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-');
    (id.get(10..11) == Some("-") && has_date_shape(date) && is_slug).then_some((date, id))
}

/// `\d{4}-\d{2}-\d{2}` with ASCII digits.
fn has_date_shape(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(place, byte)| match place {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

/// A date that exists, in the shape `YYYY-MM-DD` (`datetime.date.fromisoformat` and a full match of that shape); also what `date -d` takes for `--since`.
pub(super) fn is_real_day(text: &str) -> bool {
    if !has_date_shape(text) {
        return false;
    }
    let number =
        |from: usize, to: usize| text.get(from..to).and_then(|part| part.parse::<u32>().ok());
    let (Some(year), Some(month), Some(day)) = (number(0, 4), number(5, 7), number(8, 10)) else {
        return false;
    };
    let is_leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let longest = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=longest).contains(&day)
}

/// `^([a-z0-9][a-z0-9-]*)(?:#([a-z0-9_-]+))?$` (the `$` also takes a line break at the end), the guide `docs/<guide>.md` has to be there, and
/// the heading of the anchor too.
fn docs_exist(docs: &str, changelog: &dyn Changelog) -> bool {
    let shape = docs.strip_suffix('\n').unwrap_or(docs);
    let (guide, anchor) = match shape.split_once('#') {
        Some((guide, anchor)) => (guide, Some(anchor)),
        None => (shape, None),
    };
    let is_guide = guide
        .starts_with(|first: char| first.is_ascii_lowercase() || first.is_ascii_digit())
        && guide
            .chars()
            .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-');
    let is_anchor = anchor.is_none_or(|anchor| {
        !anchor.is_empty()
            && anchor.chars().all(|letter| {
                letter.is_ascii_lowercase()
                    || letter.is_ascii_digit()
                    || letter == '_'
                    || letter == '-'
            })
    });
    if !is_guide || !is_anchor {
        return false;
    }
    let Ok(Some(text)) = changelog.guide_text(guide) else {
        return false;
    };
    anchor.is_none_or(|anchor| anchors(&text).iter().any(|found| found == anchor))
}

/// The heading ids of a guide, with the rule of the web (`anchors` of scripts/lib/changelog.py).
fn anchors(guide: &str) -> Vec<String> {
    // the lines as Python reads a file: a line break is `\n`, `\r\n` or `\r`
    let text = guide.replace("\r\n", "\n").replace('\r', "\n");
    text.split('\n').filter_map(heading_id).collect()
}

/// `^#{1,6} +(.*?)\s*$` and the id of its text: lower case, without what is no letter, digit, `_`, white space or `-`, trimmed, white space as `-`.
fn heading_id(line: &str) -> Option<String> {
    let hashes = line
        .chars()
        .take_while(|character| *character == '#')
        .count();
    let rest = line.get(hashes..)?;
    if !(1..=6).contains(&hashes) || !rest.starts_with(' ') {
        return None;
    }
    let heading = rest.trim_start_matches(' ').trim_end_matches(is_py_space);
    let kept: String = heading
        .to_lowercase()
        .chars()
        .filter(|character| {
            character.is_alphanumeric()
                || *character == '_'
                || is_py_space(*character)
                || *character == '-'
        })
        .collect();
    Some(
        kept.trim_matches(is_py_space)
            .chars()
            .map(|character| {
                if is_py_space(character) {
                    '-'
                } else {
                    character
                }
            })
            .collect(),
    )
}

/// `line_of`: the fields of the row, a body on one line.
pub(super) fn row(entry: &Entry) -> String {
    let body = entry
        .body
        .trim_matches(is_py_space)
        .replace('\t', " ")
        .replace('\r', "")
        .replace('\n', "\\n");
    let or_dash = |text: &str| {
        if text.is_empty() {
            "-".to_string()
        } else {
            text.to_string()
        }
    };
    [
        "entry",
        &entry.id,
        &entry.date,
        &entry.kind,
        &entry.title,
        &or_dash(&entry.docs),
        &or_dash(&body),
    ]
    .join("\t")
}
