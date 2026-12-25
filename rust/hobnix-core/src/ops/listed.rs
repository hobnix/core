//! The one list of ADR 0045 O4: the operations of the core ([`all`](super::all)) and those of the packages that are on. A package
//! declares them as `[[operation]]` in its `package.toml` (O1); its `sys` rows of `commands.tsv` are read into the list with the origin
//! `legacy` (O10). The list is a snapshot, read again by each call. Nothing runs a package entry yet.

use super::parts::capability_is_on as is_on;
use super::{Declaration, Role, all};
use crate::Result;
use crate::system::{Host, PackageFile};
use serde::Deserialize;
use std::collections::BTreeSet;

/// Whether an operation looks or changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListedKind {
    /// It only looks.
    Read,
    /// It changes something.
    Change,
}

/// Where an entry of the list comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListedOrigin {
    /// An operation of the core.
    Core,
    /// An `[[operation]]` of a package.
    Package {
        /// The name of the package.
        package: String,
        /// Its version.
        version: String,
    },
    /// A `sys` row of a package (O10: until 0.16).
    Legacy {
        /// The name of the package.
        package: String,
        /// Its version.
        version: String,
    },
}

/// One entry of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    /// The stable name (O2).
    pub name: String,
    /// One English line.
    pub summary: String,
    /// One German line, when the package brings one.
    pub summary_de: Option<String>,
    /// Read or change.
    pub kind: ListedKind,
    /// The least role a person needs.
    pub role: Role,
    /// Where it comes from.
    pub origin: ListedOrigin,
    /// The declaration of a package, for the job path (O9); None for the core and for a `sys` row.
    pub declared: Option<PackageOperation>,
    /// The folder of the package, where `run` names a file; None without `declared`.
    pub folder: Option<String>,
}

/// One `[[operation]]` as written. A key that is not named here refuses it (O1); the rules between the keys are checked at install by
/// `scripts/lib/pkg_operations.py`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageOperation {
    /// The stable name.
    pub name: String,
    /// One English line.
    pub summary: String,
    /// One German line.
    pub summary_de: Option<String>,
    /// Read or change.
    pub kind: ListedKind,
    /// `viewer`, `app-manager` or `admin`; none means `admin`.
    pub role: Option<String>,
    /// The ways by which it can be asked for.
    pub callers: Vec<String>,
    /// The program of the package.
    pub run: String,
    /// The fields of the input.
    #[serde(default)]
    pub input: Vec<PackageInput>,
    /// The resources; none can be named yet (O8).
    #[serde(default)]
    pub targets: Vec<String>,
    /// Whether the program runs confined with the permissions of the package (ADR 0014).
    #[serde(default)]
    pub confine: bool,
    /// `normal` or `destructive`.
    pub danger: Option<String>,
    /// `now`, `at-safe-point` or `never`.
    pub cancel: Option<String>,
    /// Whether a job that ends well sends a push.
    pub push_on_success: Option<bool>,
    /// `{ limit = s }` or `{ longest_quiet = s }`.
    pub time_rule: Option<toml::Value>,
    /// `"safe-to-repeat"` or `{ inspect_first = "..." }`.
    pub after_interrupt: Option<toml::Value>,
    /// The plan of a change.
    pub plan: Option<PackagePlan>,
}

/// One `[[operation.input]]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageInput {
    /// The name of the field.
    pub name: String,
    /// The kind of value.
    #[serde(rename = "type")]
    pub kind: String,
    /// One English line about it.
    pub help: String,
    /// Whether a call without it is refused.
    #[serde(default)]
    pub required: bool,
    /// Whether the command line takes it by its place.
    #[serde(default)]
    pub positional: bool,
    /// The values of an `enum`.
    #[serde(default)]
    pub values: Vec<String>,
}

/// `[operation.plan]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackagePlan {
    /// The program that prints the plan.
    pub run: String,
    /// `input.<field>` or `none`.
    pub confirm: String,
}

/// What of a `package.toml` the list reads.
#[derive(Deserialize)]
struct Manifest {
    name: String,
    version: String,
    #[serde(default)]
    operation: Vec<PackageOperation>,
}

fn role_of(word: Option<&str>) -> Role {
    match word {
        Some("viewer") => Role::Viewer,
        Some("app-manager") => Role::AppManager,
        // ADR 0012: none means admin, and so does a word that is not known
        _ => Role::Admin,
    }
}

