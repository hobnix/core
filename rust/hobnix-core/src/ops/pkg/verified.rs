//! The package a repository offers under a name, from its newest verified release, and its manifest (`verified_package`, `choose` and
//! `check_entry` of `scripts/pkg_repo.py`): what every read about one package starts from. The refusals say what the script says, except where
//! the script quotes the words of the TOML parser of python. Nothing is fetched and nothing changes.

use super::available::{is_truthy, python_text};
use super::market::{Listed, catalog};
use super::repos;
use super::updates::{core_high, required_level};
use crate::system::{CatalogRepository, Host, PackagePin, Verdict};
use crate::{Error, Result};
use regex::Regex;
use serde_json::Value;
use toml::{Table, Value as Toml};

#[cfg(test)]
mod tests;

/// A package of a verified release.
pub(super) struct Verified {
    pub(super) listed: Listed,
    pub(super) manifest: Table,
}

impl Verified {
    /// The name the manifest says, which `verified_package` compared with the one asked for.
    pub(super) fn name(&self) -> String {
        let said = self.manifest.get("name").and_then(Toml::as_str);
        said.unwrap_or_default().to_string()
    }

    /// What the signed index names of the folder; None for a repository without an index.
    pub(super) fn pin(&self) -> Result<Option<PackagePin>> {
        if !self.listed.index {
            return Ok(None);
        }
        pin_of(&self.listed).map(Some)
    }

    /// The bytes of `file` of the package folder; a file larger than `limit` is refused before it is read.
    pub(super) fn file(&self, host: &Host, file: &str, limit: Option<usize>) -> Result<Vec<u8>> {
        read_file(host, &self.listed, file, limit)
    }
}

/// The folder of the entry, refused when it is not a plain path below the repository.
fn folder_of(listed: &Listed) -> Result<String> {
    let path = match listed.offer.entry.get("path") {
        None => String::new(),
        other => python_text(other).unwrap_or_default(),
    };
    let plain = !path.is_empty()
        && path
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._/-".contains(&byte))
        && !path.split('/').any(|part| part == "..");
    if plain {
        return Ok(path);
    }
    Err(Error::refused(format!(
        "{}: the path '{path}' in index.toml is not allowed",
        listed.repository
    )))
}

fn pin_of(listed: &Listed) -> Result<PackagePin> {
    let repository = &listed.repository;
    let entry = &listed.offer.entry;
    let text = |key: &str| entry.get(key).and_then(Value::as_str).map(str::to_string);
    let (Some(commit), Some(tree)) = (text("commit"), text("tree")) else {
        return Err(Error::refused(format!(
            "{repository}: the index names no commit and tree hash"
        )));
    };
    Ok(PackagePin {
        repository: repository.clone(),
        commit,
        path: folder_of(listed)?,
        tree,
    })
}

fn read_file(host: &Host, listed: &Listed, file: &str, limit: Option<usize>) -> Result<Vec<u8>> {
    let repository = &listed.repository;
    let path = folder_of(listed)?;
    let read = if listed.index {
        let pin = pin_of(listed)?;
        host.package_folders().read(&pin, file, limit)?
    } else {
        let Some(tag) = &listed.offer.tag else {
            return Err(Error::refused(format!(
                "{repository}: there is no verified release tag"
            )));
        };
        host.package_folders()
            .read_tagged(repository, tag, &path, file, limit)?
    };
    match read {
        Verdict::Accepted(bytes) => Ok(bytes),
        Verdict::Refused(reason) => Err(Error::refused(reason)),
    }
}

/// Why the repositories that do not verify are left out of the catalog; a repository that only has no release yet says nothing.
fn unverified(host: &Host, wanted: Option<&str>) -> Result<Vec<String>> {
    let mut reasons = Vec::new();
    for repository in repos::all(host)? {
        if wanted.is_some_and(|name| name != repository.name) {
            continue;
        }
        let described = CatalogRepository {
            name: repository.name.clone(),
            index: repository.index,
            unsigned: repository.unsigned,
            default: repository.default,
        };
        if let Verdict::Refused(reason) = host.package_catalog().listed(&described)?
            && !reason.contains("no release tag")
        {
            reasons.push(reason);
        }
    }
    Ok(reasons)
}

