//! The commands of the enabled packages (`commands.tsv`), merged into the registry as `registry_rows` of scripts/lib/registry-load.sh
//! merges them: a package's rows count when it is on (an extension when its capability is on, a recipe once it has been applied), and
//! only the rows it may carry (filter.rs). Names are in byte order, where the shell sorts with the locale of the caller.

mod filter;
mod index;

use hobnix_core::capability::Capabilities;
use hobnix_core::system::Config;
use index::{Index, Package as Found, valid_name};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Is `repo` one of the default repositories (`config/package-repos.toml`)? The first of the listed files that exists is read.
fn repo_is_default(config: &Config, registry_file: &Path, repo: &str) -> bool {
    let base = registry_file
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let candidates = [
        config
            .setting("HS_PACKAGE_REPOS_FILE")
            .map(Path::new)
            .map(Path::to_path_buf),
        Some(base.join("config/package-repos.toml")),
        Some(Path::new("/etc/nixos/config/package-repos.toml").to_path_buf()),
    ];
    let Some(file) = candidates.into_iter().flatten().find(|path| path.is_file()) else {
        return false;
    };
    let wanted = format!("name = \"{repo}\"");
    std::fs::read_to_string(file).is_ok_and(|text| text.lines().any(|line| line == wanted))
}

/// The first words the package owns beyond `ext <name>` (`_ext_owned_words`): its own name for a capability package installed from a
/// default repository, and the `words` of its manifest.
fn owned_words(
    config: &Config,
    registry_file: &Path,
    index: &Index,
    name: &str,
    package: &Found,
) -> BTreeSet<String> {
    let mut owned = BTreeSet::new();
    let mut own_name = false;
    if !package.has_capability_file && package.from_package_toml.capability() {
        let staged = config
            .setting("HS_STAGE_PKG")
            .filter(|staged| *staged == name)
            .and_then(|_| config.setting("HS_STAGE_REPO"));
        let repo = staged
            .map(str::to_string)
            .or_else(|| index.repos.get(&format!("[package.{name}]")).cloned())
            .unwrap_or_default();
        if !repo.is_empty() && repo_is_default(config, registry_file, &repo) {
            own_name = true;
            owned.insert(name.to_string());
        }
    }
    if package.has_capability_file || own_name {
        let facts = if package.has_capability_file {
            &package.from_capability_toml
        } else {
            &package.from_package_toml
        };
        owned.extend(facts.words.iter().cloned());
    }
    owned
}

/// Who has which word: every package has its own name and the words it owns, in name order.
fn claims(
    config: &Config,
    registry_file: &Path,
    index: &Index,
) -> (
    BTreeMap<String, BTreeSet<String>>,
    BTreeMap<String, Vec<String>>,
) {
    let mut owned_by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut claim: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for name in &index.names {
        claim.entry(name.clone()).or_default().push(name.clone());
        let Some(package) = index.packages.get(name).filter(|_| valid_name(name)) else {
            continue;
        };
        let owned = owned_words(config, registry_file, index, name, package);
        for word in &owned {
            let holders = claim.entry(word.clone()).or_default();
            if !holders.contains(name) {
                holders.push(name.clone());
            }
        }
        owned_by.insert(name.clone(), owned);
    }
    (owned_by, claim)
}

/// Is the package on? An extension when its capability is, a recipe once `installed.toml` has its table.
fn is_on(config: &Config, index: &Index, name: &str, package: &Found) -> bool {
    if package.has_capability_file || package.from_package_toml.capability() {
        Capabilities::from_config(config).is_on(name)
    } else {
        index.sections.contains(&format!("[package.{name}]"))
    }
}

/// The names of every package, as `ext_package_names` prints them (the values of `<package>`).
pub(crate) fn names(config: &Config) -> Vec<String> {
    let Some(registry_file) = config.registry_file() else {
        return Vec::new();
    };
    index::scan(config, Path::new(&registry_file))
        .names
        .into_iter()
        .collect()
}

/// The lines of the registry that the enabled packages add, in name order.
pub(crate) fn rows(config: &Config, registry_file: &Path, core_text: &str) -> Vec<String> {
    let index = index::scan(config, registry_file);
    let (owned_by, claim) = claims(config, registry_file, &index);
    let core_first = filter::core_first(core_text);
    let mut lines = Vec::new();
    for name in &index.names {
        let Some(package) = index.packages.get(name).filter(|_| valid_name(name)) else {
            continue;
        };
        let Ok(commands) = std::fs::read_to_string(package.dir.join("commands.tsv")) else {
            continue;
        };
        if !is_on(config, &index, name, package) {
            continue;
        }
        let owned = owned_by.get(name).cloned().unwrap_or_default();
        let taken: BTreeMap<String, String> = owned
            .iter()
            .filter_map(|word| {
                let other = claim.get(word)?.iter().find(|holder| *holder != name)?;
                Some((word.clone(), other.clone()))
            })
            .collect();
        let dir = package.dir.to_string_lossy();
        let view = filter::Package {
            name,
            dir: &dir,
            owned: &owned,
            taken: &taken,
            protocol: package.from_package_toml.protocol(),
        };
        lines.extend(filter::accepted_rows(&view, &core_first, &commands));
    }
    lines
}

#[cfg(test)]
mod tests;
