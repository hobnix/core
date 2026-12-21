//! `users lock`, `users unlock` and `users flush`.

use super::{NameInput, PlanFacts, USERS_CHANGE, check_user, is_local, refused};
use crate::Result;
use crate::ops::{
    Caller, Change, ChangeDeclaration, Declaration, Field, FieldKind, JobContext, NoInput, Plan,
    Role, Target,
};
use crate::system::Host;

/// The operation `users lock`.
pub(crate) struct UsersLock;

/// The operation `users unlock`.
pub(crate) struct UsersUnlock;

/// The operation `users flush`.
pub(crate) struct UsersFlush;

const NAME_FIELD: &[Field] = &[Field {
    name: "name",
    kind: FieldKind::Text,
    help: "The login name of the user",
    is_required: true,
    is_positional: true,
}];

/// `bash <manage-users.sh> <words>`, as the script writes the command of the plan.
fn command(host: &Host, words: &str) -> String {
    format!("bash {} {words}", host.accounts().manage_users_script())
}

/// The refusals of the dry run of `--disable` and `--enable`.
fn check_lock(host: &Host, name: &str, is_lock: bool) -> Result<()> {
    check_user(host, name)?;
    if !is_lock {
        return Ok(());
    }
    if is_local(host)? {
        let admin = host.machine().admin_user()?;
        if name == admin {
            return Err(refused(format!(
                "'{name}' is the admin account; locking it would lock you out."
            )));
        }
    } else if name.eq_ignore_ascii_case("administrator") {
        return Err(refused(
            "locking Administrator would lock you out of the domain.",
        ));
    }
    Ok(())
}

/// The plan of a lock or an unlock.
fn lock_plan(name: &str, is_lock: bool, host: &Host) -> Result<Plan<PlanFacts>> {
    check_lock(host, name, is_lock)?;
    let (heading, step, flag) = if is_lock {
        (
            format!("lock {name}"),
            "lock the account: it can't log in or open shares any more",
            "--disable",
        )
    } else {
        (
            format!("unlock {name}"),
            "unlock the account: it can log in again",
            "--enable",
        )
    };
    let notes = if is_lock {
        vec!["Connections that are already open stay until they are closed.".to_string()]
    } else {
        Vec::new()
    };
    Ok(Plan {
        steps: vec![step.to_string()],
        notes,
        confirm: None,
        facts: PlanFacts {
            heading,
            command: command(host, &format!("{flag} {name}")),
            late_steps: Vec::new(),
        },
    })
}

/// Locks or unlocks the account, on the back end that holds it.
fn apply_lock(name: &str, is_lock: bool, job: &mut dyn JobContext, host: &Host) -> Result<()> {
    job.step(
        if is_lock {
            "lock the account"
        } else {
            "unlock the account"
        },
        None,
    )?;
    if is_local(host)? {
        host.accounts().set_local_lock(name, is_lock)?;
        return Ok(());
    }
    let controller = crate::ops::users::domain::running_controller(host)?;
    let verb = if is_lock { "disable" } else { "enable" };
    host.incus()
        .run_in(&controller, &["samba-tool", "user", verb, name])?;
    Ok(())
}

impl Change for UsersLock {
    type Input = NameInput;
    type Facts = PlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "users lock",
        summary: "Lock the account of a user",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = USERS_CHANGE;
    const FIELDS: &'static [Field] = NAME_FIELD;

    fn targets(_input: &NameInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(input: &NameInput) -> Option<String> {
        Some(format!("user-lock-{}", input.name))
    }

    fn plan(input: &NameInput, host: &Host) -> Result<Plan<PlanFacts>> {
        lock_plan(&input.name, true, host)
    }

    fn apply(input: &NameInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        apply_lock(&input.name, true, job, host)
    }
}

impl Change for UsersUnlock {
    type Input = NameInput;
    type Facts = PlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "users unlock",
        summary: "Unlock the account of a user",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = USERS_CHANGE;
    const FIELDS: &'static [Field] = NAME_FIELD;

    fn targets(_input: &NameInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(input: &NameInput) -> Option<String> {
        Some(format!("user-unlock-{}", input.name))
    }

    fn plan(input: &NameInput, host: &Host) -> Result<Plan<PlanFacts>> {
        lock_plan(&input.name, false, host)
    }

    fn apply(input: &NameInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        apply_lock(&input.name, false, job, host)
    }
}

impl Change for UsersFlush {
    type Input = NoInput;
    type Facts = PlanFacts;
    const DECLARATION: Declaration = Declaration {
        name: "users flush",
        summary: "Make the file server forget its cached users and groups",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = USERS_CHANGE;
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(_input: &NoInput) -> Option<String> {
        Some("user-flush-all".to_string())
    }

    fn plan(_input: &NoInput, host: &Host) -> Result<Plan<PlanFacts>> {
        Ok(Plan {
            steps: vec!["the file server asks the domain controller again from now on".to_string()],
            notes: Vec::new(),
            confirm: None,
            facts: PlanFacts {
                heading: "forget cached users".to_string(),
                command: command(host, "--flush"),
                late_steps: Vec::new(),
            },
        })
    }

    fn apply(_input: &NoInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        // a server without a domain has nothing to flush (manage-users.sh says so and ends well)
        if is_local(host)? {
            return Ok(());
        }
        job.step("forget the cached users and groups", None)?;
        host.accounts().flush_cache()?;
        Ok(())
    }
}
