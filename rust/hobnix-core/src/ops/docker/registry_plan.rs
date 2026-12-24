//! `docker-registry plan`: what adding or removing a registry login would do, the read of `hs sys docker-registry plan add|remove <host>`
//! (`cmd_plan` of scripts/docker-registry-change.sh): `status ok`, the heading, the steps, a note or the name to type and a warning, `long no`.
//! A refusal carries its code (scripts/lib/error-codes.tsv) and, for a closed vault, the fix. Nothing is written and no token is read or asked
//! for: the token file is never opened (only the kind of the file is looked at, in `docker registries`), the start stays on the script.

use super::apps::app_lines;
use super::registries::used_by;
use super::status::status;
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::secrets::VaultState;
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fmt;

/// The operation `docker-registry plan`.
pub(crate) struct DockerRegistryPlan;

/// What the plan is asked for: the words of the call.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RegistryPlanInput {
    /// `add` or `remove`.
    pub(crate) action: String,
    /// The address of the registry.
    pub(crate) host: String,
    /// The user of the login (for `add`).
    #[serde(default)]
    pub(crate) user: Option<String>,
    /// The host typed again; a plan asks for no confirmation and ignores it.
    #[serde(default)]
    pub(crate) confirm: Option<String>,
}

/// The lines of the answer.
pub(crate) struct PlanLines(String);

impl SysLines for PlanLines {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// A refusal that has a code of its own in scripts/lib/error-codes.tsv; the front end reads it from the cause of the error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryRefusal {
    /// The action is neither `add` nor `remove` (`action.unknown`).
    ActionUnknown,
    /// The address is no registry address (`name.invalid`).
    NameInvalid,
    /// Docker is not on or not running (`docker.off`).
    DockerOff,
    /// The user name is not valid (`registry.user-invalid`).
    UserInvalid,
    /// No login for this address is set up (`registry.unknown`).
    Unknown,
    /// The vault is closed (`vault.locked`).
    VaultLocked,
    /// The host typed to confirm is not the registry (`confirm.missing`).
    ConfirmMissing,
    /// The login could not be removed (`registry.forget-failed`).
    ForgetFailed,
}

impl RegistryRefusal {
    /// The code of the refusal.
    pub fn code(self) -> &'static str {
        match self {
            RegistryRefusal::ActionUnknown => "action.unknown",
            RegistryRefusal::NameInvalid => "name.invalid",
            RegistryRefusal::DockerOff => "docker.off",
            RegistryRefusal::UserInvalid => "registry.user-invalid",
            RegistryRefusal::Unknown => "registry.unknown",
            RegistryRefusal::VaultLocked => "vault.locked",
            RegistryRefusal::ConfirmMissing => "confirm.missing",
            RegistryRefusal::ForgetFailed => "registry.forget-failed",
        }
    }

    /// The command that fixes it, as the code's row says; None for most.
    pub fn fix(self) -> Option<&'static str> {
        match self {
            RegistryRefusal::VaultLocked => Some("hs vault open"),
            RegistryRefusal::ActionUnknown
            | RegistryRefusal::NameInvalid
            | RegistryRefusal::DockerOff
            | RegistryRefusal::UserInvalid
            | RegistryRefusal::Unknown
            | RegistryRefusal::ConfirmMissing
            | RegistryRefusal::ForgetFailed => None,
        }
    }

    pub(super) fn refused(self, reason: impl Into<String>) -> Error {
        Error::refused(reason.into()).because(self)
    }
}

impl fmt::Display for RegistryRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for RegistryRefusal {}

impl Read for DockerRegistryPlan {
    type Input = RegistryPlanInput;
    type Output = PlanLines;

    const DECLARATION: Declaration = Declaration {
        name: "docker-registry plan",
        summary: "What adding or removing a registry login would do",
        role: Role::AppManager,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "action",
            kind: FieldKind::Text,
            help: "add or remove",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "host",
            kind: FieldKind::Text,
            help: "The address of the registry, such as ghcr.io",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "user",
            kind: FieldKind::Text,
            help: "The user of the login, for add",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "confirm",
            kind: FieldKind::Text,
            help: "The address typed again; a plan ignores it",
            is_required: false,
            is_positional: false,
        },
    ];

    fn targets(_input: &RegistryPlanInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &RegistryPlanInput, host: &Host) -> Result<PlanLines> {
        let registry = input.host.as_str();
        let vault = VaultState::from_usage(&host.scripts().vault_usage());
        match input.action.as_str() {
            "add" => {
                check(
                    registry,
                    input.user.as_deref().unwrap_or_default(),
                    true,
                    vault,
                    host,
                )?;
                Ok(PlanLines(add_lines(registry, vault, host)?))
            }
            "remove" => {
                check(registry, "", false, vault, host)?;
                Ok(PlanLines(remove_lines(registry, host)))
            }
            _ => Err(RegistryRefusal::ActionUnknown.refused("Action must be add or remove.")),
        }
    }
}

