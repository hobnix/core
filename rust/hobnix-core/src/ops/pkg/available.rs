//! `pkg available`: what the package repositories offer, as `hs sys pkg available` prints it (`available` of `scripts/pkg_repo.py`):
//! repository, package, kind, version and the version that is installed (`-` = none), tab separated, packages in name order. A package that
//! is withdrawn is not offered. A repository that does not verify offers nothing (its reason is not part of this answer). The lines are those of
//! the script, byte for byte (tests/pkg-available-rust.sh compares them). Read only.

use super::list::{applied, text};
use super::repos;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{CatalogRepository, Host, Verdict};
use crate::{Error, Result};
use serde_json::Value;
use toml::Value as Toml;

#[cfg(test)]
mod tests;

/// The operation `pkg available`.
pub(crate) struct PkgAvailable;

/// The lines, each ended by a newline.
pub(crate) struct AvailableRows(String);

impl SysLines for AvailableRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// Python's truth of an entry field.
pub(super) fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(fields)) => !fields.is_empty(),
    }
}

/// `str(value)` as Python prints it; None for what is not a scalar (the script would print a repr of a list, which no index holds).
pub(super) fn python_text(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => Some("None".to_string()),
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Bool(true)) => Some("True".to_string()),
        Some(Value::Bool(false)) => Some("False".to_string()),
        Some(Value::Number(number)) => Some(number.to_string()),
        Some(_) => None,
    }
}

impl Read for PkgAvailable {
    type Input = NoInput;
    type Output = AvailableRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg available",
        summary: "What the package repositories offer, with the version that is installed",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<AvailableRows> {
        let installed = applied(host.packages().installed()?.as_deref());
        // `cat.setdefault(name, [])`: by package, the repositories in the order of the list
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
        // `sorted(...)` of the package names (stable: the repositories keep their order)
        catalog.sort_by(|left, right| left.0.cmp(&right.0));
        let mut lines = String::new();
        for (package, repository, entry) in &catalog {
            if is_truthy(entry.get("yanked")) {
                continue;
            }
            let have = match installed.get(package) {
                None => "-",
                Some(Toml::Table(row)) => text(row, "version", Some("-"))?,
                Some(_) => return Err(Error::failed("installed.toml is not as expected")),
            };
            let kind = match entry.get("kind") {
                None => "?".to_string(),
                kind => python_text(kind)
                    .ok_or_else(|| Error::failed("the kind of a package is not text"))?,
            };
            let version = python_text(entry.get("version"))
                .ok_or_else(|| Error::failed("the version of a package is not text"))?;
            let fields = [repository.as_str(), package.as_str(), &kind, &version, have];
            lines.push_str(&fields.join("\t"));
            lines.push('\n');
        }
        Ok(AvailableRows(lines))
    }
}
