//! `pkg cards`: what a store card shows beyond `pkg market`, one line per package and repository (`cards` of `scripts/pkg_repo.py`, `hs sys pkg
//! cards`): name, repository, category, icon, verified day, then what the manifest states it needs. The manifest is `package.toml` of the
//! verified release, read through the checked folder of the index package (or `git show` of the verified tag for a repository without an
//! index); a manifest that cannot be read gives `-` and `?`. Read only.

use super::available::python_text;
use super::market::{Listed, catalog, tsv_row};
use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Host, PackagePin, Verdict};
use serde_json::Value;
use toml::{Table, Value as Toml};

mod declared;

#[cfg(test)]
mod tests;

/// The operation `pkg cards`.
pub(crate) struct PkgCards;

/// The lines, each ended by a newline.
pub(crate) struct CardRows(String);

impl SysLines for CardRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// A word of the shape `[a-z][a-z0-9-]{0,30}`.
fn is_category(word: &str) -> bool {
    let mut letters = word.chars();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && word.len() <= 31
        && letters
            .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-')
}

/// `ph:<name>`: lower-case words of letters and digits joined by single dashes.
fn is_icon_name(icon: &str) -> bool {
    icon.strip_prefix("ph:").is_some_and(|name| {
        name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit())
        })
    })
}

/// A file name that ends in `.svg` and has at least one letter, digit, dot, underscore or dash before it.
fn is_icon_file(icon: &str) -> bool {
    icon.strip_suffix(".svg").is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '.' | '_' | '-'))
    })
}

/// `YYYY-MM-DD`, ASCII digits only.
fn is_day(text: &str) -> bool {
    text.len() == 10
        && text.char_indices().all(|(at, letter)| match at {
            4 | 7 => letter == '-',
            _ => letter.is_ascii_digit(),
        })
}

/// The manifest of a listed package; empty when it cannot be had or read (the card then shows `-` and `?`).
pub(super) fn manifest(host: &Host, listed: &Listed) -> Table {
    let entry = &listed.offer.entry;
    // `str(e.get("path", ""))`: a missing path is empty, a null one reads "None"
    let path = match entry.get("path") {
        None => String::new(),
        other => python_text(other).unwrap_or_default(),
    };
    let allowed = !path.is_empty()
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._/-".contains(&byte))
        && !path.split('/').any(|part| part == "..");
    if listed.offer.unavailable.is_some() || !allowed {
        return Table::new();
    }
    let read = if listed.index {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_string);
        let (Some(commit), Some(tree)) = (text("commit"), text("tree")) else {
            return Table::new();
        };
        let pin = PackagePin {
            repository: listed.repository.clone(),
            commit,
            path,
            tree,
        };
        host.package_folders().read(&pin, "package.toml", None)
    } else {
        let Some(tag) = &listed.offer.tag else {
            return Table::new();
        };
        host.package_folders()
            .read_tagged(&listed.repository, tag, &path, "package.toml", None)
    };
    match read {
        Ok(Verdict::Accepted(bytes)) => String::from_utf8(bytes)
            .ok()
            .and_then(|text| text.parse::<Table>().ok())
            .unwrap_or_default(),
        Ok(Verdict::Refused(_)) | Err(_) => Table::new(),
    }
}

/// The text of a key of the manifest when it is text.
fn text_of<'table>(manifest: &'table Table, key: &str) -> Option<&'table str> {
    match manifest.get(key) {
        Some(Toml::String(text)) => Some(text),
        _ => None,
    }
}

/// The line of one package and repository.
fn row_of(host: &Host, package: &str, listed: &Listed) -> String {
    let manifest = manifest(host, listed);
    let category = text_of(&manifest, "category")
        .filter(|word| is_category(word))
        .unwrap_or("-");
    let icon = text_of(&manifest, "icon")
        .filter(|name| is_icon_name(name) || is_icon_file(name))
        .unwrap_or("-");
    let day = match listed.offer.entry.get("verified") {
        Some(Value::String(text)) if listed.is_official && is_day(text) => text.as_str(),
        _ => "-",
    };
    let [needs, ram, disk, gpu] = declared::declared(&manifest);
    tsv_row(&[
        package,
        &listed.repository,
        category,
        icon,
        day,
        &needs,
        &ram,
        &disk,
        &gpu,
    ])
}

impl Read for PkgCards {
    type Input = NoInput;
    type Output = CardRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg cards",
        summary: "What a store card shows beyond the market list",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<CardRows> {
        let mut lines = String::new();
        for (package, listed) in catalog(host)? {
            lines.push_str(&row_of(host, &package, &listed));
        }
        Ok(CardRows(lines))
    }
}
