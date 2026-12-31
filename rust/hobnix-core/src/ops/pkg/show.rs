//! `pkg show`: what a package is and would ask, read from its newest verified release (`show` of `scripts/pkg_repo.py`, `hs sys pkg show
//! <name>`): `key TAB value` lines, an empty value is `-`, a list is a comma list; `screenshot`, `route`, `ask`, `step` and `slot_off` lines
//! repeat. The lines are those of the script (tests/pkg-show-rust.sh compares them). Nothing is installed or fetched.

use super::available::python_text;
use super::verified::{Verified, verified_package};
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use toml::{Table, Value as Toml};

mod slots;
mod steps;
mod values;

#[cfg(test)]
mod tests;

use values::{clean_row, field, table_of, words_of};

/// The operation `pkg show`.
pub(crate) struct PkgShow;

/// Which package, and of which repository when more than one has it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShowInput {
    /// The name of the package.
    pub(crate) name: String,
    /// The repository; empty is as none.
    #[serde(default)]
    pub(crate) repo: Option<String>,
}

/// The lines, each ended by a newline.
pub(crate) struct ShowRows(String);

impl SysLines for ShowRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// The release tag and the commit the install job must use.
pub(super) fn release_of(host: &Host, package: &Verified) -> Result<(String, String)> {
    let listed = &package.listed;
    let entry = &listed.offer.entry;
    let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default();
    if listed.index {
        // `v<version>-<8 of the commit><8 of the tree hash>`: a plan made for this tag is only installed as these files
        let commit = text("commit");
        let tag = format!(
            "v{}-{}{}",
            text("version"),
            commit.get(..8).unwrap_or(commit),
            text("tree").get(7..15).unwrap_or_default()
        );
        return Ok((tag, commit.to_string()));
    }
    let tag = listed.offer.tag.clone().unwrap_or_default();
    let commit = host
        .package_folders()
        .commit_of(&listed.repository, &tag)?
        .ok_or_else(|| {
            Error::refused(format!(
                "{}: the tag {tag} has no commit",
                listed.repository
            ))
        })?;
    Ok((tag, commit))
}

/// The `key TAB value` lines of the manifest and the release.
fn facts(name: &str, package: &Verified, tag: &str, commit: &str) -> Result<Vec<Vec<String>>> {
    let manifest = &package.manifest;
    let app = table_of(manifest, "app")?;
    let uses = table_of(&app, "uses")?;
    let of = |table: &Table, key: &str| field(table.get(key));
    let or = |key: &str, default: &str| match manifest.get(key) {
        None => Ok(default.to_string()),
        value => field(value),
    };
    let needs: Vec<String> = [
        words_of(manifest, "needs")?,
        words_of(manifest, "requires")?,
    ]
    .concat();
    let listed_needs = field(Some(&Toml::Array(
        needs.into_iter().map(Toml::String).collect(),
    )))?;
    let gpu = if values::is_truthy(uses.get("gpu")) {
        "yes"
    } else {
        "no"
    };
    let pairs: [(&str, String); 23] = [
        ("status", "ok".to_string()),
        ("name", field(Some(&Toml::String(name.to_string())))?),
        ("kind", or("kind", "?")?),
        ("repo", package.listed.repository.clone()),
        ("version", of(manifest, "version")?),
        ("tag", tag.to_string()),
        ("commit", commit.to_string()),
        ("title", of(manifest, "title")?),
        ("description", of(manifest, "description")?),
        ("description_de", of(manifest, "description_de")?),
        ("audience", or("audience", "generic")?),
        ("requires_core", of(manifest, "requires_core")?),
        ("icon", of(manifest, "icon")?),
        ("category", of(manifest, "category")?),
        ("app_version", of(manifest, "app_version")?),
        ("upstream", of(manifest, "upstream")?),
        ("needs", listed_needs),
        ("input", or("input", "none")?),
        ("instances", of(&app, "instances")?),
        ("ram_mb", of(&uses, "ram_mb")?),
        ("disk_gb", of(&uses, "disk_gb")?),
        ("ports", of(&uses, "ports")?),
        ("gpu", gpu.to_string()),
    ];
    Ok(pairs
        .into_iter()
        .map(|(key, value)| vec![key.to_string(), value])
        .collect())
}

/// The `screenshot`, `route` and `ask` lines.
fn lists(manifest: &Table) -> Result<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    for shot in manifest
        .get("screenshots")
        .and_then(Toml::as_array)
        .into_iter()
        .flatten()
    {
        rows.push(vec!["screenshot".to_string(), field(Some(shot))?]);
    }
    let routes = table_of(&table_of(manifest, "app")?, "routes")?;
    let default_route = routes.get("default").and_then(Toml::as_str);
    let mut names: Vec<&String> = routes.keys().collect();
    names.sort();
    for name in names {
        let Some(route) = routes.get(name).and_then(Toml::as_table) else {
            continue;
        };
        let or = |key: &str, default: &str| match route.get(key) {
            None => Ok(default.to_string()),
            value => field(value),
        };
        let is_default = if default_route == Some(name.as_str()) {
            "yes"
        } else {
            "no"
        };
        rows.push(vec![
            "route".to_string(),
            field(Some(&Toml::String(name.clone())))?,
            field(route.get("port"))?,
            or("scheme", "http")?,
            or("exposure", "private-ok")?,
            is_default.to_string(),
        ]);
    }
    for question in manifest
        .get("ask")
        .and_then(Toml::as_array)
        .into_iter()
        .flatten()
    {
        let question = question
            .as_table()
            .ok_or_else(|| Error::refused("a question of the manifest is no table"))?;
        let mut row = vec!["ask".to_string()];
        for key in [
            "key", "label", "type", "choices", "default", "pattern", "when",
        ] {
            row.push(field(question.get(key))?);
        }
        rows.push(row);
    }
    Ok(rows)
}

impl Read for PkgShow {
    type Input = ShowInput;
    type Output = ShowRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg show",
        summary: "What a package is and would ask",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "name",
            help: "the name of the package",
            is_required: true,
            is_positional: true,
            kind: FieldKind::Text,
        },
        Field {
            name: "repo",
            help: "the repository, when more than one has the package",
            is_required: false,
            is_positional: false,
            kind: FieldKind::Text,
        },
    ];

    fn targets(_input: &ShowInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &ShowInput, host: &Host) -> Result<ShowRows> {
        let repo = input.repo.as_deref().filter(|repo| !repo.is_empty());
        let package = verified_package(host, &input.name, repo)?;
        let (tag, commit) = release_of(host, &package)?;
        let mut rows = facts(&input.name, &package, &tag, &commit)?;
        rows.extend(lists(&package.manifest)?);
        rows.extend(steps::steps(&package.manifest)?);
        rows.extend(slots::off(host, &package)?);
        Ok(ShowRows(rows.iter().map(|row| clean_row(row)).collect()))
    }
}
