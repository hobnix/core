//! The optional parts of this machine as files (ADR 0036 SA1): the folders that hold them and the list of the capabilities the running
//! system was built with. It is what `_ext_roots` of scripts/lib/registry-load.sh and `capability_file` of scripts/lib/capability.sh do.

use super::config::Config;
use super::error::SystemError;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// The file of the capabilities the running system was built with, when `HS_CAPABILITIES_FILE` does not name another.
const DEFAULT_CAPABILITIES_FILE: &str = "/etc/hs/capabilities";
/// The checkout on a server: the scripts run from a copy in the store that has no `capabilities/`, so this is the source then.
const SERVER_CHECKOUT: &str = "/etc/nixos";
/// The packages installed from a repository, under the state folder.
const INSTALLED: &str = "packages/current";
/// The names of the folders under the checkout that hold packages, in the order they are looked at.
const KINDS: [&str; 2] = ["capabilities", "packages"];

/// The legacy files of `/etc/hs` that Nix still writes for the runtime settings that have one (`_setting_legacy` of scripts/lib/setting.sh,
/// which tests/schema.sh keeps equal to the `legacy` fields of config/schema.toml; tests/parts-list-rust.sh reads each of them).
const LEGACY_SETTINGS: [(&str, &str); 6] = [
    ("language", "language"),
    ("icons", "icons"),
    ("loginMessage", "login-message"),
    ("backupNewShares", "backup-new-shares"),
    ("notifyUrl", "notify-url"),
    ("heartbeatUrl", "heartbeat-url"),
];
/// The settings whose old file says `on` or `off` where the setting says `true` or `false`.
const SWITCH_SETTINGS: [&str; 2] = ["loginMessage", "backupNewShares"];

/// Which of the two lists the user keeps in the state folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    /// `capabilities-on`: parts switched on at once, without a rebuild.
    On,
    /// `capabilities-off`: parts switched off at once.
    Off,
}

/// One row of a table of capabilities: a name and the runtime settings that switch it on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switch {
    /// The name of the part.
    pub name: String,
    /// The settings of the second column, which lists them with commas.
    pub settings: Vec<String>,
}

/// One folder of a package, as the files in it say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartFolder {
    /// The name of the folder.
    pub name: String,
    /// Whether it holds a `module.nix`.
    pub has_module_file: bool,
    /// Whether it holds a `capability.toml`, and its text.
    pub capability_toml: Option<String>,
    /// Whether it holds a `package.toml`, and its text.
    pub package_toml: Option<String>,
}

/// The parts of this machine.
pub trait Parts: fmt::Debug + Send + Sync {
    /// Read. The folders of every root, the roots in the order the registry looks at them, the folders of a root by name; a root that is
    /// not there has none. A name that is no folder (a file, a broken link) is left out; text that is not UTF-8 is none.
    ///
    /// # Errors
    /// None today; the answer is what is there.
    fn folders(&self) -> Result<Vec<PartFolder>, SystemError>;

    /// Read. The text of the file of the capabilities the system was built with; None when it is not there or cannot be read.
    ///
    /// # Errors
    /// None today.
    fn built_capabilities(&self) -> Result<Option<String>, SystemError>;

    /// Read. The text of `capabilities-on` or `capabilities-off` in the state folder; None when it is not there.
    ///
    /// # Errors
    /// None today.
    fn overlay(&self, which: Overlay) -> Result<Option<String>, SystemError>;

    /// Read. The rows of the tables of capabilities, the core table first and the one of the installed packages after it; a table that
    /// cannot be read has none.
    ///
    /// # Errors
    /// None today.
    fn switches(&self) -> Result<Vec<Switch>, SystemError>;

    /// Read. The value of a runtime setting: the first line of its file, else of its old file in `/etc/hs`; None when it is set nowhere.
    ///
    /// # Errors
    /// None today.
    fn setting(&self, key: &str) -> Result<Option<String>, SystemError>;

    /// Read. As [`Parts::setting`], with the old file named by the caller (`legacy` of the schema; empty for none) instead of the table.
    ///
    /// # Errors
    /// None today.
    fn setting_with_legacy(&self, key: &str, legacy: &str) -> Result<Option<String>, SystemError>;
}

/// The [`Parts`] of this machine.
#[derive(Debug)]
pub(crate) struct PartFiles {
    roots: Vec<PathBuf>,
    capabilities_file: PathBuf,
    state_folder: PathBuf,
    settings_folder: PathBuf,
    etc_folder: PathBuf,
    tables: Vec<PathBuf>,
}

impl PartFiles {
    pub(crate) fn new(config: &Config) -> PartFiles {
        PartFiles {
            roots: roots(config),
            capabilities_file: config.capabilities_file(DEFAULT_CAPABILITIES_FILE),
            state_folder: config.state_folder(),
            settings_folder: config.settings_folder(),
            etc_folder: config.etc_folder(),
            tables: config.capability_tables(),
        }
    }
}

