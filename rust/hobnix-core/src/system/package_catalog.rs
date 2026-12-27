//! What the package repositories offer, read from what the last fetch left on this machine (ADR 0036 SA1): `catalog()` of
//! `scripts/pkg_repo.py`. A repository with an index is read from its kept, signed index, and the signature is checked again on every read; one
//! without is read from its newest release tag whose signature verifies. Nothing unverified is ever returned: a repository that does not
//! verify is `Refused` with the reason, and the caller leaves it out.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::packages::tree_root;
use super::program::Program;
use serde_json::Value;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

pub use history::{first_published, older_versions};

mod history;
mod tags;
mod validate;
mod verify;

#[cfg(test)]
mod tests;

/// The default time limit of one `git` call (`GIT_TIMEOUT` of `pkg_repo.py`).
const GIT_LIMIT: Duration = Duration::from_mins(3);

/// A repository as the catalog needs to know it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogRepository {
    /// Its name.
    pub name: String,
    /// Whether it has an `index` (read from the signed index, not from release tags).
    pub index: bool,
    /// Whether it was added with `--unsigned`.
    pub unsigned: bool,
    /// Whether it is one of the default repositories.
    pub default: bool,
}

/// One package a repository offers, as its index entry says.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    /// The name of the package.
    pub package: String,
    /// The entry (the fields of the index; for a repository of tags, the table of `index.toml`).
    pub entry: Value,
    /// Why it is not offered although the index lists it (its commit could not be fetched); None for an offer.
    pub unavailable: Option<String>,
    /// The release tag of a repository without an index that the catalog verified; None for an index package.
    pub tag: Option<String>,
}

/// A step that may end in a refusal, which says why and leaves the repository out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict<Found> {
    /// Verified.
    Accepted(Found),
    /// Not verified or not there, with the reason.
    Refused(String),
}

/// What one repository offers.
pub type Catalogued = Verdict<Vec<Offer>>;

/// The offers of the repositories.
pub trait PackageCatalog: fmt::Debug + Send + Sync {
    /// Read. What the repository lists, verified, with the packages whose commit could not be fetched marked (`catalog(True)` of
    /// `pkg_repo.py`): for what must know an installed copy, never for an offer. A repository that cannot be verified is `Refused`, never
    /// read without its check.
    ///
    /// # Errors
    /// `NotFound` when `ssh-keygen` or `git` is needed and missing, `TimedOut` or `Exited` when one of them does not finish.
    fn listed(&self, repository: &CatalogRepository) -> Result<Catalogued, SystemError>;

    /// Read. What the repository offers: [`listed`](Self::listed) without the packages that cannot be had.
    ///
    /// # Errors
    /// The errors of [`listed`](Self::listed).
    fn offers(&self, repository: &CatalogRepository) -> Result<Catalogued, SystemError> {
        Ok(match self.listed(repository)? {
            Verdict::Accepted(listed) => Verdict::Accepted(
                listed
                    .into_iter()
                    .filter(|offer| offer.unavailable.is_none())
                    .collect(),
            ),
            refused @ Verdict::Refused(_) => refused,
        })
    }
}

/// The [`PackageCatalog`] of this machine.
#[derive(Debug)]
pub(crate) struct CatalogFiles {
    root: PathBuf,
    state: PathBuf,
    pub(super) ssh_keygen: Option<Program>,
    pub(super) git: Option<Program>,
    pub(super) search_path: OsString,
    pub(super) home: Option<OsString>,
    pub(super) git_limit: Duration,
    pub(super) beta_allowed: bool,
}

impl CatalogFiles {
    pub(crate) fn new(config: &Config) -> CatalogFiles {
        let beta_allowed = fs::read_to_string(config.settings_folder().join("updateChannel"))
            .is_ok_and(|text| matches!(text.trim(), "beta" | "edge"));
        let git_limit = config
            .text("HS_PKG_GIT_TIMEOUT")
            .and_then(|text| text.trim().parse::<f64>().ok())
            .filter(|seconds| seconds.is_finite() && *seconds > 0.0)
            .map_or(GIT_LIMIT, Duration::from_secs_f64);
        CatalogFiles {
            root: tree_root(config),
            state: config.state_folder().join("packages"),
            ssh_keygen: config.program("ssh-keygen"),
            git: config.program("git"),
            search_path: config.search_path().to_os_string(),
            home: config.text("HOME").map(OsString::from),
            git_limit,
            beta_allowed,
        }
    }

    /// The file of the allowed signers: none for an unsigned repository, the trusted key of a default one, the key kept for an added one.
    fn signers(&self, repository: &CatalogRepository) -> Option<PathBuf> {
        if repository.unsigned {
            return None;
        }
        Some(if repository.default {
            self.root
                .join("config/trusted-keys")
                .join(format!("{}.allowed_signers", repository.name))
        } else {
            self.state
                .join("keys")
                .join(format!("{}.signers", repository.name))
        })
    }

