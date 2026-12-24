//! The record of an app as text: the lines before its first `[[created]]` block, the line `policy = "..."` among them, and how the policy is read
//! there. It follows `policy_of` and `top_lines` of scripts/app_version.py, whose `str.splitlines` ends a line at more than a newline.

/// The policies of an app.
pub(super) const POLICIES: [&str; 2] = ["notify", "pinned"];

/// Python's `str.splitlines(keepends=True)`: a line ends at `\n`, `\r`, `\r\n`, `\v`, `\f`, the separators `\x1c` to `\x1e`, `\x85`, `\u2028`
/// and `\u2029`, which stay on the line.
fn lines_with_ends(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut characters = text.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        let breaks = matches!(
            character,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'
                ..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        );
        if !breaks {
            continue;
        }
        let mut end = index + character.len_utf8();
        if character == '\r' && characters.peek().is_some_and(|(_, next)| *next == '\n') {
            characters.next();
            end += 1;
        }
        lines.push(text.get(start..end).unwrap_or_default());
        start = end;
    }
    if let Some(last) = text.get(start..).filter(|last| !last.is_empty()) {
        lines.push(last);
    }
    lines
}

/// The lines before the first `[[created]]` block, and the rest of the text.
fn split_top(text: &str) -> (Vec<&str>, &str) {
    let lines = lines_with_ends(text);
    let count = lines
        .iter()
        .position(|line| line.starts_with("[[created]]"))
        .unwrap_or(lines.len());
    let head: Vec<&str> = lines.into_iter().take(count).collect();
    let used: usize = head.iter().map(|line| line.len()).sum();
    (head, text.get(used..).unwrap_or_default())
}

/// `^policy\s*=\s*"([a-z]+)"\s*$`: the word of the line.
fn policy_word(line: &str) -> Option<&str> {
    let rest = line
        .strip_prefix("policy")?
        .trim_start()
        .strip_prefix('=')?;
    let rest = rest.trim_start().strip_prefix('"')?;
    let (word, after) = rest.split_once('"')?;
    let is_word = !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_lowercase());
    (is_word && after.trim().is_empty()).then_some(word)
}

/// The policy a record says: the first line that has the shape of one decides; a word that is no policy is `default`. None when no line has it.
pub(super) fn recorded_policy<'a>(text: &'a str, default: &'a str) -> Option<&'a str> {
    let (head, _) = split_top(text);
    let word = head.iter().find_map(|line| policy_word(line))?;
    Some(if POLICIES.contains(&word) {
        word
    } else {
        default
    })
}

#[cfg(test)]
mod tests;
