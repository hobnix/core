//! One pattern of the allowlists, written as scripts/web-serve.py writes it and matched as Python's `re.fullmatch` matches it.
//!
//! The `regex` crate has no lookahead. The two lookaheads the allowlists use become a capture group and a check in Rust:
//! `(?!.*\.\.)` (no `..` from here on) and, at the start only, `(?!.*(^|/)\.\.(/|$))` (no path segment `..`). Either only at the top level:
//! inside a group the check would not cover what Python's covers. Any other lookaround is refused.
//!
//! `\w`, `\d`, `\s` and their negations become the classes Python's `re` uses for a str pattern (`\w` = Unicode letters, numbers and `_`,
//! no marks or joiners); the `regex` crate's Perl classes are wider and are not built in.

use crate::{Error, Result};
use regex::{Regex, RegexBuilder};

/// No `..` in the rest of the value.
const NO_DOTS: &str = r"(?!.*\.\.)";
/// No path segment `..` in the value.
const NO_DOT_SEGMENT: &str = r"(?!.*(^|/)\.\.(/|$))";
/// Lookarounds other than the two above.
const LOOKAROUNDS: [&str; 4] = ["(?!", "(?=", "(?<=", "(?<!"];
/// What `\s` matches in Python: `str.isspace`.
const SPACE: &str = r"\t\n\x0B\x0C\r\x1C-\x20\x{85}\x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}";
/// The longest pattern a package may declare (`_pattern` of `scripts/hs_ext.py`).
pub(super) const PATTERN_MAX: usize = 400;
/// Room for the compiled program: a path pattern repeats a Unicode class a few thousand times.
const SIZE_LIMIT: usize = 64 << 20;

/// What the capture group `guard` must not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Guard {
    /// No `..` anywhere in it.
    Dots,
    /// No segment `..` between slashes.
    DotSegment,
}

/// A pattern of an allowlist entry.
#[derive(Debug, Clone)]
pub struct Pattern {
    text: String,
    regex: Regex,
    guard: Option<Guard>,
}

impl Pattern {
    /// The pattern `text` as scripts/web-serve.py writes it.
    ///
    /// # Errors
    /// `Refused` when the text is not a pattern the `regex` crate takes after the lookaheads were turned into checks.
    pub fn new(text: &str) -> Result<Pattern> {
        let (source, guard) = translate(text)?;
        let source = python_classes(&source);
        let regex = RegexBuilder::new(&format!("^(?:{source})$"))
            .size_limit(SIZE_LIMIT)
            .build()
            .map_err(|error| Error::refused(format!("bad pattern {text}: {error}")))?;
        Ok(Pattern {
            text: text.to_string(),
            regex,
            guard,
        })
    }

    /// The pattern as it was written.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Whether the whole of `value` matches. Stricter than Python in one corner: a `..` after a newline is refused too.
    pub fn is_match(&self, value: &str) -> bool {
        let Some(guard) = self.guard else {
            return self.regex.is_match(value);
        };
        let Some(captures) = self.regex.captures(value) else {
            return false;
        };
        let rest = captures.name("guard").map_or("", |found| found.as_str());
        match guard {
            Guard::Dots => !rest.contains(".."),
            Guard::DotSegment => !rest.split('/').any(|segment| segment == ".."),
        }
    }
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Pattern) -> bool {
        self.text == other.text
    }
}

impl Eq for Pattern {}

