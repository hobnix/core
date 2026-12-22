//! `users group-add`: a new group, without access to shares (the action `group-add` of scripts/user-change.sh without `--access`; the
//! shares the group is given access to wait for the port of the shares).

use super::{NameInput, PlanFacts, USERS_CHANGE, has_name, is_local, names, refused};
use crate::Result;
use crate::ops::users::{domain, ldif::Want};
use crate::ops::{
    Caller, Change, ChangeDeclaration, Declaration, Field, FieldKind, JobContext, Plan, Role,
    Target,
};
use crate::system::Host;

/// The operation `users group-add`.
pub(crate) struct UsersGroupAdd;

const NAME_FIELD: &[Field] = &[Field {
    name: "name",
    kind: FieldKind::Text,
    help: "The name of the new group",
    is_required: true,
    is_positional: true,
}];

/// `valid_group` of the back end. A server without a domain takes up to 32 characters of `a-z0-9_-` that start with a letter; the domain
/// up to 63 of letters, digits, space, `.`, `_` and `-` that start with a letter or a digit.
fn is_group_name(name: &str, is_local: bool) -> bool {
    let mut characters = name.chars();
    let (most, starts, rest): (usize, fn(char) -> bool, &str) = if is_local {
        (32, |first| first.is_ascii_lowercase(), "_-")
    } else {
        (63, |first| first.is_ascii_alphanumeric(), " ._-")
    };
    let fits = |character: char| {
        if is_local {
            character.is_ascii_lowercase() || character.is_ascii_digit() || rest.contains(character)
        } else {
            character.is_ascii_alphanumeric() || rest.contains(character)
        }
    };
    characters.next().is_some_and(starts) && name.chars().count() <= most && characters.all(fits)
}

/// The dry run of `--group-add`: the name is good and no group has it.
fn check(host: &Host, name: &str) -> Result<()> {
    let local = is_local(host)?;
    if !is_group_name(name, local) {
        return Err(refused(if local {
            format!(
                "Invalid group name '{name}': lowercase letters, digits, _ and - (no spaces; at most 32, starting with a letter)."
            )
        } else {
            format!("Invalid group name '{name}': letters, digits, space, . _ -")
        }));
    }
    let exists = if local {
        host.accounts().has_unix_group(name)?
    } else {
        has_name(&names(host, Want::Groups), name) || known_in_domain(host, name)?
    };
    if exists {
        return Err(refused(format!("A group called '{name}' exists already.")));
    }
    Ok(())
}

/// The groups of the domain, asked of the controller (a controller that is not there is refused with its words).
fn known_in_domain(host: &Host, name: &str) -> Result<bool> {
    Ok(domain::directory(host, Want::Groups)?
        .iter()
        .filter_map(|line| line.split('\t').next())
        .any(|known| known.eq_ignore_ascii_case(name)))
}

impl Change for UsersGroupAdd {
    type Input = NameInput;
    type Facts = PlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "users group-add",
        summary: "Create a group",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = USERS_CHANGE;
    const FIELDS: &'static [Field] = NAME_FIELD;

    fn targets(_input: &NameInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(input: &NameInput) -> Option<String> {
        Some(format!("user-group-add-{}", input.name))
    }

    fn plan(input: &NameInput, host: &Host) -> Result<Plan<PlanFacts>> {
        check(host, &input.name)?;
        let place = if is_local(host)? {
            ""
        } else {
            " on the domain controller"
        };
        Ok(Plan {
            steps: vec![format!("create the group{place}")],
            notes: vec!["Give it access to shares in the Shares tab, and add members.".to_string()],
            confirm: None,
            facts: PlanFacts {
                heading: format!("new group {}", input.name),
                command: format!(
                    "bash {} --group-add {}",
                    host.accounts().manage_users_script(),
                    input.name
                ),
                late_steps: Vec::new(),
            },
        })
    }

    fn apply(input: &NameInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step("create the group", None)?;
        if is_local(host)? {
            host.accounts().add_local_group(&input.name)?;
            return Ok(());
        }
        let controller = domain::running_controller(host)?;
        host.incus()
            .run_in(&controller, &["samba-tool", "group", "add", &input.name])?;
        Ok(())
    }
}
