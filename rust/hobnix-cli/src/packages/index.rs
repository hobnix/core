//! What the packages of this server declare: the folders that hold them, the facts and words of their manifests, and the tables of
//! `installed.toml`. The reading of `_ext_roots`, `_ext_index` and `_ext_owned_words` of scripts/lib/registry-load.sh.

use hobnix_core::system::Config;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The facts one manifest (`capability.toml` or `package.toml`) states, by the same line patterns as the shell reads them with.
#[derive(Debug, Default, Clone)]
pub(super) struct Facts {
    /// The lines seen: `kind = "recipe"`, `kind = "capability"`, `extension = true`, `protocol = ...`.
    seen: BTreeSet<&'static str>,
    /// `words = ["a", "b"]` on one line, without `ext` and `sys`.
    pub(super) words: Vec<String>,
}

impl Facts {
    pub(super) fn recipe(&self) -> bool {
        self.seen.contains("recipe")
    }

    pub(super) fn capability(&self) -> bool {
        self.seen.contains("capability")
    }

    pub(super) fn extension(&self) -> bool {
        self.seen.contains("extension")
    }

    pub(super) fn protocol(&self) -> bool {
        self.seen.contains("protocol")
    }
}

/// A package folder and what its manifests say.
#[derive(Debug)]
pub(super) struct Package {
    pub(super) dir: PathBuf,
    pub(super) has_capability_file: bool,
    pub(super) from_capability_toml: Facts,
    pub(super) from_package_toml: Facts,
}

/// Every package, by name, and the tables of `installed.toml`.
#[derive(Debug, Default)]
pub(super) struct Index {
    /// The packages with commands or an extension flag, in name order (byte order).
    pub(super) names: BTreeSet<String>,
    pub(super) packages: BTreeMap<String, Package>,
    /// The `[table]` lines of `installed.toml`, as written.
    pub(super) sections: BTreeSet<String>,
    /// The repository of each table (its first `repo = "..."` line).
    pub(super) repos: BTreeMap<String, String>,
}

/// A name a package may have: `^[a-z][a-z0-9-]{0,30}$`.
pub(super) fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|character| character.is_ascii_lowercase())
        && name.len() <= 31
        && chars.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
}

fn state_dir(config: &Config) -> PathBuf {
    PathBuf::from(config.setting("HS_STATE_DIR").unwrap_or("/var/lib/hs"))
}

/// The folders that hold packages, in order (`_ext_roots`).
pub(super) fn roots(config: &Config, registry_file: &Path) -> Vec<PathBuf> {
    if let Some(only) = config.setting("HS_PACKAGES_DIR") {
        return vec![PathBuf::from(only)];
    }
    let base = registry_file
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let mut found = Vec::new();
    for sub in ["capabilities", "packages"] {
        let own = base.join(sub);
        let etc = Path::new("/etc/nixos").join(sub);
        if own.is_dir() {
            found.push(own.clone());
        }
        if config.setting("HS_REGISTRY").is_none() && own != etc && etc.is_dir() {
            found.push(etc);
        }
    }
    let installed = state_dir(config).join("packages/current");
    if installed.is_dir() {
        found.push(installed);
    }
    found
}

fn prefix_key(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?;
    let rest = rest.trim_start_matches([' ', '\t', '\r', '\n']);
    rest.strip_prefix('=').map(|after| {
        after
            .trim_start_matches([' ', '\t', '\r', '\n'])
            .to_string()
    })
}

/// The facts of a manifest's text.
pub(super) fn facts(text: &str) -> Facts {
    let mut facts = Facts::default();
    for line in text.lines() {
        if let Some(value) = prefix_key(line, "kind") {
            if value.starts_with("\"recipe\"") {
                facts.seen.insert("recipe");
            }
            if value.starts_with("\"capability\"") {
                facts.seen.insert("capability");
            }
        }
        if prefix_key(line, "extension").is_some_and(|value| value.starts_with("true")) {
            facts.seen.insert("extension");
        }
        if prefix_key(line, "protocol").is_some() {
            facts.seen.insert("protocol");
        }
        if prefix_key(line, "words").is_some() {
            facts.words.extend(quoted_words(line));
        }
    }
    facts
}

/// Every `"word"` of a line that is `[a-z][a-z0-9-]*` between quotes, except `ext` and `sys`.
fn quoted_words(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut words = Vec::new();
    let mut at = 0;
    while let Some(&character) = chars.get(at) {
        if character == '"' {
            let body: String = chars
                .iter()
                .skip(at.saturating_add(1))
                .take_while(|letter| {
                    letter.is_ascii_lowercase() || letter.is_ascii_digit() || **letter == '-'
                })
                .collect();
            let closing = at.saturating_add(1).saturating_add(body.chars().count());
            let starts_with_letter = body
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_lowercase());
            if starts_with_letter && chars.get(closing) == Some(&'"') {
                if body != "ext" && body != "sys" {
                    words.push(body);
                }
                at = closing.saturating_add(1);
                continue;
            }
        }
        at = at.saturating_add(1);
    }
    words
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// Scans the roots and `installed.toml`.
pub(super) fn scan(config: &Config, registry_file: &Path) -> Index {
    let mut index = Index::default();
    for root in roots(config, registry_file) {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut folders: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .filter(|path| {
                !path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'))
            })
            .collect();
        folders.sort();
        for dir in folders {
            add_package(&mut index, dir);
        }
    }
    read_installed(
        &mut index,
        &state_dir(config).join("packages/installed.toml"),
    );
    index
}

fn add_package(index: &mut Index, dir: PathBuf) {
    let has_capability_file = dir.join("capability.toml").is_file();
    let has_commands = dir.join("commands.tsv").is_file();
    let has_package_toml = dir.join("package.toml").is_file();
    if !(has_capability_file || (has_package_toml && has_commands)) {
        return;
    }
    let from_capability_toml = read(&dir.join("capability.toml"))
        .map(|text| facts(&text))
        .unwrap_or_default();
    let from_package_toml = read(&dir.join("package.toml"))
        .map(|text| facts(&text))
        .unwrap_or_default();
    if !(has_capability_file || from_package_toml.recipe() || from_package_toml.capability()) {
        return;
    }
    let Some(name) = dir.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return;
    };
    if has_commands || from_capability_toml.extension() {
        index.names.insert(name.clone());
    }
    // the first root wins the folder
    if index.packages.contains_key(&name) {
        return;
    }
    index.packages.insert(
        name,
        Package {
            dir,
            has_capability_file,
            from_capability_toml,
            from_package_toml,
        },
    );
}

fn read_installed(index: &mut Index, file: &Path) {
    let Some(text) = read(file) else {
        return;
    };
    let mut section: Option<String> = None;
    for line in text.lines() {
        if line.starts_with('[') {
            section = Some(line.to_string()).filter(|name| !name.contains('\t'));
            if let Some(name) = &section {
                index.sections.insert(name.clone());
            }
        } else if let Some(name) = &section
            && !index.repos.contains_key(name)
            && prefix_key(line, "repo").is_some()
        {
            let value = line.split_once('"').map_or("", |(_, rest)| rest);
            let value = value.split_once('"').map_or(value, |(first, _)| first);
            index.repos.insert(name.clone(), value.to_string());
        }
    }
}
