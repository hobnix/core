//! `pkg updates`: the packages that have a newer version than the one applied, as the lines `updates` of `scripts/pkg.py` prints them
//! (`hs pkg updates` shows them as a table): name, applied version, available version. A package of the tree (the checkout) is compared with
//! the version in the tree; one installed from a repository with the newest release its repository offers, which the index verified again on
//! this read. With `waits` the lines are the newer releases this core cannot take yet: name, available version, what they wait for. The lines
//! are those of the script, byte for byte (tests/pkg-updates-rust.sh compares them). Read only.

use super::list::{applied, text};
use super::repos;
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::{ApiLevels, CatalogRepository, Host, Verdict};
use crate::{Error, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use toml::{Table, Value as Toml};

#[cfg(test)]
mod tests;

/// The operation `pkg updates`.
pub(crate) struct PkgUpdates;

/// What to list.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdatesInput {
    /// The releases that wait for a newer core, not the updates that can be applied.
    #[serde(default)]
    pub(crate) waits: bool,
}

/// The lines, each ended by a newline.
pub(crate) struct UpdateRows(String);

impl SysLines for UpdateRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// `semver_key(v)`: the numbers of `1.2.3`, which compare one after the other.
pub(super) fn version_key(version: &str) -> Result<Vec<u64>> {
    version
        .split('.')
        .map(|part| {
            part.parse::<u64>()
                .map_err(|_unreadable| Error::failed(format!("{version} is not a version")))
        })
        .collect()
}

/// The level `requires_core` asks for (`>=N`): None when it does not look so. A number beyond a machine word is as high as can be.
pub(super) fn required_level(entry: &Value) -> Option<u128> {
    let wanted = entry
        .get("requires_core")
        .and_then(Value::as_str)
        .unwrap_or("");
    // the white space of the pattern of `REQUIRES` in `scripts/lib/pkg_index.py`, which the regex of this workspace has no class for
    let found = Regex::new(r"^>=[\t-\r\x1c-\x20\x{85}\x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}\x{202f}\x{205f}\x{3000}]*([1-9]\d*)\n?\z")
        .ok()?
        .captures(wanted)?
        .get(1)?
        .as_str()
        .parse()
        .ok();
    Some(found.unwrap_or(u128::MAX))
}

/// The upper bound of `core_range(entry)`: None when there is none or the range is malformed (the bound counts only next to a well formed
/// lower one, and not below it).
pub(super) fn core_high(entry: &Value) -> Option<i128> {
    let low = i128::try_from(required_level(entry)?).unwrap_or(i128::MAX);
    let high = i128::from(entry.get("requires_core_max")?.as_i64()?);
    (high >= low).then_some(high)
}

/// `waits_for(entry)`: empty when this core meets what a release needs, else the words for what it waits for.
pub(super) fn waits_for(entry: &Value, levels: ApiLevels) -> String {
    let core = u128::from(levels.core);
    if let Some(level) = required_level(entry)
        && level > core
    {
        return format!("core API level {level}");
    }
    if let Some(high) = core_high(entry)
        && high < i128::from(levels.core)
    {
        return format!(
            "a release for core API level {} (it works up to {high})",
            levels.core
        );
    }
    match entry.get("requires_nix_api").and_then(Value::as_u64) {
        Some(nix) if nix > levels.nix => format!("Nix API level {nix}"),
        _ => String::new(),
    }
}

/// One line of three fields.
fn row(first: &str, second: &str, third: &str) -> String {
    [first, second, third].join("\t") + "\n"
}

/// A package of the tree: its name, its version, and the version applied (`-` when none).
struct Found {
    name: String,
    version: String,
    applied: String,
}

/// `rows(True)` of `scripts/pkg.py`, the fields `updates` needs.
fn found(host: &Host, record: &Table) -> Result<Vec<Found>> {
    let mut all = Vec::new();
    for file in host.packages().manifests()? {
        let manifest: Table = file.text.parse().map_err(|error: toml::de::Error| {
            Error::failed(format!("{} does not parse: {error}", file.path))
        })?;
        let name = text(&manifest, "name", None)?;
        let have = match record.get(name) {
            None => "-",
            Some(Toml::Table(entry)) => text(entry, "version", Some("-"))?,
            Some(_) => return Err(Error::failed("installed.toml is not as expected")),
        };
        text(&manifest, "kind", None)?;
        all.push(Found {
            name: name.to_string(),
            version: text(&manifest, "version", None)?.to_string(),
            applied: have.to_string(),
        });
    }
    Ok(all)
}

impl Read for PkgUpdates {
    type Input = UpdatesInput;
    type Output = UpdateRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg updates",
        summary: "The packages that have a newer version than the one applied",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "waits",
        kind: FieldKind::Boolean,
        help: "The releases that wait for a newer core, not the updates that can be applied",
        is_required: false,
        is_positional: false,
    }];

    fn targets(_input: &UpdatesInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &UpdatesInput, host: &Host) -> Result<UpdateRows> {
        let record = applied(host.packages().installed()?.as_deref());
        let mut lines = String::new();
        let from_repository = |name: &str| matches!(record.get(name), Some(Toml::Table(entry)) if entry.contains_key("repo"));
        for package in found(host, &record)? {
            if from_repository(&package.name) || input.waits || package.applied == "-" {
                continue;
            }
            if version_key(&package.version)? > version_key(&package.applied)? {
                lines.push_str(&row(&package.name, &package.applied, &package.version));
            }
        }
        lines.push_str(&from_repositories(input, host, &record)?);
        Ok(UpdateRows(lines))
    }
}

/// The updates of the packages that came from a repository: the newest release the repository offers.
fn from_repositories(input: &UpdatesInput, host: &Host, record: &Table) -> Result<String> {
    let levels = host.packages().api_levels()?;
    let mut catalog: Vec<(String, String, Value)> = Vec::new();
    for repository in repos::all(host)? {
        let described = CatalogRepository {
            name: repository.name.clone(),
            index: repository.index,
            unsigned: repository.unsigned,
            default: repository.default,
        };
        if let Verdict::Accepted(offers) = host.package_catalog().offers(&described)? {
            for offer in offers {
                catalog.push((offer.package, repository.name.clone(), offer.entry));
            }
        }
    }
    let mut lines = String::new();
    for (name, have) in record {
        let Toml::Table(have) = have else {
            return Err(Error::failed("installed.toml is not as expected"));
        };
        let Some(Toml::String(repository)) = have.get("repo") else {
            continue;
        };
        for (package, source, entry) in &catalog {
            let yanked = entry
                .get("yanked")
                .is_some_and(|flag| flag.as_bool() == Some(true));
            let version = entry.get("version").and_then(Value::as_str).unwrap_or("");
            if package != name || source != repository || yanked {
                continue;
            }
            let applied = text(have, "version", None)?;
            if version_key(version)? <= version_key(applied)? {
                continue;
            }
            let waits = waits_for(entry, levels);
            if input.waits {
                if !waits.is_empty() {
                    lines.push_str(&row(name, version, &waits));
                }
            } else if waits.is_empty() {
                lines.push_str(&row(name, applied, version));
            }
        }
    }
    Ok(lines)
}
