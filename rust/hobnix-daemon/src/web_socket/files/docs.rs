//! The guides (`docs_search` of scripts/web-serve.py): the search over the Markdown pages that `hs docs build` writes. The result is
//! what Python makes from the same files: the same scores, the same order, the same snippets.

use super::read_under;
use serde_json::{Value, json};
use std::path::Path;

/// The most hits.
const MAX_HITS: usize = 25;
/// The shortest and the longest search text, in characters.
const QUERY_LEN: std::ops::RangeInclusive<usize> = 2..=80;

/// `\s` of Python's `re` for text.
fn is_space(character: char) -> bool {
    character.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&character)
}

/// `\w` of Python's `re` for text, close enough for headings: letters, digits and the underscore.
fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// `^[a-z0-9][a-z0-9-]{0,100}$` (`DOCS_SLUG`).
pub(super) fn is_slug(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && text.len() <= 101
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// `^(de|en)$` (`DOCS_LANG`).
pub(super) fn is_lang(text: &str) -> bool {
    text == "de" || text == "en"
}

/// `str.splitlines()`: the line ends of Python, `\r\n` as one.
fn lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, character)) = chars.next() {
        if !matches!(
            character,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'
                ..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        ) {
            continue;
        }
        out.push(text.get(start..at).unwrap_or_default());
        let mut end = at + character.len_utf8();
        if character == '\r' && chars.next_if(|&(_, next)| next == '\n').is_some() {
            end += 1;
        }
        start = end;
    }
    if let Some(rest) = text.get(start..).filter(|rest| !rest.is_empty()) {
        out.push(rest);
    }
    out
}

/// The text of a heading line (`^(#{1,6})\s+(.*?)\s*#*$`), or None.
fn heading_text(line: &str) -> Option<&str> {
    let hashes = line
        .chars()
        .take_while(|&character| character == '#')
        .count();
    let rest = line.get(hashes..).filter(|_| (1..=6).contains(&hashes))?;
    rest.chars().next().filter(|&next| is_space(next))?;
    Some(
        rest.trim_start_matches(is_space)
            .trim_end_matches('#')
            .trim_end_matches(is_space),
    )
}

/// The anchor of a heading: lower case, only words, spaces and `-`, trimmed, each space a `-`.
fn anchor_of(heading: &str) -> String {
    let kept: String = heading
        .to_lowercase()
        .chars()
        .filter(|&character| is_word(character) || is_space(character) || character == '-')
        .collect();
    kept.trim_matches(is_space)
        .chars()
        .map(|character| if is_space(character) { '-' } else { character })
        .collect()
}

/// The line without the mark of a list item (with its check box) or of a quote at its start.
fn without_mark(cut: &str) -> &str {
    let text = cut.trim_start_matches(is_space);
    if let Some(rest) = text.strip_prefix(['-', '*', '+']) {
        let after = rest.trim_start_matches(is_space);
        if after.len() < rest.len() {
            let boxed = after
                .strip_prefix('[')
                .and_then(|inner| inner.strip_prefix([' ', 'x', 'X']))
                .and_then(|inner| inner.strip_prefix(']'))
                .filter(|inner| inner.starts_with(is_space));
            return boxed.map_or(after, |inner| inner.trim_start_matches(is_space));
        }
    }
    text.strip_prefix('>')
        .map_or(cut, |rest| rest.trim_start_matches(is_space))
}

/// The best place of a page: its score weight, the heading it is under, the anchor and the snippet.
type Best = (u32, String, String, String);

/// The chars `from..to` of `text`, clamped.
fn chars_between(text: &[char], from: usize, to: usize) -> String {
    text.get(from..to.min(text.len()))
        .unwrap_or_default()
        .iter()
        .collect()
}