/// The folders that hold packages, as `_ext_roots` gives them.
fn roots(config: &Config) -> Vec<PathBuf> {
    if let Some(only) = config.filled("HS_PACKAGES_DIR") {
        return vec![PathBuf::from(only)];
    }
    let checkout = checkout_of(config);
    let mut roots = Vec::new();
    for kind in KINDS {
        let own = checkout.join(kind);
        let server = Path::new(SERVER_CHECKOUT).join(kind);
        if own.is_dir() {
            roots.push(own.clone());
        }
        // a test that names its registry reads only its own tree
        if config.filled("HS_REGISTRY").is_none() && own != server && server.is_dir() {
            roots.push(server);
        }
    }
    let installed = config.state_folder().join(INSTALLED);
    if installed.is_dir() {
        roots.push(installed);
    }
    roots
}

/// The checkout the registry file belongs to: two folders above the one that holds it (`_ext_base`). Empty, as in the shell, when it
/// cannot be entered.
fn checkout_of(config: &Config) -> PathBuf {
    let Some(registry) = config.registry_file() else {
        return PathBuf::new();
    };
    // `$f/../..` for the folder `$f` that holds the file
    let folder = Path::new(&registry)
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent);
    folder
        .filter(|path| path.is_dir())
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

fn text_of(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

impl Parts for PartFiles {
    fn folders(&self) -> Result<Vec<PartFolder>, SystemError> {
        let mut found = Vec::new();
        for root in &self.roots {
            let Ok(entries) = fs::read_dir(root) else {
                continue;
            };
            let mut inside: Vec<PartFolder> = entries
                .filter_map(Result::ok)
                // the shell's `*/` takes no name that starts with a dot and only folders (a link to one too)
                .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
                .filter(|entry| entry.path().is_dir())
                .filter_map(|entry| {
                    let path = entry.path();
                    Some(PartFolder {
                        name: entry.file_name().into_string().ok()?,
                        has_module_file: path.join("module.nix").is_file(),
                        capability_toml: text_of(&path.join("capability.toml")),
                        package_toml: text_of(&path.join("package.toml")),
                    })
                })
                .collect();
            inside.sort_by(|left, right| left.name.cmp(&right.name));
            found.extend(inside);
        }
        Ok(found)
    }

    fn built_capabilities(&self) -> Result<Option<String>, SystemError> {
        Ok(text_of(&self.capabilities_file))
    }

    fn overlay(&self, which: Overlay) -> Result<Option<String>, SystemError> {
        let name = match which {
            Overlay::On => "capabilities-on",
            Overlay::Off => "capabilities-off",
        };
        Ok(text_of(&self.state_folder.join(name)))
    }

    fn switches(&self) -> Result<Vec<Switch>, SystemError> {
        let mut rows = Vec::new();
        for table in &self.tables {
            let Some(text) = text_of(table) else {
                continue;
            };
            for line in text.split('\n') {
                let mut columns = line.split('\t');
                let (Some(name), second) = (columns.next(), columns.next().unwrap_or_default())
                else {
                    continue;
                };
                rows.push(Switch {
                    name: name.to_string(),
                    settings: second
                        .replace(',', " ")
                        .split_whitespace()
                        .map(str::to_string)
                        .collect(),
                });
            }
        }
        Ok(rows)
    }

    fn setting(&self, key: &str) -> Result<Option<String>, SystemError> {
        let legacy = LEGACY_SETTINGS
            .iter()
            .find(|(name, _)| *name == key)
            .map_or("", |(_, file)| *file);
        self.setting_with_legacy(key, legacy)
    }

    fn setting_with_legacy(&self, key: &str, legacy: &str) -> Result<Option<String>, SystemError> {
        // a key is a file name: one that is a path is not a setting
        if key.is_empty() || key.contains('/') {
            return Ok(None);
        }
        let file = match key {
            "notifyUrl" => self.state_folder.join("notify-url"),
            "heartbeatUrl" => self.state_folder.join("heartbeat-url"),
            other => self.settings_folder.join(other),
        };
        if let Some(text) = text_of(&file) {
            return Ok(Some(first_line(&text)));
        }
        if legacy.is_empty() || legacy.contains('/') {
            return Ok(None);
        }
        let Some(text) = text_of(&self.etc_folder.join(legacy)) else {
            return Ok(None);
        };
        let value = first_line(&text);
        Ok(Some(
            match (SWITCH_SETTINGS.contains(&key), value.as_str()) {
                (true, "on") => "true".to_string(),
                (true, "off") => "false".to_string(),
                _ => value,
            },
        ))
    }
}

/// `IFS= read -r v`: what is before the first line break, with nothing taken off.
fn first_line(text: &str) -> String {
    text.split('\n').next().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests;
