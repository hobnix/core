//! `users user-add`: a new user with a password and, if asked, groups (the action `user-add` of scripts/user-change.sh). The password
//! reaches the job as that of `users password` does: by the handover of systemd, to the input of the tool.

use super::edit::is_full_name;
use super::password::{USER_PASSWORD, set_password};
use super::{PlanFacts, USERS_CHANGE, UserRefusal, has_name, is_local, names, refused};
use crate::ops::users::{domain, ldif::Want};
use crate::ops::{
    Caller, Change, ChangeDeclaration, CredentialName, Declaration, Field, FieldKind, JobContext,
    Plan, Role, Target,
};
use crate::system::Host;
use crate::{Error, Result, Secret};
use serde::{Deserialize, Serialize};

/// The operation `users user-add`.
pub(crate) struct UsersUserAdd;

/// The new user.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UserAddInput {
    /// The login name.
    pub(crate) name: String,
    /// The full name; none or empty is none.
    #[serde(default)]
    pub(crate) full: Option<String>,
    /// The groups the user joins, in the order asked.
    #[serde(default)]
    pub(crate) groups: Vec<String>,
}

const FIELDS: &[Field] = &[
    Field {
        name: "name",
        kind: FieldKind::Text,
        help: "The login name of the new user",
        is_required: true,
        is_positional: true,
    },
    Field {
        name: "full",
        kind: FieldKind::Text,
        help: "The full name shown in lists and on file shares",
        is_required: false,
        is_positional: false,
    },
    Field {
        name: "groups",
        kind: FieldKind::TextList,
        help: "The groups the user joins",
        is_required: false,
        is_positional: false,
    },
];

fn full_of(input: &UserAddInput) -> &str {
    input.full.as_deref().unwrap_or_default()
}

/// `valid_user` of the back end: the login name. A server without a domain takes up to 31 characters of `a-z0-9_-` that start with a
/// letter or `_`; the domain up to 20 of `a-z0-9._-` that start with a letter.
fn is_login_name(name: &str, is_local: bool) -> bool {
    let (most, extra) = if is_local { (31, "_-") } else { (20, "._-") };
    let mut characters = name.chars();
    let starts = characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || (is_local && first == '_'));
    starts
        && name.chars().count() <= most
        && characters.all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || extra.contains(character)
        })
}

/// The groups are checked before anything else, with codes of their own (`user.group-forbidden`, `user.group-unknown`).
fn check_groups(host: &Host, groups: &[String]) -> Result<()> {
    if groups.is_empty() {
        return Ok(());
    }
    let known = names(host, Want::Groups);
    let local = is_local(host)?;
    for group in groups {
        if !local && group.eq_ignore_ascii_case("domain users") {
            return Err(UserRefusal::GroupForbidden
                .refused("Every user is in Domain Users; that can't be chosen here."));
        }
        if !has_name(&known, group) {
            return Err(UserRefusal::GroupUnknown.refused(format!("No group called '{group}'.")));
        }
    }
    Ok(())
}

/// The dry run of `--add`: the login name, the full name, and that nobody has the name yet.
fn check_user(host: &Host, input: &UserAddInput) -> Result<()> {
    let name = input.name.as_str();
    let local = is_local(host)?;
    if !is_login_name(name, local) {
        return Err(refused(if local {
            format!(
                "Invalid login name '{name}': lowercase letters, digits, _ and - (at most 31, starting with a letter or _)."
            )
        } else {
            format!(
                "Invalid login name '{name}': lowercase letters, digits, . _ - (at most 20, starting with a letter)."
            )
        }));
    }
    if !is_full_name(full_of(input)) {
        return Err(refused(
            "Invalid full name: letters, digits, spaces, dot, dash and apostrophe only.",
        ));
    }
    let exists = if local {
        host.accounts().has_account(name)?
    } else {
        domain::directory(host, Want::Users)?
            .iter()
            .filter_map(|line| line.split('\t').next())
            .any(|known| known.eq_ignore_ascii_case(name))
    };
    if exists {
        return Err(refused(format!("A user called '{name}' exists already.")));
    }
    Ok(())
}

