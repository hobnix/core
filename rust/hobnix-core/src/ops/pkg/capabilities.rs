//! `pkg capabilities`: the capability packages the repositories offer (`capabilities` of `scripts/pkg.py`, `hs sys pkg capabilities`): name,
//! repository, available version, installed version (`-` = none), state (`new`, `current`, `update`), requires (comma list, `-` = none), type
//! (`feature`|`provider`, `-` = not given), title. `requires` and `type` come from the `package.toml` of the verified release. The lines are
//! those of the script, byte for byte (tests/pkg-capabilities-rust.sh compares them). Read only.

use super::available::{is_truthy, python_text};
use super::cards::manifest;
use super::market::{Listed, Machine, catalog, is_newer};
use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use serde_json::Value;
use toml::{Table, Value as Toml};

#[cfg(test)]
mod tests;

/// The operation `pkg capabilities`.
pub(crate) struct PkgCapabilities;

/// The lines, each ended by a newline.
pub(crate) struct CapabilityRows(String);

impl SysLines for CapabilityRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// Whether the script reads the folder of this entry: letters, digits, `._/-`, no `..`.
fn is_readable_path(listed: &Listed) -> bool {
    let path = match listed.offer.entry.get("path") {
        None => String::new(),
        other => python_text(other).unwrap_or_default(),
    };
    !path.is_empty()
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._/-".contains(&byte))
        && !path.split('/').any(|part| part == "..")
}

/// `^[a-z][a-z0-9-]{0,40}$` of Python, where `$` also stands before a last newline.
fn is_package_name(text: &str) -> bool {
    let name = text.strip_suffix('\n').unwrap_or(text);
    let mut bytes = name.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
        && name.len() <= 41
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// The names of `requires` that are names, `-` when there is none.
fn requires_of(manifest: &Table) -> String {
    let names: Vec<&str> = manifest
        .get("requires")
        .and_then(Toml::as_array)
        .into_iter()
        .flatten()
        .filter_map(Toml::as_str)
        .filter(|name| is_package_name(name))
        .collect();
    if names.is_empty() {
        "-".to_string()
    } else {
        names.join(",")
    }
}

/// `e.get("title") or m.get("title") or "-"`, a tab as a space.
fn title_of(listed: &Listed, manifest: &Table) -> String {
    let listed_title = listed
        .title()
        .filter(|value| is_truthy(Some(value)))
        .and_then(|value| python_text(Some(value)));
    listed_title
        .or_else(|| {
            manifest
                .get("title")
                .and_then(Toml::as_str)
                .filter(|title| !title.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "-".to_string())
        .replace('\t', " ")
}

/// The line of one package of one repository.
fn row_of(host: &Host, machine: &Machine, package: &str, listed: &Listed) -> Result<String> {
    let version = python_text(listed.offer.entry.get("version")).unwrap_or_default();
    let installed = if machine.is_folder(package) {
        machine.recorded_text(package, "version", "?")?
    } else {
        "-".to_string()
    };
    let state = if installed == "-" {
        "new"
    } else if installed == version || !is_newer(&version, &installed) {
        "current"
    } else {
        "update"
    };
    let manifest = manifest(host, listed);
    let kind = manifest
        .get("type")
        .and_then(Toml::as_str)
        .filter(|kind| matches!(*kind, "feature" | "provider"))
        .unwrap_or("-");
    Ok([
        package,
        &listed.repository,
        &version,
        &installed,
        state,
        &requires_of(&manifest),
        kind,
        &title_of(listed, &manifest),
    ]
    .join("\t")
        + "\n")
}

impl Read for PkgCapabilities {
    type Input = NoInput;
    type Output = CapabilityRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg capabilities",
        summary: "The capability packages the repositories offer",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<CapabilityRows> {
        let machine = Machine::read(host)?;
        let mut lines = String::new();
        for (package, listed) in catalog(host)? {
            let is_capability =
                listed.offer.entry.get("kind").and_then(Value::as_str) == Some("capability");
            if is_capability && listed.offer.unavailable.is_none() && is_readable_path(&listed) {
                lines.push_str(&row_of(host, &machine, &package, &listed)?);
            }
        }
        Ok(CapabilityRows(lines))
    }
}
