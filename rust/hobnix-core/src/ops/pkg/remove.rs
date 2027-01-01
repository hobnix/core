//! `pkg remove`: forgets a package installed from a repository (`remove` of `scripts/pkg.sh` and `remove_package` of
//! `scripts/pkg_repo.py`). It stays when the server refers to it by name, when it is switched on, when another package that is on needs
//! it or when the closed vault holds its secrets. Containers and data it made stay.

pub(super) mod dependents;
#[cfg(test)]
mod tests;

use super::install::refused;
use super::repos;
use crate::locks::InstanceName;
use crate::ops::parts::list::is_on;
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, FieldKind, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::{CatalogRepository, Host, KeptSecret, UnitName, Verdict};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use toml::Table;

const CHANGED_TOPIC: &str = "event:pkg.changed";

/// The operation `pkg remove`.
pub(crate) struct PkgRemove;

/// The package and its name typed again.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RemoveInput {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    confirm: Option<String>,
}

/// What the plan showed: the copy and what is deleted with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RemoveFacts {
    version: String,
    secrets: Vec<String>,
}

fn kept(reason: String) -> Error {
    refused(Some("pkg.remove-refused"), reason)
}

/// Whether the project's own repository says that other parts of the server refer to the package by name: its index marks it, or the
/// list of repositories names it.
fn is_core(name: &str, host: &Host) -> Result<bool> {
    let listed = host
        .packages()
        .repositories()?
        .defaults
        .and_then(|text| text.parse::<Table>().ok());
    let is_named = listed
        .as_ref()
        .and_then(|table| table.get("repo")?.as_array())
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("core")?.as_array())
        .flatten()
        .any(|word| word.as_str() == Some(name));
    if is_named {
        return Ok(true);
    }
    let home = host.package_store().installed_from(name)?;
    for repository in repos::all(host)? {
        if home.as_ref() != Some(&repository.name) {
            continue;
        }
        let described = CatalogRepository {
            name: repository.name,
            index: repository.index,
            unsigned: repository.unsigned,
            default: repository.default,
        };
        if let Verdict::Accepted(offers) = host.package_catalog().listed(&described)? {
            return Ok(offers.iter().any(|offer| {
                offer.package == name
                    && offer.entry.get("core").and_then(Value::as_bool) == Some(true)
            }));
        }
    }
    Ok(false)
}

/// Every rule that keeps a package, then what the removal would delete.
fn removable(name: &str, host: &Host) -> Result<RemoveFacts> {
    let manifest = Some(name)
        .filter(|name| dependents::is_package_name(name))
        .map(|name| host.package_store().installed_manifest(name))
        .transpose()?
        .flatten();
    let Some(manifest) = manifest else {
        return Err(refused(
            Some("pkg.not-installed"),
            format!("{name} was not installed from a repository."),
        ));
    };
    let manifest: Table = manifest.parse().unwrap_or_default();
    let text = |key: &str| manifest.get(key).and_then(toml::Value::as_str);
    if is_core(name, host)? {
        return Err(refused(
            Some("pkg.core"),
            format!(
                "{name} is a core package: other parts of the server refer to it by name, so it stays."
            ),
        ));
    }
    if text("kind") != Some("recipe") && is_on(name, host)? {
        return Err(kept(format!(
            "'{name}' is switched on: switch it off first (hs ext disable {name})."
        )));
    }
    let needing = dependents::of(name, host)?;
    if !needing.is_empty() {
        return Err(kept(format!(
            "'{name}' cannot be removed: {} needs it.",
            needing.join(" ")
        )));
    }
    let secrets: Vec<KeptSecret> = host.package_tools().secrets(name)?;
    if secrets.iter().any(|secret| secret.is_locked) {
        return Err(kept(format!(
            "'{name}' has secrets in the closed vault: they cannot be removed now (hs unlock)."
        )));
    }
    Ok(RemoveFacts {
        version: text("version").unwrap_or_default().to_string(),
        secrets: secrets.into_iter().map(|secret| secret.name).collect(),
    })
}