fn core_entry(declaration: &Declaration, is_change: bool) -> Listed {
    Listed {
        name: declaration.name.to_string(),
        summary: declaration.summary.to_string(),
        summary_de: None,
        kind: if is_change {
            ListedKind::Change
        } else {
            ListedKind::Read
        },
        role: declaration.role,
        origin: ListedOrigin::Core,
        declared: None,
        folder: None,
    }
}

/// The entries of the `sys` rows of a `commands.tsv`: `sys [ext <package>] <words>`; a `plan` and `start` pair is one change. The role
/// is `admin`: the row states none.
fn legacy_entries(package: &str, version: &str, commands: &str) -> Vec<Listed> {
    let mut entries: Vec<Listed> = Vec::new();
    for line in commands.lines() {
        let columns: Vec<&str> = line.split('\t').collect();
        let [kind, path, _, _, help, rest @ ..] = columns.as_slice() else {
            continue;
        };
        if *kind != "sys" {
            continue;
        }
        let mut words: Vec<&str> = path.split(' ').skip(1).collect();
        if words.first() == Some(&"ext") && words.get(1) == Some(&package) {
            words.drain(..2);
        }
        let paired = matches!(words.last(), Some(&("plan" | "start")));
        if paired {
            words.pop();
        }
        let changes = rest
            .get(1)
            .is_some_and(|flags| flags.split(',').any(|flag| flag == "changes"));
        let mut name = package.to_string();
        for word in words {
            name.push(' ');
            name.push_str(word);
        }
        if entries.iter().any(|entry| entry.name == name) {
            continue;
        }
        entries.push(Listed {
            name,
            summary: (*help).to_string(),
            summary_de: None,
            kind: if paired || changes {
                ListedKind::Change
            } else {
                ListedKind::Read
            },
            role: Role::Admin,
            origin: ListedOrigin::Legacy {
                package: package.to_string(),
                version: version.to_string(),
            },
            declared: None,
            folder: None,
        });
    }
    entries
}

/// The entries of one package: its declared operations, then the `sys` rows whose name none of them has. A manifest that is not valid
/// gives none.
fn package_entries(file: &PackageFile, manifest: Manifest) -> Vec<Listed> {
    let Manifest {
        name: package,
        version,
        operation,
    } = manifest;
    let prefix = format!("{package} ");
    let folder = file
        .path
        .rsplit_once('/')
        .map(|(folder, _)| folder.to_string());
    let mut entries: Vec<Listed> = operation
        .into_iter()
        .filter(|declared| declared.name.starts_with(&prefix))
        .map(|declared| Listed {
            name: declared.name.clone(),
            summary: declared.summary.clone(),
            summary_de: declared.summary_de.clone(),
            kind: declared.kind,
            role: role_of(declared.role.as_deref()),
            origin: ListedOrigin::Package {
                package: package.clone(),
                version: version.clone(),
            },
            declared: Some(declared),
            folder: folder.clone(),
        })
        .collect();
    let commands = file.commands.as_deref().unwrap_or_default();
    for entry in legacy_entries(&package, &version, commands) {
        if !entries.iter().any(|other| other.name == entry.name) {
            entries.push(entry);
        }
    }
    entries
}

/// The packages `hs recipe` has applied (`installed.toml`): a recipe is on from then on.
fn applied(text: Option<&str>) -> BTreeSet<String> {
    text.and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|mut table| match table.remove("package") {
            Some(toml::Value::Table(packages)) => Some(packages.into_iter().map(|(name, _)| name)),
            _ => None,
        })
        .map(Iterator::collect)
        .unwrap_or_default()
}

/// Every operation: those of the core, then those of the packages that are on. Of two packages of one name the first one found counts.
///
/// # Errors
///
/// What reading the package folders or the capability files reports.
pub fn list(host: &Host) -> Result<Vec<Listed>> {
    let mut entries: Vec<Listed> = all()
        .iter()
        .map(|operation| core_entry(operation.declaration(), operation.change().is_some()))
        .collect();
    let applied = applied(host.packages().installed()?.as_deref());
    let mut seen = BTreeSet::new();
    for file in host.packages().manifests()? {
        // one broken manifest must not empty the list: the package adds nothing, `hs pkg validate` says why
        let Ok(manifest) = toml::from_str::<Manifest>(&file.text) else {
            continue;
        };
        let name = manifest.name.clone();
        if (!applied.contains(&name) && !is_on(&name, host)?) || !seen.insert(name) {
            continue;
        }
        entries.extend(package_entries(&file, manifest));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests;
