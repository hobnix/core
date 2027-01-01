//! Who needs a package: `pkg_dependents` of scripts/lib/pkg-deps.sh, which `hs ext disable` uses too. A package needs another when its
//! `requires` or `needs` names it, or names an interface that it `provides` and that no other package that is on provides.

use crate::Result;
use crate::ops::parts::list::is_on;
use crate::system::{Host, PartFolder};
use std::collections::BTreeMap;

/// A name as the folders of packages have it: `^[a-z][a-z0-9-]{0,40}$`.
pub(in crate::ops::pkg) fn is_package_name(name: &str) -> bool {
    name.len() <= 41
        && name.starts_with(|first: char| first.is_ascii_lowercase())
        && name
            .chars()
            .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-')
}

/// The names of a one-line array `key = [...]` of the manifest; the first line that assigns to the key counts.
fn list(folder: &PartFolder, key: &str) -> Vec<String> {
    let text = folder
        .capability_toml
        .as_deref()
        .or(folder.package_toml.as_deref())
        .unwrap_or_default();
    let found = text.split('\n').find_map(|line| {
        let value = line.strip_prefix(key)?.trim_start().strip_prefix('=')?;
        value.trim().strip_prefix('[')?.strip_suffix(']')
    });
    found
        .unwrap_or_default()
        .split(',')
        .map(|word| word.replace([' ', '"', '\''], ""))
        .filter(|word| !word.is_empty())
        .collect()
}

fn is_extension(folder: &PartFolder) -> bool {
    folder.capability_toml.is_some()
        || folder.package_toml.as_deref().is_some_and(|text| {
            text.split('\n').any(|line| {
                line.strip_prefix("kind")
                    .and_then(|rest| rest.trim_start().strip_prefix('='))
                    .map(str::trim_start)
                    .is_some_and(|value| {
                        value.starts_with("\"capability\"") || value.starts_with("\"extension\"")
                    })
            })
        })
}

/// An extension is on when its capability is; a recipe once it was applied here.
fn is_in_use(folder: &PartFolder, installed: &str, host: &Host) -> Result<bool> {
    if is_extension(folder) {
        return is_on(&folder.name, host);
    }
    let header = format!("[package.{}]", folder.name);
    Ok(installed.split('\n').any(|line| line == header))
}

/// The packages that are on and need `name`, by name.
pub(super) fn of(name: &str, host: &Host) -> Result<Vec<String>> {
    // the first folder of a name counts, in the order of the roots
    let mut folders: BTreeMap<String, PartFolder> = BTreeMap::new();
    for folder in host.parts().folders()? {
        let has_manifest = folder.capability_toml.is_some() || folder.package_toml.is_some();
        if has_manifest && is_package_name(&folder.name) {
            folders.entry(folder.name.clone()).or_insert(folder);
        }
    }
    let installed = host.packages().installed()?.unwrap_or_default();
    let mut on = Vec::new();
    for folder in folders.values() {
        if is_in_use(folder, &installed, host)? {
            on.push(folder);
        }
    }
    let provided = folders
        .get(name)
        .map(|folder| list(folder, "provides"))
        .unwrap_or_default();
    let has_other_provider = |interface: &String| {
        on.iter()
            .any(|other| other.name != name && list(other, "provides").contains(interface))
    };
    let needs_it = |folder: &&PartFolder| {
        list(folder, "requires")
            .into_iter()
            .chain(list(folder, "needs"))
            .any(|wanted| {
                wanted == name || provided.contains(&wanted) && !has_other_provider(&wanted)
            })
    };
    Ok(on
        .iter()
        .filter(|folder| folder.name != name && needs_it(folder))
        .map(|folder| folder.name.clone())
        .collect())
}
