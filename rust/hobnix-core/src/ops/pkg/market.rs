//! `pkg market`: every package a person can install, as data (`market` of `scripts/pkg_repo.py`, `hs sys pkg market`): name, kind, repository,
//! available version, installed version (`-` = none), state (`new`, `current`, `update`, `waits`, `orphan`), core (`yes`|`no`), audience, title.
//! A copy in `current/` that no repository lists any more is an orphan. The lines are those of the script, byte for byte
//! (tests/pkg-market-rust.sh compares them). Read only.

use super::available::{is_truthy, python_text};
use super::list::applied;
use super::repos;
use super::updates::{core_high, version_key, waits_for};
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{ApiLevels, CatalogRepository, Host, InstalledCopy, Offer, Verdict};
use crate::{Error, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use toml::{Table, Value as Toml};

#[cfg(test)]
mod tests;

/// The operation `pkg market`.
pub(crate) struct PkgMarket;

/// The lines, each ended by a newline.
pub(crate) struct MarketRows(String);

impl SysLines for MarketRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// `tsv_row`: no field adds a column or a line (a tab becomes a space, a control character, DEL, C1 and the line and paragraph separators
/// become `?`).
pub(super) fn tsv_row(fields: &[&str]) -> String {
    let clean = |field: &str| -> String {
        field
            .chars()
            .map(|letter| match letter {
                '\t' => ' ',
                '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}' => '?',
                other => other,
            })
            .collect()
    };
    let cleaned: Vec<String> = fields.iter().map(|field| clean(field)).collect();
    cleaned.join("\t") + "\n"
}

/// A package a repository lists, with where it came from.
pub(super) struct Listed {
    pub(super) repository: String,
    pub(super) index: bool,
    /// The official repository as the core configures it, with signed releases: the only one whose `verified` day counts.
    pub(super) is_official: bool,
    pub(super) offer: Offer,
}

impl Listed {
    /// `str(e.get(key, default))`.
    fn text(&self, key: &str, default: &str) -> Result<String> {
        match self.offer.entry.get(key) {
            None => Ok(default.to_string()),
            value => python_text(value)
                .ok_or_else(|| Error::failed(format!("the {key} of a package is not text"))),
        }
    }

    /// The title: `meta.title` of an index entry, `title` of an entry of tags, empty when it has none.
    pub(super) fn title(&self) -> Option<&Value> {
        let entry = &self.offer.entry;
        if self.index {
            entry.get("meta").and_then(|meta| meta.get("title"))
        } else {
            entry.get("title")
        }
    }

    /// `e.get("title") or fallback`.
    fn title_or(&self, fallback: &str) -> Result<String> {
        match self.title() {
            value if is_truthy(value) => python_text(value)
                .ok_or_else(|| Error::failed("the title of a package is not text")),
            _ => Ok(fallback.to_string()),
        }
    }

    fn is_core(&self) -> &'static str {
        if is_truthy(self.offer.entry.get("core")) {
            "yes"
        } else {
            "no"
        }
    }
}

/// What the packages installed from a repository say about themselves.
pub(super) struct Machine {
    record: Table,
    copies: Vec<InstalledCopy>,
    levels: ApiLevels,
}

impl Machine {
    pub(super) fn read(host: &Host) -> Result<Machine> {
        Ok(Machine {
            record: applied(host.packages().installed()?.as_deref()),
            copies: host.packages().copies()?,
            levels: host.packages().api_levels()?,
        })
    }

    pub(super) fn is_folder(&self, name: &str) -> bool {
        self.copies
            .iter()
            .any(|copy| copy.is_folder && copy.name == name)
    }

    /// `core_beyond()`: the installed copies whose `requires_core_max` is below the level of this core, with that bound.
    fn beyond(&self) -> BTreeMap<&str, i128> {
        let mut found = BTreeMap::new();
        for name in self.record.keys() {
            let manifest = self
                .copies
                .iter()
                .find(|copy| copy.is_folder && &copy.name == name)
                .and_then(|copy| copy.manifest.as_deref())
                .and_then(|text| text.parse::<Table>().ok())
                .and_then(|table| serde_json::to_value(table).ok());
            if let Some(high) = manifest.as_ref().and_then(core_high)
                && high < i128::from(self.levels.core)
            {
                found.insert(name.as_str(), high);
            }
        }
        found
    }

    /// What the record says of one package: the repository and the version, `None` when it says nothing.
    fn recorded(&self, name: &str, key: &str) -> Result<Option<&Toml>> {
        match self.record.get(name) {
            None => Ok(None),
            Some(Toml::Table(row)) => Ok(row.get(key)),
            Some(_) => Err(Error::failed("installed.toml is not as expected")),
        }
    }