/// The snippet of a text line: around the hit at char `at`, 50 before and 80 after.
fn snippet(line: &str, at: usize, query_len: usize) -> String {
    let chars: Vec<char> = line.chars().collect();
    let from = at.saturating_sub(50);
    let to = at + query_len + 80;
    let cut = chars_between(&chars, from, to);
    let plain = without_mark(&cut)
        .trim_matches(is_space)
        .replace("\\|", "|")
        .replace(['*', '`'], "");
    format!(
        "{}{}{}",
        if from > 0 { "\u{2026}" } else { "" },
        plain,
        if chars.len() > to { "\u{2026}" } else { "" }
    )
}

/// The score of one page and its best place; None for no hit.
fn score_page(title: &str, text: &str, query: &str) -> Option<(u32, Option<Best>)> {
    let query_len = query.chars().count();
    let mut score = u32::from(title.to_lowercase().contains(query)) * 10;
    let (mut heading, mut anchor, mut in_code) = (String::new(), String::new(), false);
    let mut best: Option<Best> = None;
    for line in lines(text) {
        if line.trim_start_matches(is_space).starts_with("```")
            || line.trim_start_matches(is_space).starts_with("~~~")
        {
            in_code = !in_code;
        }
        if let Some(found) = heading_text(line).filter(|_| !in_code) {
            heading = found.replace(['`', '*', '_'], "");
            anchor = anchor_of(&heading);
            if heading.to_lowercase().contains(query) {
                score += 5;
                if best.as_ref().is_none_or(|(weight, ..)| *weight < 5) {
                    best = Some((5, heading.clone(), anchor.clone(), heading.clone()));
                }
            }
            continue;
        }
        let lower = line.to_lowercase();
        if let Some(byte) = lower.find(query) {
            score += 1;
            if best.is_none() {
                let at = lower.get(..byte).unwrap_or_default().chars().count();
                best = Some((
                    1,
                    heading.clone(),
                    anchor.clone(),
                    snippet(line, at, query_len),
                ));
            }
        }
    }
    (score > 0).then_some((score, best))
}

/// A hit before the order.
struct Hit {
    score: u32,
    lang: String,
    slug: String,
    title: String,
    best: Option<Best>,
}

/// The hits for `query` in the pages of `root` (all languages when `lang` is empty), best first, at most 25.
pub(super) fn search(root: &Path, query: &str, lang: &str) -> Vec<Value> {
    let query = query.trim_matches(is_space).to_lowercase();
    if !QUERY_LEN.contains(&query.chars().count()) {
        return Vec::new();
    }
    let index: Value = read_under(root, "index.json")
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or(Value::Null);
    let mut hits = Vec::new();
    for (name, info) in index
        .get("langs")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        if !lang.is_empty() && name != lang {
            continue;
        }
        let pages = info
            .get("groups")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|group| group.get("pages").and_then(Value::as_array))
            .flatten();
        for page in pages {
            let slug = page.get("slug").and_then(Value::as_str).unwrap_or_default();
            if !is_slug(slug) {
                continue;
            }
            let Some(data) =
                read_under(root, &format!("{name}/{slug}.md")).filter(|data| !data.is_empty())
            else {
                continue;
            };
            let title = page.get("title").and_then(Value::as_str).unwrap_or(slug);
            if let Some((score, best)) = score_page(title, &String::from_utf8_lossy(&data), &query)
            {
                hits.push(Hit {
                    score,
                    lang: name.clone(),
                    slug: slug.to_owned(),
                    title: title.to_owned(),
                    best,
                });
            }
        }
    }
    hits.sort_by_cached_key(|hit| {
        (
            std::cmp::Reverse(hit.score),
            hit.lang != "de",
            hit.title.to_lowercase(),
        )
    });
    hits.into_iter().take(MAX_HITS).map(hit_json).collect()
}

fn hit_json(hit: Hit) -> Value {
    let (_, heading, anchor, snippet) = hit.best.unwrap_or_default();
    json!({
        "lang": hit.lang,
        "slug": hit.slug,
        "title": hit.title,
        "heading": heading,
        "anchor": anchor,
        "snippet": snippet,
    })
}

#[cfg(test)]
mod tests;