/// Whether a package of this name is in the checkout itself (not one installed from a repository).
fn is_built_in(host: &Host, name: &str) -> Result<bool> {
    for file in host.packages().manifests()? {
        let manifest: Table = file.text.parse().map_err(|error: toml::de::Error| {
            Error::failed(format!("{} does not parse: {error}", file.path))
        })?;
        if manifest.get("name").and_then(Toml::as_str) == Some(name)
            && !file.path.contains("/current/")
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `choose`: the one repository entry of `name`, refused when there is none, more than one, a built-in of that name or a withdrawn release.
fn choose(host: &Host, name: &str, wanted: Option<&str>) -> Result<Listed> {
    let mut found = Vec::new();
    let mut unavailable = None;
    for (package, listed) in catalog(host)? {
        if package != name || wanted.is_some_and(|repo| repo != listed.repository) {
            continue;
        }
        match &listed.offer.unavailable {
            Some(reason) => unavailable = unavailable.or_else(|| Some(reason.clone())),
            None => found.push(listed),
        }
    }
    if found.len() > 1 {
        let repositories: Vec<&str> = found.iter().map(|one| one.repository.as_str()).collect();
        return Err(Error::refused(format!(
            "{name} is in {}: name one with --repo (a package name is never shadowed silently)",
            repositories.join(", ")
        )));
    }
    let Some(listed) = found.pop() else {
        if let Some(reason) = unavailable {
            // the catalog says why in a sentence; the script's refusal gives what the fetch said alone
            let why = reason
                .strip_prefix("its commit could not be fetched: ")
                .unwrap_or(&reason);
            return Err(Error::refused(format!("{name} is not available: {why}")));
        }
        let reasons = unverified(host, wanted)?;
        return Err(Error::refused(if reasons.is_empty() {
            format!("no package {name} in the repositories (hs pkg fetch updates them)")
        } else {
            format!(
                "{name}: not shown, no verified release: {}",
                reasons.join("; ")
            )
        }));
    };
    if is_built_in(host, name)? {
        return Err(Error::refused(format!(
            "{name} is part of this installation already (a built-in package is not replaced by a repository)"
        )));
    }
    let entry = &listed.offer.entry;
    if is_truthy(entry.get("yanked")) {
        let version = python_text(entry.get("version")).unwrap_or_default();
        let why = if is_truthy(entry.get("yanked_reason")) {
            format!(
                ": {}",
                python_text(entry.get("yanked_reason")).unwrap_or_default()
            )
        } else {
            String::new()
        };
        return Err(Error::refused(format!(
            "{name} {version} was withdrawn (yanked){why}: it is not installed"
        )));
    }
    Ok(listed)
}

/// Whether `text` matches `pattern` as a whole.
fn matches(pattern: &str, text: &str) -> Result<bool> {
    Ok(Regex::new(pattern)
        .map_err(|error| Error::failed("a pattern does not compile").because(error))?
        .is_match(text))
}

/// `core_misfit`: why the API level of this core is outside what the entry asks for.
fn core_misfit(name: &str, entry: &Value, level: u64) -> Option<String> {
    let required = required_level(entry);
    let bound = entry.get("requires_core_max").filter(|max| !max.is_null());
    let (Some(low), true) = (required, bound.is_none() || core_high(entry).is_some()) else {
        return Some(format!(
            "{name}: requires_core must look like \">=1\" and requires_core_max, when given, be a whole number from that level"
        ));
    };
    if low > u128::from(level) {
        return Some(format!(
            "{name} needs a newer core: it works from core API level {low}, this server has {level} (hs update first)"
        ));
    }
    match core_high(entry) {
        Some(high) if high < i128::from(level) => Some(format!(
            "{name} does not support this core yet: it works up to core API level {high}, this server has {level} (wait for a release of the package that does)"
        )),
        _ => None,
    }
}

/// `check_entry`: what the index says is checked before a file of the package is read.
fn check_entry(host: &Host, name: &str, listed: &Listed) -> Result<()> {
    folder_of(listed)?;
    if !matches(r"^[a-z][a-z0-9-]{0,40}\n?\z", name)? {
        return Err(Error::refused(format!("{name}: not a package name")));
    }
    let entry = &listed.offer.entry;
    let level = host.packages().api_levels()?.core;
    if let Some(reason) = core_misfit(name, entry, level) {
        return Err(Error::refused(format!(
            "{reason} (the index of {})",
            listed.repository
        )));
    }
    let version = python_text(entry.get("version")).unwrap_or_default();
    if !matches(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)\n?\z", &version)? {
        return Err(Error::refused(format!(
            "{name}: the version in the index is not semver"
        )));
    }
    Ok(())
}

/// `verified_package`: the entry of `name` and its `package.toml`, which must say the same name and version.
pub(super) fn verified_package(host: &Host, name: &str, wanted: Option<&str>) -> Result<Verified> {
    let listed = choose(host, name, wanted)?;
    check_entry(host, name, &listed)?;
    let bytes = read_file(host, &listed, "package.toml", None)?;
    let manifest = String::from_utf8(bytes)
        .ok()
        .and_then(|text| text.parse::<Table>().ok())
        .ok_or_else(|| Error::refused(format!("{name}: package.toml is not valid")))?;
    let said = |key: &str| manifest.get(key).and_then(Toml::as_str);
    let listed_version = listed.offer.entry.get("version").and_then(Value::as_str);
    if said("name") != Some(name) || said("version") != listed_version {
        return Err(Error::refused(format!(
            "{name}: package.toml (name {}, version {}) does not match the index ({})",
            said("name").unwrap_or("None"),
            said("version").unwrap_or("None"),
            python_text(listed.offer.entry.get("version")).unwrap_or_default()
        )));
    }
    Ok(Verified { listed, manifest })
}