/// `HOST_RE`: `^[a-z0-9][a-z0-9.-]{0,99}(:[0-9]{1,5})?$`.
fn is_host(text: &str) -> bool {
    let (name, port) = text
        .split_once(':')
        .map_or((text, None), |(name, port)| (name, Some(port)));
    let mut letters = name.bytes();
    let name_ok = letters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && name.len() <= 100
        && letters.all(|letter| {
            letter.is_ascii_lowercase()
                || letter.is_ascii_digit()
                || letter == b'.'
                || letter == b'-'
        });
    name_ok
        && port.is_none_or(|digits| {
            (1..=5).contains(&digits.len()) && digits.bytes().all(|digit| digit.is_ascii_digit())
        })
}

/// `USER_RE`: `^[A-Za-z0-9][A-Za-z0-9._@+-]{0,99}$`.
fn is_user(text: &str) -> bool {
    let mut letters = text.bytes();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && text.len() <= 100
        && letters.all(|letter| letter.is_ascii_alphanumeric() || b"._@+-".contains(&letter))
}

/// `docker_on_and_running`: the status of Docker says `state on` and `running yes`; no answer is no.
fn docker_runs(host: &Host) -> bool {
    let text = status(host).unwrap_or_default();
    let says = |line: &str| text.lines().any(|entry| entry == line);
    says("state\ton") && says("running\tyes")
}

/// `known`: the list has a login for the address with a user (`awk '$1 == h { print $2; exit }'`).
fn is_known(host: &Host, registry: &str) -> Result<bool> {
    let lines = host.docker_state().registry_lines()?;
    let user = lines.iter().find_map(|line| {
        let mut fields = line.split('\t');
        (fields.next() == Some(registry)).then(|| fields.next().unwrap_or_default().to_string())
    });
    Ok(user.is_some_and(|user| !user.is_empty()))
}

/// `common_checks`, in the order of the script.
pub(super) fn check(
    registry: &str,
    user: &str,
    is_add: bool,
    vault: VaultState,
    host: &Host,
) -> Result<()> {
    let blocked = vault == VaultState::Closed;
    if !is_add && blocked && is_host(registry) {
        return Err(RegistryRefusal::VaultLocked.refused(format!(
            "The vault is closed: the token for {registry} is in it."
        )));
    }
    if !is_host(registry) {
        return Err(RegistryRefusal::NameInvalid.refused("The registry address is not valid."));
    }
    if !docker_runs(host) {
        return Err(RegistryRefusal::DockerOff.refused("Docker is not on or not running."));
    }
    if is_add {
        if !is_user(user) {
            return Err(RegistryRefusal::UserInvalid.refused("The user name is not valid."));
        }
        if blocked {
            return Err(RegistryRefusal::VaultLocked
                .refused("The vault is closed: the token cannot be stored."));
        }
    } else if !is_known(host, registry)? {
        return Err(
            RegistryRefusal::Unknown.refused(format!("No registry called '{registry}' is set up."))
        );
    }
    Ok(())
}

fn add_lines(registry: &str, vault: VaultState, host: &Host) -> Result<String> {
    let store = if is_known(host, registry)? {
        format!("Replace the stored token of {registry}")
    } else if vault == VaultState::Absent {
        "Store the token".to_string()
    } else {
        "Store the token in the vault".to_string()
    };
    Ok(format!(
        "status\tok\nheading\tadd registry {registry}\nstep\tTest the login to {registry}\nstep\t{store}\n\
         note\tFor GitHub use a classic token with read:packages only.\nlong\tno\n"
    ))
}

fn remove_lines(registry: &str, host: &Host) -> String {
    let apps = used_by(&app_lines(host).unwrap_or_default(), registry);
    let warning = if apps == "-" {
        String::new()
    } else {
        format!("warn\tThese apps use it and cannot pull new images afterwards: {apps}.\n")
    };
    format!(
        "status\tok\nheading\tremove registry {registry}\nconfirm_name\t{registry}\n\
         step\tForget the user and delete the token of {registry}\n{warning}long\tno\n"
    )
}

#[cfg(test)]
mod tests;