impl Change for UsersUserAdd {
    type Input = UserAddInput;
    type Facts = PlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "users user-add",
        summary: "Create a user",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = USERS_CHANGE;
    const FIELDS: &'static [Field] = FIELDS;
    const CREDENTIALS: &'static [CredentialName] = &[USER_PASSWORD];

    fn targets(_input: &UserAddInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(input: &UserAddInput) -> Option<String> {
        Some(format!("user-user-add-{}", input.name))
    }

    fn plan(input: &UserAddInput, host: &Host) -> Result<Plan<PlanFacts>> {
        check_groups(host, &input.groups)?;
        check_user(host, input)?;
        let full = full_of(input);
        let who = if is_local(host)? {
            "The user can open shares and nothing else (no shell, no home, no web sign-in); it"
        } else {
            "The user is in the group Domain Users and"
        };
        let created = if full.is_empty() {
            "create the account".to_string()
        } else {
            format!("create the account ({full})")
        };
        Ok(Plan {
            steps: vec![created, "set its password".to_string()],
            notes: vec![format!(
                "{who} has no access to any share yet; use the Shares tab (permissions) and the groups of the user."
            )],
            confirm: None,
            facts: PlanFacts {
                heading: format!("create the user {}", input.name),
                command: format!(
                    "bash {} apply-secret user-add {}",
                    host.accounts().user_change_script(),
                    input.name
                ),
                late_steps: input
                    .groups
                    .iter()
                    .map(|group| format!("add {} to {group}", input.name))
                    .collect(),
            },
        })
    }

    fn apply(input: &UserAddInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let password = job.credential(USER_PASSWORD)?;
        job.step("create the account", None)?;
        create(host, input, &password)?;
        for group in &input.groups {
            job.step(&format!("add {} to {group}", input.name), None)?;
            join(host, &input.name, group)
                .map_err(|error| Error::failed(format!("failed: {group}")).because(error))?;
        }
        if !input.groups.is_empty() && !is_local(host)? {
            host.accounts().flush_cache()?;
        }
        Ok(())
    }
}

/// Creates the account and gives it its password. A local account whose password cannot be set is taken out again.
fn create(host: &Host, input: &UserAddInput, password: &Secret) -> Result<()> {
    let full = full_of(input);
    if is_local(host)? {
        host.accounts().add_local_user(&input.name, full)?;
        if let Err(error) = set_password(host, &input.name, password) {
            // the account is only half made: nothing is left behind (what the script says `|| true` to)
            let _ignored = host.accounts().remove_local_user(&input.name);
            return Err(Error::failed(format!(
                "The Samba password of '{}' was not set; the account was not created.",
                input.name
            ))
            .because(error));
        }
        return Ok(());
    }
    let controller = domain::running_controller(host)?;
    let mut command = vec![
        "samba-tool".to_string(),
        "user".to_string(),
        "create".to_string(),
        input.name.clone(),
    ];
    if !full.is_empty() {
        let (given, surname) = full.rsplit_once(' ').unwrap_or((full, ""));
        command.push(format!("--given-name={given}"));
        if !surname.is_empty() {
            command.push(format!("--surname={surname}"));
        }
    }
    let words: Vec<&str> = command.iter().map(String::as_str).collect();
    // samba-tool asks twice
    let twice = Secret::new(format!("{0}\n{0}\n", password.expose()));
    host.incus()
        .run_in_with_input(&controller, &words, &twice)?;
    Ok(())
}

/// Puts the new user into a group.
fn join(host: &Host, user: &str, group: &str) -> Result<()> {
    if is_local(host)? {
        host.accounts().set_local_member(user, group, true)?;
        return Ok(());
    }
    let controller = domain::running_controller(host)?;
    host.incus().run_in(
        &controller,
        &["samba-tool", "group", "addmembers", group, user],
    )?;
    Ok(())
}
