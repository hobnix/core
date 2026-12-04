//! One pattern of the allowlists, written as scripts/web-serve.py writes it and matched as Python's `re.fullmatch` matches it.
//!
//! The `regex` crate has no lookahead. The two lookaheads the allowlists use become a capture group and a check in Rust:
//! `(?!.*\.\.)` (no `..` from here on) and, at the start only, `(?!.*(^|/)\.\.(/|$))` (no path segment `..`). Any other lookaround is refused.

use crate::{Error, Result};
use regex::{Regex, RegexBuilder};

/// No `..` in the rest of the value.
const NO_DOTS: &str = r"(?!.*\.\.)";
/// No path segment `..` in the value.
const NO_DOT_SEGMENT: &str = r"(?!.*(^|/)\.\.(/|$))";
/// Lookarounds other than the two above.
const LOOKAROUNDS: [&str; 4] = ["(?!", "(?=", "(?<=", "(?<!"];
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
            "bad pattern {text}: only (?!.*\\.\\.) and a leading (?!.*(^|/)\\.\\.(/|$)) are taken"
        ))
    };
    let found = [(NO_DOT_SEGMENT, Guard::DotSegment), (NO_DOTS, Guard::Dots)]
        .into_iter()
        .find_map(|(lookahead, guard)| {
            text.split_once(lookahead)
                .map(|(before, after)| (before, after, guard))
        });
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
    if LOOKAROUNDS
        .iter()
        .any(|lookaround| before.contains(lookaround) || rest.contains(lookaround))
    {
        return Err(refuse());
    }
    Ok((format!("{before}(?P<guard>{rest})$"), Some(guard)))
}
