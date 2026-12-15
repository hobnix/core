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
}

/// The [`Parts`] of this machine.
#[derive(Debug)]
pub(crate) struct PartFiles {
    roots: Vec<PathBuf>,
    capabilities_file: PathBuf,
}

impl PartFiles {
    pub(crate) fn new(config: &Config) -> PartFiles {
        PartFiles {
            roots: roots(config),
            capabilities_file: config.capabilities_file(DEFAULT_CAPABILITIES_FILE),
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
}

#[cfg(test)]
mod tests;
