//! The package manifests of this machine as files (ADR 0036 SA1): the `package.toml` of every package that is in the checkout or was
//! installed from a repository, and `installed.toml`, which says which version was applied. It is what `manifests()` and `installed()` of
//! scripts/pkg.py read. Read only.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// The checkout on a server: the scripts run from a copy in the store that has no `config/`, so this is the source then.
const SERVER_CHECKOUT: &str = "/etc/nixos";
/// The folders of a checkout that hold packages, in the order `manifests()` of pkg.py looks at them.
const CHECKOUT_FOLDERS: [&str; 2] = ["packages", "capabilities"];
/// The packages installed from a repository, under the state folder.
const INSTALLED_FOLDER: &str = "packages/current";
/// The record of what was applied, under the state folder.
const INSTALLED_FILE: &str = "packages/installed.toml";
/// The repositories that were added, under the state folder.
const ADDED_FILE: &str = "packages/repos.toml";
/// The default repositories, in the tree.
const DEFAULTS_FILE: &str = "config/package-repos.toml";
/// The file that tells a tree is the one with `config/` (`root()` of pkg.py).
const MARK: &str = "config/package-repos.toml";

/// One `package.toml` and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageFile {
    /// The path, for a message.
    pub path: String,
    /// The text.
    pub text: String,
}

/// The two files that list the package repositories.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepositoryFiles {
    /// The text of `config/package-repos.toml` (the default repositories); None when it cannot be read.
    pub defaults: Option<String>,
    /// The text of `repos.toml` in the packages folder of the state folder (the ones that were added); None when it cannot be read.
    pub added: Option<String>,
}

/// The package manifests of this machine.
pub trait Packages: fmt::Debug + Send + Sync {
    /// Read. Every `package.toml`: of the folders `packages/` and `capabilities/` of the checkout, then of the packages installed from a
    /// repository, each folder by name. A folder that is not there has none.
    ///
    /// # Errors
    /// `Refused` when a folder or a manifest cannot be read, `Unparsable` when a manifest is not UTF-8 (pkg.py stops there too).
    fn manifests(&self) -> Result<Vec<PackageFile>, SystemError>;

    /// Read. The text of `installed.toml`; None when it is not there or cannot be read (pkg.py then has no package applied).
    ///
    /// # Errors
    /// None today.
    fn installed(&self) -> Result<Option<String>, SystemError>;

    /// Read. The files that list the repositories.
    ///
    /// # Errors
    /// None today.
    fn repositories(&self) -> Result<RepositoryFiles, SystemError>;
}

/// The [`Packages`] of this machine.
#[derive(Debug)]
pub(crate) struct PackageFiles {
    folders: Vec<PathBuf>,
    installed: PathBuf,
    defaults: PathBuf,
    added: PathBuf,
}

impl PackageFiles {
    pub(crate) fn new(config: &Config) -> PackageFiles {
        let root = tree_root(config);
        let state = config.state_folder();
        let mut folders: Vec<PathBuf> = CHECKOUT_FOLDERS
            .iter()
            .map(|folder| root.join(folder))
            .collect();
        folders.push(state.join(INSTALLED_FOLDER));
        PackageFiles {
            folders,
            installed: state.join(INSTALLED_FILE),
            defaults: root.join(DEFAULTS_FILE),
            added: state.join(ADDED_FILE),
        }
    }
}

/// `root()` of pkg.py: `HS_PACKAGES_ROOT` when it is a folder, else the first of the tree of the scripts and `HS_NIXOS_DIR` (`/etc/nixos`)
/// that has `config/package-repos.toml`, else the tree of the scripts.
pub(super) fn tree_root(config: &Config) -> PathBuf {
    if let Some(root) = config.filled("HS_PACKAGES_ROOT").map(PathBuf::from)
        && root.is_dir()
    {
        return root;
    }
    let scripts_tree = config
        .scripts_folder()
        .map(Path::new)
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    let server = PathBuf::from(config.filled("HS_NIXOS_DIR").unwrap_or(SERVER_CHECKOUT));
    scripts_tree
        .iter()
        .chain(std::iter::once(&server))
        .find(|tree| tree.join(MARK).is_file())
        .cloned()
        .or(scripts_tree)
        .unwrap_or_default()
}

fn failure(path: &Path, kind: SystemErrorKind) -> SystemError {
    SystemError::new(
        SystemName::Packages,
        "read",
        path.display().to_string(),
        kind,
    )
}

impl Packages for PackageFiles {
    fn manifests(&self) -> Result<Vec<PackageFile>, SystemError> {
        let mut found = Vec::new();
        for folder in self.folders.iter().filter(|folder| folder.is_dir()) {
            let mut names: Vec<String> = fs::read_dir(folder)
                .map_err(|_unreadable| failure(folder, SystemErrorKind::Refused))?
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            // `sorted(os.listdir())`: by code point, which is the order of the bytes of UTF-8
            names.sort();
            for name in names {
                let path = folder.join(&name).join("package.toml");
                if !path.is_file() {
                    continue;
                }
                let bytes = fs::read(&path)
                    .map_err(|_unreadable| failure(&path, SystemErrorKind::Refused))?;
                let text = String::from_utf8(bytes)
                    .map_err(|_not_utf8| failure(&path, SystemErrorKind::Unparsable))?;
                found.push(PackageFile {
                    path: path.display().to_string(),
                    text,
                });
            }
        }
        Ok(found)
    }

    fn installed(&self) -> Result<Option<String>, SystemError> {
        Ok(fs::read_to_string(&self.installed).ok())
    }

    fn repositories(&self) -> Result<RepositoryFiles, SystemError> {
        Ok(RepositoryFiles {
            defaults: fs::read_to_string(&self.defaults).ok(),
            added: fs::read_to_string(&self.added).ok(),
        })
    }
}