    /// The folder with the accepted index and its signature; after a crash in the swap the kept old pair.
    fn live_folder(&self, name: &str) -> PathBuf {
        let folder = self.state.join("index").join(name);
        let (live, old) = (folder.join("live"), folder.join(".old"));
        if live.is_dir() || !old.is_dir() {
            live
        } else {
            old
        }
    }

    fn index_offers(&self, repository: &CatalogRepository) -> Result<Catalogued, SystemError> {
        let name = &repository.name;
        let path = self.live_folder(name).join("index.json");
        if !path.is_file() {
            return Ok(Verdict::Refused(format!(
                "{name}: no index yet (hs pkg fetch)"
            )));
        }
        let Some(signers) = self.signers(repository).filter(|file| file.is_file()) else {
            return Ok(Verdict::Refused(format!(
                "{name}: no trusted key; the index cannot be verified"
            )));
        };
        let Ok(text) = fs::read_to_string(&path) else {
            return Ok(Verdict::Refused(format!(
                "{name}: the index cannot be read"
            )));
        };
        if let Verdict::Refused(reason) = verify::signature(self, &path, &text, &signers)? {
            return Ok(Verdict::Refused(format!(
                "{name}: the index is refused: {reason}"
            )));
        }
        let Ok(document) = serde_json::from_str::<Value>(&text) else {
            return Ok(Verdict::Refused(format!(
                "{name}: the index is refused: it is no JSON"
            )));
        };
        let bad = validate::problems(&document);
        if !bad.is_empty() {
            let first: Vec<&str> = bad.iter().take(3).map(String::as_str).collect();
            return Ok(Verdict::Refused(format!(
                "{name}: the index is refused: {}",
                first.join("; ")
            )));
        }
        if document.get("repo").and_then(Value::as_str) != Some(name) {
            return Ok(Verdict::Refused(format!(
                "{name}: the index is refused: it is the index of another repository"
            )));
        }
        let unfetchable = self.unfetchable(name);
        let packages = document.get("packages").and_then(Value::as_object);
        let offers = packages
            .into_iter()
            .flatten()
            .map(|(package, entry)| Offer {
                package: package.clone(),
                entry: entry.clone(),
                unavailable: unavailable_reason(&unfetchable, package, entry),
                tag: None,
            })
            .collect();
        Ok(Verdict::Accepted(offers))
    }

    /// `{package: [commit, reason]}` of the packages whose pinned commit the last fetch could not get.
    fn unfetchable(&self, name: &str) -> Value {
        let file = self.state.join("index").join(name).join("unfetchable.json");
        fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .filter(Value::is_object)
            .unwrap_or(Value::Null)
    }

    fn tag_offers(&self, repository: &CatalogRepository) -> Result<Catalogued, SystemError> {
        let clone = self.state.join("repos").join(&repository.name);
        let signers = self.signers(repository);
        let tag = match tags::verified(self, &clone, &repository.name, signers.as_deref())? {
            Verdict::Accepted(tag) => tag,
            Verdict::Refused(reason) => return Ok(Verdict::Refused(reason)),
        };
        let name = &repository.name;
        let Some(text) = tags::index_text(self, &clone, &tag)? else {
            return Ok(Verdict::Refused(format!(
                "{name}: index.toml cannot be read at {tag}"
            )));
        };
        let Ok(table) = text.parse::<toml::Table>() else {
            return Ok(Verdict::Refused(format!("{name}: index.toml is not valid")));
        };
        let offers = table
            .get("package")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
            .filter_map(|(package, entry)| {
                Some(Offer {
                    package: package.clone(),
                    entry: serde_json::to_value(entry).ok()?,
                    unavailable: None,
                    tag: Some(tag.clone()),
                })
            })
            .collect();
        Ok(Verdict::Accepted(offers))
    }
}

/// Why this entry cannot be had when the last fetch could not get the commit it pins (`bad[n][0] == e["commit"]`).
fn unavailable_reason(unfetchable: &Value, package: &str, entry: &Value) -> Option<String> {
    let row = unfetchable.get(package)?;
    let pinned = row.get(0);
    if pinned.is_none() || pinned != entry.get("commit") {
        return None;
    }
    let why = match row.get(1) {
        Some(Value::String(text)) => text.clone(),
        other => other.map_or_else(|| "None".to_string(), Value::to_string),
    };
    Some(format!("its commit could not be fetched: {why}"))
}

pub(super) fn failure(kind: SystemErrorKind, object: &str) -> SystemError {
    SystemError::new(SystemName::Packages, "read", object.to_string(), kind)
}

impl PackageCatalog for CatalogFiles {
    fn listed(&self, repository: &CatalogRepository) -> Result<Catalogued, SystemError> {
        if repository.index {
            self.index_offers(repository)
        } else {
            self.tag_offers(repository)
        }
    }
}
