//! `pkg update`: the newer release of a package of a repository with a signed index (`update` of `scripts/pkg_repo.py`). What it
//! would bring and the changes of its files come from the script, the one place of those rules; the copy is staged, checked and put
//! in place as an install does it. New permissions need the name of the package typed.

use super::{Release, ReleaseFacts, follow_up, refused, release, stage_and_check};
use crate::Result;
use crate::ops::{
    Access, AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration,
    Field, FieldKind, JobContext, Plan, Resource, Role, RunMode, Target, TimeRule,
};
use crate::system::{Host, PackageRecord, UpdateFacts};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// The lines of the changes that a plan keeps; a plan is stored with its job.
const SHOWN_LINES: usize = 400;

/// The operation `pkg update`.
pub(crate) struct PkgUpdate;

/// Which package, and its name again when the release asks for new permissions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateInput {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    confirm: Option<String>,
}

/// What the plan was made from; anything else by the start is a changed plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct UpdatePlanFacts {
    release: ReleaseFacts,
    /// One word of the script for the release, the installed copy and the new permissions.
    seen: String,
    permissions: Vec<String>,
}

/// The newer release, when this operation can put it in place.
fn newer(name: &str, host: &Host) -> Result<(Release, UpdatePlanFacts)> {
    let (tag, seen, permissions) = match host.scripts().update_facts(name)? {
        UpdateFacts::Newer {
            tag,
            seen,
            permissions,
        } => (tag, seen, permissions),
        UpdateFacts::Current => {
            return Err(refused(
                Some("pkg.up-to-date"),
                format!("{name} is up to date."),
            ));
        }
        UpdateFacts::Refused { reason, code } => return Err(refused(code.as_deref(), reason)),
    };
    let home = host.package_store().installed_from(name)?;
    let release = release(name, home.as_deref(), "update", false, host)?;
    if release.facts.tag != tag {
        return Err(refused(
            Some("plan.changed"),
            format!("{name}: the release changed while it was read: read the plan again"),
        ));
    }
    let facts = UpdatePlanFacts {
        release: release.facts.clone(),
        seen,
        permissions,
    };
    Ok((release, facts))
}

/// The name a person typed, against the permissions that ask for it.
fn check_confirm(input: &UpdateInput, permissions: &[String], is_needed: bool) -> Result<()> {
    let name = input.name.as_str();
    let is_wrong = match input.confirm.as_deref() {
        Some(typed) => typed != name,
        None => is_needed,
    };
    if permissions.is_empty() || !is_wrong {
        return Ok(());
    }
    Err(refused(
        Some("confirm.missing"),
        format!("{name} asks for new permissions: type the name ({name}) to accept them"),
    ))
}

impl Change for PkgUpdate {
    type Input = UpdateInput;
    type Facts = UpdatePlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "pkg update",
        summary: "Update a package from a repository with a signed index",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Job,
        danger: Danger::Normal,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 900 },
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "Look at hs pkg list: the package may be updated, or the copy in previous/ is the one before.",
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
            help: "the name of the package again, when the release asks for new permissions",
            is_required: false,
            is_positional: false,
            kind: FieldKind::Text,
        },
    ];

    fn targets(_input: &UpdateInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Packages,
            access: Access::Changes,
        }]
    }

    fn row_key(input: &UpdateInput) -> Option<String> {
        Some(format!("pkg-update-{}", input.name))
    }

    fn plan(input: &UpdateInput, host: &Host) -> Result<Plan<UpdatePlanFacts>> {
        let name = input.name.as_str();
        let (_release, facts) = newer(name, host)?;
        check_confirm(input, &facts.permissions, false)?;
        let changes = host
            .scripts()
            .update_changes(name, &facts.release.tag, &facts.seen)?;
        let mut notes: Vec<String> = changes.lines().map(str::to_string).collect();
        if notes.len() > SHOWN_LINES {
            let hidden = notes.len() - SHOWN_LINES;
            notes.truncate(SHOWN_LINES);
            notes.push(format!(
                "{hidden} more lines are not shown: hs pkg update {name} shows all of them."
            ));
        }
        let step = format!(
            "update {name} to {} from {} ({})",
            facts.release.version, facts.release.repository, facts.release.tag
        );
        Ok(Plan {
            steps: vec![step],
            notes,
            confirm: (!facts.permissions.is_empty()).then(|| name.to_string()),
            facts,
        })
    }

    fn apply(input: &UpdateInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let name = input.name.as_str();
        job.step("check and stage the release", None)?;
        let (release, facts) = newer(name, host)?;
        check_confirm(input, &facts.permissions, true)?;
        let accepted = facts.permissions.join(",");
        if let Err(error) = stage_and_check(name, &release, Some(&accepted), host) {
            // the refusal is the answer; a copy that cannot be removed is removed by the next install or update
            let _left = host.package_store().clear_staging(name);
            return Err(error);
        }
        job.step("install it", None)?;
        let record = PackageRecord {
            version: facts.release.version,
            repository: facts.release.repository,
            commit: facts.release.commit,
            tag: facts.release.tag,
        };
        let is_changed = host.package_store().put_in_place(name, &record)?;
        follow_up(&release, is_changed, job, host)
    }
}
