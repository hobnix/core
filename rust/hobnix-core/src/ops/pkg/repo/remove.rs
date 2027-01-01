//! `pkg repo remove`: takes an added repository out. The packages installed from it stay, and get no updates.

use super::super::install::refused;
use super::super::repos;
use super::{check_confirm, tell_the_web};
use crate::Result;
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, FieldKind, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::Host;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// The operation `pkg repo remove`.
pub(crate) struct PkgRepoRemove;

/// The repository and its name typed again.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RemoveInput {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    confirm: Option<String>,
}

/// The address of the repository the plan was made for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RemoveFacts {
    url: String,
}

/// The address of the added repository of that name.
fn address_of(name: &str, host: &Host) -> Result<String> {
    let all = repos::all(host)?;
    let Some(found) = all.iter().find(|known| known.name == name) else {
        return Err(refused(
            Some("pkg.repo-unknown"),
            format!("There is no repository {name}."),
        ));
    };
    if found.default {
        return Err(refused(
            Some("pkg.repo-default"),
            format!("{name} is one of the default repositories: those stay."),
        ));
    }
    Ok(found.address.clone())
}

impl Change for PkgRepoRemove {
    type Input = RemoveInput;
    type Facts = RemoveFacts;
    const DECLARATION: Declaration = Declaration {
        name: "pkg repo remove",
        summary: "Remove a package repository that was added",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Job,
        danger: Danger::Destructive,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 300 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "Look at hs pkg repo list and remove it again when it is still there.",
        },
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "name",
            help: "the name of the repository",
            is_required: true,
            is_positional: true,
            kind: FieldKind::Text,
        },
        Field {
            name: "confirm",
            help: "the name of the repository again",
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
        Some(format!("pkg-repo-remove-{}", input.name))
    }

    fn plan(input: &RemoveInput, host: &Host) -> Result<Plan<RemoveFacts>> {
        let name = &input.name;
        let url = address_of(name, host)?;
        Ok(Plan {
            steps: vec![format!(
                "stop using {name} and delete its cache and its key"
            )],
            notes: vec![
                "Packages already installed from it stay as they are, but get no updates."
                    .to_string(),
            ],
            confirm: Some(name.clone()),
            facts: RemoveFacts { url },
        })
    }

    fn apply(input: &RemoveInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let name = input.name.as_str();
        address_of(name, host)?;
        check_confirm(name, input.confirm.as_deref())?;
        let mut rows = repos::added(host)?;
        rows.retain(|row| row.name != name);
        job.step("remove the repository", None)?;
        let store = host.package_store();
        store.write_repositories(&repos::added_text(&rows))?;
        store.forget_repository(name)?;
        tell_the_web(job, host)
    }
}
