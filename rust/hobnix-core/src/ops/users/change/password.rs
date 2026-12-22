//! `users password`: a new password for a user (the action `password` of scripts/user-change.sh). The password reaches the job by the
//! handover of systemd (JR16) and goes to the tool on its standard input only: never an argument, never the environment.

use super::{NameInput, PlanFacts, USERS_CHANGE, check_user, is_local};
use crate::ops::users::domain;
use crate::ops::{
    Caller, Change, ChangeDeclaration, CredentialName, Declaration, Field, FieldKind, JobContext,
    Plan, Role, Target,
};
use crate::system::Host;
use crate::{Result, Secret};

/// The operation `users password`.
pub(crate) struct UsersPassword;

/// The name of the password of the job.
pub const USER_PASSWORD: CredentialName = CredentialName("user-password");

const NAME_FIELD: &[Field] = &[Field {
    name: "name",
    kind: FieldKind::Text,
    help: "The login name of the user",
    is_required: true,
    is_positional: true,
}];

/// `--password <name> --dry-run`: the user is known. The admin of a server without a domain may have no Samba login yet; it gets its
/// first one here.
fn check(host: &Host, name: &str) -> Result<()> {
    if is_local(host)?
        && host.machine().admin_user()? == name
        && host.accounts().has_account(name)?
    {
        return Ok(());
    }
    check_user(host, name)
}

impl Change for UsersPassword {
    type Input = NameInput;
    type Facts = PlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "users password",
        summary: "Set a new password for a user",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = USERS_CHANGE;
    const FIELDS: &'static [Field] = NAME_FIELD;
    const CREDENTIALS: &'static [CredentialName] = &[USER_PASSWORD];

    fn targets(_input: &NameInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(input: &NameInput) -> Option<String> {
        Some(format!("user-password-{}", input.name))
    }

    fn plan(input: &NameInput, host: &Host) -> Result<Plan<PlanFacts>> {
        check(host, &input.name)?;
        let is_local = is_local(host)?;
        let (place, tool, rule) = if is_local {
            ("for the Samba login", "smbpasswd", "It must not be empty;")
        } else {
            (
                "on the domain controller",
                "samba-tool",
                "The domain's password rules apply (length and complexity);",
            )
        };
        Ok(Plan {
            steps: vec![format!("set the new password {place}")],
            notes: vec![format!(
                "The password is typed once in the interface, goes straight into {tool} and is never shown or written to a log. {rule} the job says if it is refused."
            )],
            confirm: None,
            facts: PlanFacts {
                heading: format!("new password for {}", input.name),
                command: format!(
                    "bash {} apply-secret password {}",
                    host.accounts().user_change_script(),
                    input.name
                ),
                late_steps: Vec::new(),
            },
        })
    }

    fn apply(input: &NameInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let password = job.credential(USER_PASSWORD)?;
        job.step("set the new password", None)?;
        set_password(host, &input.name, &password)
    }
}

/// Gives the new password to the tool of the back end.
pub(super) fn set_password(host: &Host, name: &str, password: &Secret) -> Result<()> {
    if is_local(host)? {
        host.accounts().set_local_password(name, password)?;
        return Ok(());
    }
    let controller = domain::running_controller(host)?;
    // samba-tool asks twice
    let twice = Secret::new(format!("{0}\n{0}\n", password.expose()));
    host.incus().run_in_with_input(
        &controller,
        &["samba-tool", "user", "setpassword", name],
        &twice,
    )?;
    Ok(())
}
