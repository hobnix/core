//! `pkg secret set`: the value of a secret a package declares (`secret-set` of `scripts/pkg-change.sh`, `hs pkg secret set`). The
//! value reaches the job as a password of its unit and the script on its standard input, never as an argument or a word of the job.
//! Rules of names, kinds and the vault are those of lib/pkg-secret.sh.

#[cfg(test)]
mod tests;

use super::install::refused;
use super::remove::dependents::is_package_name;
use crate::Result;
use crate::locks::InstanceName;
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, CredentialName, Danger,
    Declaration, Field, FieldKind, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::{Host, SecretFacts, UnitName};
use serde::{Deserialize, Serialize};

/// The value of the secret.
pub const PACKAGE_SECRET: CredentialName = CredentialName("package-secret");

/// The operation `pkg secret set`.
pub(crate) struct PkgSecretSet;

/// Which secret of which package.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SecretInput {
    package: String,
    secret: String,
}

/// The kind the value is checked as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SecretPlanFacts {
    kind: String,
}

/// `^[a-z][a-z0-9_-]{0,40}$`.
fn is_secret_name(name: &str) -> bool {
    name.len() <= 41
        && name.starts_with(|first: char| first.is_ascii_lowercase())
        && name.chars().all(|letter| {
            letter.is_ascii_lowercase() || letter.is_ascii_digit() || matches!(letter, '-' | '_')
        })
}

/// The declared secret, when it can be set now.
fn checked(input: &SecretInput, host: &Host) -> Result<SecretFacts> {
    let (package, secret) = (input.package.as_str(), input.secret.as_str());
    if !is_package_name(package) {
        return Err(refused(
            Some("name.invalid"),
            "not a package name (lower case letters, digits and dashes)".to_string(),
        ));
    }
    if !is_secret_name(secret) {
        return Err(refused(
            Some("name.invalid"),
            "not a secret name".to_string(),
        ));
    }
    let Some(facts) = host.package_tools().secret_facts(package, secret)? else {
        return Err(refused(
            Some("pkg.secret-unknown"),
            format!("The package {package} declares no secret {secret}."),
        ));
    };
    if facts.vault == "closed" {
        return Err(refused(
            Some("vault.locked"),
            "The vault is closed: unlock it first.".to_string(),
        ));
    }
    Ok(facts)
}

/// A service of the package that runs gets the new value at its start (`pkg_restart` of pkg.sh).
fn restart(package: &str, host: &Host) -> Result<()> {
    // a name that is no plain word is no unit of a package
    let Ok(plain) = InstanceName::try_from(package.to_string()) else {
        return Ok(());
    };
    let unit = UnitName::for_package_service(&plain);
    if host.systemd().is_unit_active(unit.as_str()) {
        host.systemd().restart_unit(&unit)?;
    }
    Ok(())
}

impl Change for PkgSecretSet {
    type Input = SecretInput;
    type Facts = SecretPlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "pkg secret set",
        summary: "Set a secret a package declares",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Job,
        danger: Danger::Normal,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 120 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "Look at hs pkg secret list and set it again when it is missing.",
        },
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "package",
            help: "the package",
            is_required: true,
            is_positional: true,
            kind: FieldKind::Text,
        },
        Field {
            name: "secret",
            help: "the name of the secret",
            is_required: true,
            is_positional: true,
            kind: FieldKind::Text,
        },
    ];
    const CREDENTIALS: &'static [CredentialName] = &[PACKAGE_SECRET];

    fn targets(_input: &SecretInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Packages,
            access: Access::Changes,
        }]
    }

    fn row_key(input: &SecretInput) -> Option<String> {
        Some(format!("pkg-secret-{}-{}", input.package, input.secret))
    }

    fn plan(input: &SecretInput, host: &Host) -> Result<Plan<SecretPlanFacts>> {
        let facts = checked(input, host)?;
        let package = &input.package;
        let what = if facts.kind == "line" {
            "one line"
        } else {
            "text"
        };
        let mut notes = Vec::new();
        if facts.is_set {
            notes.push(
                "A value is set already: it is replaced and cannot be read back.".to_string(),
            );
        }
        if facts.vault == "none" {
            notes.push(
                "There is no vault: the value is a root-only file on the system disk, not encrypted."
                    .to_string(),
            );
        }
        notes.push("A service of the package that runs is restarted.".to_string());
        Ok(Plan {
            steps: vec![format!("store the value ({what}) for {package}")],
            notes,
            confirm: None,
            facts: SecretPlanFacts { kind: facts.kind },
        })
    }

    fn apply(input: &SecretInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        checked(input, host)?;
        let value = job.credential(PACKAGE_SECRET)?;
        job.step("store the value", None)?;
        let tools = host.package_tools();
        if let Some(reason) = tools.set_secret(&input.package, &input.secret, &value)? {
            return Err(refused(Some("pkg.action-failed"), reason));
        }
        if let Err(error) = restart(&input.package, host) {
            job.step(&format!("restart its service by hand: {error}"), None)?;
        }
        Ok(())
    }
}