/// The source for the `regex` crate and the check that replaces the lookahead: the part after the lookahead becomes the group `guard`.
fn translate(text: &str) -> Result<(String, Option<Guard>)> {
    let refuse = || {
        Error::refused(format!(
            "bad pattern {text}: only (?!.*\\.\\.) at the top level and a leading (?!.*(^|/)\\.\\.(/|$)) are taken"
        ))
    };
    let found = [(NO_DOT_SEGMENT, Guard::DotSegment), (NO_DOTS, Guard::Dots)]
        .into_iter()
        .find_map(|(lookahead, guard)| {
            text.split_once(lookahead)
                .map(|(before, after)| (before, after, guard))
        });
    // verbose mode turns `#` to the end of the line into a comment, which the count of groups below does not know
    if verbose(text) {
        return Err(refuse());
    }
    let Some((before, after, guard)) = found else {
        if LOOKAROUNDS
            .iter()
            .any(|lookaround| text.contains(lookaround))
        {
            return Err(refuse());
        }
        return Ok((text.to_string(), None));
    };
    // `^` inside the segment lookahead means the start of the value: it is only the same check at the start
    let at_start = before.is_empty() || before == "^";
    let rest = after.strip_suffix('$').filter(|rest| !rest.ends_with('\\'));
    let Some(rest) = rest.filter(|_| guard == Guard::Dots || at_start) else {
        return Err(refuse());
    };
    // inside a group Python checks the rest of the value from where the group stands, the guard would check something else; a `|`
    // at the top level would end the lookahead's branch in Python but sit inside the group `guard` here
    if !top_level(before) || !top_level(rest) {
        return Err(refuse());
    }
    if LOOKAROUNDS
        .iter()
        .any(|lookaround| before.contains(lookaround) || rest.contains(lookaround))
    {
        return Err(refuse());
    }
    Ok((format!("{before}(?P<guard>{rest})$"), Some(guard)))
}

/// Whether `part` stays at the level it starts on: every group it opens is closed, none it did not open is, and no `|` stands at that
/// level. Brackets and bars in a class or after a backslash do not count; an open class or escape is not top level.
fn top_level(part: &str) -> bool {
    group_depth(part) == Some((0, 0, false))
}

/// The lowest group depth `part` reaches, the depth at its end (counted from 0 at its start) and whether a `|` stands at depth 0.
/// `None` when a class or an escape is left open.
fn group_depth(part: &str) -> Option<(isize, isize, bool)> {
    let (mut depth, mut lowest, mut bar) = (0_isize, 0_isize, false);
    let mut chars = part.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\\' => {
                chars.next()?;
            }
            '|' if depth == 0 => bar = true,
            '[' => {
                // as in Python: `]` right after `[` or `[^` is a member, not the end
                chars.next_if_eq(&'^');
                chars.next_if_eq(&']');
                loop {
                    match chars.next()? {
                        '\\' => {
                            chars.next()?;
                        }
                        ']' => break,
                        _ => {}
                    }
                }
            }
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                lowest = lowest.min(depth);
            }
            _ => {}
        }
    }
    Some((lowest, depth, bar))
}

/// Whether `text` turns on verbose mode: a flag group `(?...x...)` or `(?...x...:`, as Python writes it (`(?x)`, `(?ix)`, `(?x:...)`,
/// `(?-x:...)`). Looked for anywhere, also after a backslash: a pattern with such text is refused rather than parsed.
fn verbose(text: &str) -> bool {
    text.split("(?").skip(1).any(|after_open| {
        let mut chars = after_open.chars();
        let mut flags = String::new();
        let end = loop {
            match chars.next() {
                Some(letter) if letter.is_ascii_alphabetic() || letter == '-' => flags.push(letter),
                other => break other,
            }
        };
        flags.contains('x') && matches!(end, Some(':' | ')'))
    })
}

/// `source` with `\w`, `\d`, `\s` and their negations written as the classes of Python's `re` (the comparison is in tests/web-allow-parity.sh).
/// A class is nested where it stands inside another class, which the `regex` crate takes.
fn python_classes(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match chars.next() {
            Some('w') => out.push_str(r"[\p{L}\p{N}_]"),
            Some('W') => out.push_str(r"[^\p{L}\p{N}_]"),
            Some('d') => out.push_str(r"[\p{Nd}]"),
            Some('D') => out.push_str(r"[^\p{Nd}]"),
            Some(class @ ('s' | 'S')) => {
                out.push_str(if class == 's' { "[" } else { "[^" });
                out.push_str(SPACE);
                out.push(']');
            }
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}
