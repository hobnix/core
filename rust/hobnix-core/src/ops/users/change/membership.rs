//! `users membership`: puts users into groups and takes them out, as the `membership` action of scripts/user-change.sh does.

use super::{PlanFacts, USERS_CHANGE, has_name, is_local, names, refused};
use crate::locks::InstanceName;
use crate::ops::users::ldif::Want;
use crate::ops::{
    Caller, Change, ChangeDeclaration, Declaration, Field, FieldKind, JobContext, Plan, Role,
    Target,
};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The operation `users membership`.
pub(crate) struct UsersMembership;

/// Whose groups change (for the heading) and each change as `<user>:<group>=add|remove`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MembershipInput {
    /// The user or group that is being edited.
    pub(crate) name: String,
    /// One membership each, applied in this order.
    pub(crate) changes: Vec<String>,
}

/// One change, split as the script splits it: the user before the first `:`, the mode after the last `=`, the group between.
struct Change1<'a> {
    user: &'a str,
    group: &'a str,
    is_add: bool,
}

/// `^[^:=]+:[^=]+=(add|remove)$`.
fn parse(text: &str) -> Option<Change1<'_>> {
    let (user, rest) = text.split_once(':')?;
    let (group, mode) = rest.rsplit_once('=')?;
    let is_add = match mode {
        "add" => true,
        "remove" => false,
        _ => return None,
    };
    let fits = !user.is_empty() && !user.contains('=') && !group.is_empty() && !group.contains('=');
    fits.then_some(Change1 {
        user,
        group,
        is_add,
    })
}

const NOTE: &str = "The file server forgets its cached groups afterwards; open connections keep their old rights until they are closed.";

/// The checks of the script, one reading of the domain for all changes, in the order of the changes: the first that fails refuses.
fn check(changes: &[Change1<'_>], raw: &[String], host: &Host) -> Result<()> {
    let users = names(host, Want::Users);
    let groups = names(host, Want::Groups);
    let is_domain = !is_local(host)?;
    for (change, text) in changes.iter().zip(raw) {
        let _ = text;
        if !has_name(&users, change.user) {
            return Err(refused(format!("No user called '{}'.", change.user)));
        }
        if !has_name(&groups, change.group) {
            return Err(refused(format!("No group called '{}'.", change.group)));
        }
        if is_domain && change.group.eq_ignore_ascii_case("domain users") {
            return Err(refused(
                "Every user is in Domain Users; that can't be changed here.",
            ));
        }
        if is_domain
            && !change.is_add
            && change.user.eq_ignore_ascii_case("administrator")
            && change.group.eq_ignore_ascii_case("domain admins")
        {
            return Err(refused("Administrator must stay in Domain Admins."));
        }
    }
    Ok(())
}

fn parsed(raw: &[String]) -> Result<Vec<Change1<'_>>> {
    raw.iter()
        .map(|text| {
            parse(text)
                .ok_or_else(|| refused(format!("expected <user>:<group>=add|remove, got '{text}'")))
        })
        .collect()
}

impl Change for UsersMembership {
    type Input = MembershipInput;
    type Facts = PlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "users membership",
        summary: "Put users into groups and take them out",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = USERS_CHANGE;
    const FIELDS: &'static [Field] = &[
        Field {
            name: "name",
            kind: FieldKind::Text,
            help: "The user or group that is being edited",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "changes",
            kind: FieldKind::TextList,
            help: "Each change as <user>:<group>=add|remove",
            is_required: true,
            is_positional: false,
        },
    ];

    fn targets(_input: &MembershipInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(input: &MembershipInput) -> Option<String> {
        Some(format!("user-membership-{}", input.name))
    }

    fn plan(input: &MembershipInput, host: &Host) -> Result<Plan<PlanFacts>> {
        // the check of each change comes before the check of the next, a form that is wrong ends the checks there
        let mut changes = Vec::new();
        for (index, text) in input.changes.iter().enumerate() {
            let Some(change) = parse(text) else {
                check(
                    &changes,
                    input.changes.get(..index).unwrap_or_default(),
                    host,
                )?;
                return Err(refused(format!(
                    "expected <user>:<group>=add|remove, got '{text}'"
                )));
            };
            changes.push(change);
        }
        check(&changes, &input.changes, host)?;
        let steps = changes
            .iter()
            .map(|change| {
                if change.is_add {
                    format!("add {} to {}", change.user, change.group)
                } else {
                    format!("take {} out of {}", change.user, change.group)
                }
            })
            .collect();
        Ok(Plan {
            steps,
            notes: vec![NOTE.to_string()],
            confirm: None,
            facts: PlanFacts {
                heading: format!("change the groups of {}", input.name),
                command: format!(
                    "bash {} apply {}",
                    host.accounts().user_change_script(),
                    input.changes.join(" ")
                ),
                late_steps: Vec::new(),
            },
        })
    }

    fn apply(input: &MembershipInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let changes = parsed(&input.changes)?;
        let local = is_local(host)?;
        let controller = if local {
            None
        } else {
            Some(crate::ops::users::domain::running_controller(host)?)
        };
        for change in &changes {
            let text = if change.is_add {
                format!("add {} to {}", change.user, change.group)
            } else {
                format!("take {} out of {}", change.user, change.group)
            };
            job.step(&text, None)?;
            match &controller {
                Some(instance) => run_on_controller(host, instance, change)?,
                None => {
                    host.accounts()
                        .set_local_member(change.user, change.group, change.is_add)?;
                }
            }
        }
        if !local {
            host.accounts().flush_cache()?;
        }
        Ok(())
    }
}

fn run_on_controller(host: &Host, controller: &InstanceName, change: &Change1<'_>) -> Result<()> {
    let verb = if change.is_add {
        "addmembers"
    } else {
        "removemembers"
    };
    host.incus()
        .run_in(
            controller,
            &["samba-tool", "group", verb, change.group, change.user],
        )
        .map_err(|error| Error::failed(format!("failed: {}", change.user)).because(error))
}
