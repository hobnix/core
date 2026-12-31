//! The package manifests of this machine as files (ADR 0036 SA1): the `package.toml` of every package that is in the checkout or was
//! installed from a repository, and `installed.toml`, which says which version was applied. It is what `manifests()` and `installed()` of
//! scripts/pkg.py read. Read only.

use super::config::Config;
use super::docker_state::TokenFile;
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
/// The state of the package index, under the state folder.
const INDEX_STATE_FILE: &str = "pkg-index-state";
/// The repositories that were added, under the state folder.
const ADDED_FILE: &str = "packages/repos.toml";
/// The default repositories, in the tree.
const NIX_LEVEL_FILE: &str = "capabilities/nix-api-level";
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
    /// The text of the `commands.tsv` beside it; None when there is none or it cannot be read.
    pub commands: Option<String>,
}

/// The two files that list the package repositories.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepositoryFiles {
    /// The text of `config/package-repos.toml` (the default repositories); None when it cannot be read.
    pub defaults: Option<String>,
    /// The text of `repos.toml` in the packages folder of the state folder (the ones that were added); None when it cannot be read.
    pub added: Option<String>,
}

/// The levels of this core that a release asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiLevels {
    /// The API level of the core (`scripts/lib/api-level`).
    pub core: u64,
    /// The Nix interface level (`capabilities/nix-api-level`); 1 when no file says.
    pub nix: u64,
}

/// One entry of the folder of the packages installed from a repository (`current/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledCopy {
    /// The name of the entry.
    pub name: String,
    /// Whether it is a folder (`os.path.isdir`, which follows a link).
    pub is_folder: bool,
    /// The text of its `package.toml`; None when it is not a folder, has none or it cannot be read as text.
    pub manifest: Option<String>,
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

    /// Read. The state of the package index as `pkg-refresh.sh` wrote it (`pkg-index-state`); None when there is no such file (nothing was
    /// fetched yet).
    ///
    /// # Errors
    /// `Refused` when the file is there and cannot be read, `Unparsable` when it is not UTF-8.
    fn index_state(&self) -> Result<Option<String>, SystemError>;

    /// Read. The files that list the repositories.
    ///
    /// # Errors
    /// None today.
    fn repositories(&self) -> Result<RepositoryFiles, SystemError>;

    /// Read. The API level of the core and the Nix interface level.
    ///
    /// # Errors
    /// `NotFound` when the file of the core level is not there, `Unparsable` when it holds no whole number (pkg.py stops there too).
    fn api_levels(&self) -> Result<ApiLevels, SystemError>;

    /// Read. What is in the folder of the packages installed from a repository, by name (`sorted(os.listdir())`); none when the folder is
    /// not there or cannot be listed.
    ///
    /// # Errors
    /// None today.
    fn copies(&self) -> Result<Vec<InstalledCopy>, SystemError>;

    /// Read. Whether the key file at `path` can be reached. It is looked at, never opened.
    fn key_file(&self, path: &str) -> TokenFile;

    /// Read. The text of the service record `services.d/<package>.toml`; None when there is none or it cannot be read.
    fn service_record(&self, package: &str) -> Option<String>;
}

/// The [`Packages`] of this machine.
#[derive(Debug)]
pub(crate) struct PackageFiles {
    folders: Vec<PathBuf>,
    current: PathBuf,
    installed: PathBuf,
    index_state: PathBuf,
    defaults: PathBuf,
    added: PathBuf,
    services: PathBuf,
    core_level_file: Option<PathBuf>,
    nix_level_files: Vec<PathBuf>,
}

impl PackageFiles {
    pub(crate) fn new(config: &Config) -> PackageFiles {
        let root = tree_root(config);
        let scripts = config.scripts_folder().map(PathBuf::from);
        let scripts_tree = scripts
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        let state = config.state_folder();
        let mut folders: Vec<PathBuf> = CHECKOUT_FOLDERS
            .iter()
            .map(|folder| root.join(folder))
            .collect();
        folders.push(state.join(INSTALLED_FOLDER));
        PackageFiles {
            folders,
            current: state.join(INSTALLED_FOLDER),
            installed: state.join(INSTALLED_FILE),
            index_state: state.join(INDEX_STATE_FILE),
            defaults: root.join(DEFAULTS_FILE),
            added: state.join(ADDED_FILE),
            services: config
                .filled("HS_SERVICES_DIR")
                .map_or_else(|| state.join("services.d"), PathBuf::from),
            core_level_file: scripts.map(|folder| folder.join("lib/api-level")),
            nix_level_files: [Some(root.clone()), scripts_tree]
                .into_iter()
                .flatten()
                .map(|tree| tree.join(NIX_LEVEL_FILE))
                .collect(),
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
                    commands: fs::read_to_string(folder.join(&name).join("commands.tsv")).ok(),
                });
            }
        }
        Ok(found)
    }

    fn key_file(&self, path: &str) -> TokenFile {
        let path = Path::new(path);
        if path.exists() {
            TokenFile::Present
        } else if fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink()) {
            TokenFile::Dangling
        } else {
            TokenFile::Absent
        }
    }

    fn service_record(&self, package: &str) -> Option<String> {
        fs::read_to_string(self.services.join([package, ".toml"].concat())).ok()
    }

    fn installed(&self) -> Result<Option<String>, SystemError> {
        Ok(fs::read_to_string(&self.installed).ok())
    }

    fn api_levels(&self) -> Result<ApiLevels, SystemError> {
        let whole = |path: &Path| -> Option<u64> {
            fs::read_to_string(path)
                .ok()?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        };
        let Some(file) = &self.core_level_file else {
            return Err(failure(
                Path::new("lib/api-level"),
                SystemErrorKind::NotFound,
            ));
        };
        let core = whole(file).ok_or_else(|| failure(file, SystemErrorKind::Unparsable))?;
        // `nix_api_level()`: the first file that holds a whole number, else 1
        let nix = self
            .nix_level_files
            .iter()
            .find_map(|path| whole(path))
            .unwrap_or(1);
        Ok(ApiLevels { core, nix })
    }

    fn copies(&self) -> Result<Vec<InstalledCopy>, SystemError> {
        let Ok(listing) = fs::read_dir(&self.current) else {
            return Ok(Vec::new());
        };
        let mut copies: Vec<InstalledCopy> = listing
            .filter_map(Result::ok)
            .map(|entry| {
                let path = entry.path();
                let is_folder = path.is_dir();
                InstalledCopy {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    is_folder,
                    manifest: is_folder
                        .then(|| fs::read_to_string(path.join("package.toml")).ok())
                        .flatten(),
                }
            })
            .collect();
        copies.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(copies)
    }

    fn index_state(&self) -> Result<Option<String>, SystemError> {
        if !self.index_state.is_file() {
            return Ok(None);
        }
        let bytes = fs::read(&self.index_state)
            .map_err(|_unreadable| failure(&self.index_state, SystemErrorKind::Refused))?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_not_utf8| failure(&self.index_state, SystemErrorKind::Unparsable))
    }

    fn repositories(&self) -> Result<RepositoryFiles, SystemError> {
        Ok(RepositoryFiles {
            defaults: fs::read_to_string(&self.defaults).ok(),
            added: fs::read_to_string(&self.added).ok(),
        })
    }
}