/// The services that used an integration the package offered, asked while its manifest is still there.
fn services_to_restart(name: &str, host: &Host) -> Result<Vec<String>> {
    let current = host.package_store().current_folder();
    let mut services = host
        .scripts()
        .package_services(&current.display().to_string(), name)?;
    services.retain(|service| service != name);
    Ok(services)
}

fn restart(services: Vec<String>, host: &Host) -> Result<()> {
    for service in services {
        // a name that is no plain word is no unit of a package
        let Ok(plain) = InstanceName::try_from(service) else {
            continue;
        };
        let unit = UnitName::for_package_service(&plain);
        if host.systemd().is_unit_active(unit.as_str()) {
            host.systemd().restart_unit(&unit)?;
        }
    }
    Ok(())
}

impl Change for PkgRemove {
    type Input = RemoveInput;
    type Facts = RemoveFacts;
    const DECLARATION: Declaration = Declaration {
        name: "pkg remove",
        summary: "Remove a package that was installed from a repository",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Job,
        danger: Danger::Destructive,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 600 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "Look at hs pkg list and hs pkg remove <name> again when the package is still there.",
        },
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "name",
            help: "the name of the package",
            is_required: true,
            is_positional: true,
            kind: FieldKind::Text,
        },
        Field {
            name: "confirm",
            help: "the name of the package again",
            is_required: false,
            is_positional: false,
            kind: FieldKind::Text,
        },
    ];

    fn targets(_input: &RemoveInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Packages,
            access: Access::Changes,
        }]
    }

    fn row_key(input: &RemoveInput) -> Option<String> {
        Some(format!("pkg-remove-{}", input.name))
    }

    fn plan(input: &RemoveInput, host: &Host) -> Result<Plan<RemoveFacts>> {
        let name = &input.name;
        let facts = removable(name, host)?;
        let mut notes = vec![
            "A container or data made by the recipe stays; hs pkg install brings the package back."
                .to_string(),
        ];
        if !facts.secrets.is_empty() {
            notes.push(format!(
                "Its secrets are deleted with it: {}",
                facts.secrets.join(" ")
            ));
        }
        Ok(Plan {
            steps: vec![format!(
                "forget the installed copy of {name} (version {})",
                facts.version
            )],
            notes,
            confirm: Some(name.clone()),
            facts,
        })
    }

    fn apply(input: &RemoveInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let name = input.name.as_str();
        removable(name, host)?;
        if input.confirm.as_deref() != Some(name) {
            return Err(refused(
                Some("confirm.missing"),
                format!("type the name ({name}) to confirm"),
            ));
        }
        let tools = host.package_tools();
        job.step("remove the package", None)?;
        // the keys of its options stay known as unused ones; written while the folder is there
        let mut warnings = Vec::new();
        if let Err(error) = tools.retire_options(name) {
            warnings.push(format!(
                "the options of this package were not remembered: {error}"
            ));
        }
        let services = services_to_restart(name, host)?;
        tools.unvendor(name)?;
        let store = host.package_store();
        store.remove_package(name)?;
        tools.drop_secrets(name)?;
        store.forget_marks(name)?;
        match tools.refresh_options() {
            Ok(clashes) => warnings.extend(clashes),
            Err(error) => warnings.push(format!(
                "the generated capability list was not refreshed: {error}"
            )),
        }
        if let Err(error) = restart(services, host) {
            warnings.push(format!("restart its service by hand: {error}"));
        }
        if let Err(error) = host.scripts().refresh_topics(&[CHANGED_TOPIC.to_string()]) {
            warnings.push(format!("the web interface was not told: {error}"));
        }
        if !warnings.is_empty() {
            job.step(&warnings.join("\n"), None)?;
        }
        Ok(())
    }
}