    pub(super) fn recorded_text(&self, name: &str, key: &str, default: &str) -> Result<String> {
        Ok(match self.recorded(name, key)? {
            None => default.to_string(),
            Some(Toml::String(text)) => text.clone(),
            Some(Toml::Integer(number)) => number.to_string(),
            Some(Toml::Boolean(flag)) => if *flag { "True" } else { "False" }.to_string(),
            Some(_) => return Err(Error::failed("installed.toml is not as expected")),
        })
    }
}

/// `a > b` of `semver_key`; a version that is no numbers counts as an update (`ValueError`).
pub(super) fn is_newer(available: &str, installed: &str) -> bool {
    match (version_key(available), version_key(installed)) {
        (Ok(left), Ok(right)) => left > right,
        _ => true,
    }
}

/// The state of a package that can be had: None when it is not shown (a withdrawn release of a package that is not installed).
fn state_of(
    listed: &Listed,
    installed: &str,
    version: &str,
    levels: ApiLevels,
) -> Option<&'static str> {
    let entry = &listed.offer.entry;
    let mut state = if installed == "-" {
        "new"
    } else if installed == version || !is_newer(version, installed) {
        "current"
    } else {
        "update"
    };
    if is_truthy(entry.get("yanked")) {
        if installed == "-" {
            return None;
        }
        state = "current";
    }
    if matches!(state, "new" | "update") && !waits_for(entry, levels).is_empty() {
        state = "waits";
    }
    Some(state)
}

/// The row of one listed package, None when it is not shown; `seen` collects the names a row of their own repository carries.
fn row_of(
    listed: &Listed,
    package: &str,
    machine: &Machine,
    beyond: &BTreeMap<&str, i128>,
    seen: &mut BTreeSet<String>,
) -> Result<Option<String>> {
    let version = python_text(listed.offer.entry.get("version"))
        .ok_or_else(|| Error::failed("the version of a package is not text"))?;
    let home = machine.recorded_text(package, "repo", "")?;
    let own = home.is_empty() || home == listed.repository;
    let installed = if machine.is_folder(package) && own {
        machine.recorded_text(package, "version", "?")?
    } else {
        "-".to_string()
    };
    let kind = listed.text("kind", "?")?;
    let audience = listed.text("audience", "generic")?;
    let row = |state: &str, title: &str| {
        tsv_row(&[
            package,
            &kind,
            &listed.repository,
            &version,
            &installed,
            state,
            listed.is_core(),
            &audience,
            title,
        ])
    };
    if let Some(reason) = &listed.offer.unavailable {
        if installed == "-" {
            return Ok(None);
        }
        seen.insert(package.to_string());
        let title = format!(
            "{} (update not available: {reason})",
            listed.title_or(package)?
        );
        return Ok(Some(row("current", &title)));
    }
    let Some(state) = state_of(listed, &installed, &version, machine.levels) else {
        return Ok(None);
    };
    if installed != "-" || !machine.is_folder(package) {
        seen.insert(package.to_string());
    }
    let title = match beyond.get(package) {
        Some(high) if installed != "-" => format!(
            "{} (the installed copy does not support this core yet: it works up to core API level {high})",
            listed.title_or(package)?
        ),
        _ => listed.title_or("-")?,
    };
    Ok(Some(row(state, &title)))
}

/// `catalog(True)`: every package of every repository that verifies, by package name, the repositories in the order of the list.
pub(super) fn catalog(host: &Host) -> Result<Vec<(String, Listed)>> {
    let mut all = Vec::new();
    for repository in repos::all(host)? {
        let described = CatalogRepository {
            name: repository.name.clone(),
            index: repository.index,
            unsigned: repository.unsigned,
            default: repository.default,
        };
        if let Verdict::Accepted(listing) = host.package_catalog().listed(&described)? {
            for offer in listing {
                all.push((
                    offer.package.clone(),
                    Listed {
                        repository: repository.name.clone(),
                        index: repository.index,
                        is_official: repository.name == "official"
                            && repository.default
                            && !repository.unsigned,
                        offer,
                    },
                ));
            }
        }
    }
    all.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(all)
}

impl Read for PkgMarket {
    type Input = NoInput;
    type Output = MarketRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg market",
        summary: "Every package a person can install, with its state on this server",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<MarketRows> {
        let machine = Machine::read(host)?;
        let beyond = machine.beyond();
        let mut seen = BTreeSet::new();
        let mut lines = String::new();
        for (package, listed) in catalog(host)? {
            if let Some(row) = row_of(&listed, &package, &machine, &beyond, &mut seen)? {
                lines.push_str(&row);
            }
        }
        for copy in &machine.copies {
            if seen.contains(&copy.name) || copy.name.starts_with('.') {
                continue;
            }
            let repository = machine.recorded_text(&copy.name, "repo", "-")?;
            let version = machine.recorded_text(&copy.name, "version", "?")?;
            lines.push_str(&tsv_row(&[
                &copy.name,
                "?",
                &repository,
                "-",
                &version,
                "orphan",
                "no",
                "-",
                "-",
            ]));
        }
        Ok(MarketRows(lines))
    }
}
