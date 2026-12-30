//! Why an SVG icon of a repository is refused: script, event handler or an external reference (`svg_problem` of `scripts/lib/pkg_app.py`).
//! The text of a repository is not trusted, so where python and this could read it differently, this refuses.

use crate::{Error, Result};
use regex::Regex;

#[cfg(test)]
mod tests;

/// `\s` of python, which the regex of this workspace has no class for.
const SPACE: &str =
    r"\t-\r\x1c-\x20\x{85}\x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}";

fn pattern(source: &str) -> Result<Regex> {
    Regex::new(source).map_err(|error| Error::failed("a pattern does not compile").because(error))
}

/// Whether `text` has a `marker` that is not directly followed by `allowed`.
fn has_other_than(text: &str, marker: &str, allowed: &str) -> bool {
    text.split(marker)
        .skip(1)
        .any(|rest| !rest.starts_with(allowed))
}

/// None when the icon is fine, else the words for why it is not.
pub(super) fn problem(text: &str) -> Result<Option<&'static str>> {
    let low = text.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| low.contains(word));
    if has(&["<script"]) {
        return Ok(Some("contains <script"));
    }
    if pattern(&format!(r#"[{SPACE}"'/]on[a-z]+[{SPACE}]*="#))?.is_match(&low) {
        return Ok(Some("contains an on...= handler"));
    }
    if pattern(r"<(set|animate|animatetransform|animatemotion|use)[ />]")?.is_match(&low)
        || has(&["javascript:", "data:text"])
    {
        return Ok(Some("contains animation, use or a script address"));
    }
    if has(&["<foreignobject", "<iframe", "<!entity"]) {
        return Ok(Some("contains foreignObject, iframe or an entity"));
    }
    let references = pattern(&format!(
        r#"(?:href|src)[{SPACE}]*=[{SPACE}]*["']([^"']*)["']"#
    ))?;
    if references
        .captures_iter(&low)
        .any(|found| !found.get(1).is_some_and(|to| to.as_str().starts_with('#')))
    {
        return Ok(Some("has an external reference"));
    }
    // python's `url\(\s*["']?(?!#)` backtracks to the empty match, so only `url(#` passes
    if has_other_than(&low, "url(", "#")
        || has(&["@import"])
        || has_other_than(&low, "http://", "www.w3.org/")
        || has_other_than(&low, "https://", "www.w3.org/")
    {
        return Ok(Some("has an external reference"));
    }
    Ok(None)
}
