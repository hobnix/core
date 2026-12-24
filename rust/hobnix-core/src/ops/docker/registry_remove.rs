//! `docker-registry remove`: takes a registry login away (`hs sys docker-registry start remove <host> --confirm <host>`, `cmd_start` of
//! scripts/docker-registry-change.sh). The host is typed again as the name of the thing that goes. The checks are those of the plan, and
//! nothing is changed before all of them held, the closed vault among them: a token that lives in a closed vault cannot be deleted, so
//! the login stays whole.
//!
//! The change itself is `forget()` of the script (`docker-registry-change.sh --internal forget <host>`, run by the scripts adapter): the
//! token (and, for a link into the vault, what it leads to) goes first, then the line of the list. The vault stays with scripts/lib/secret.sh.
//! There is no lock, as in the script: the list is rewritten as a whole and moved into place. It runs inline (ADR 0046 C5) with no target.
//! No token is read, and no fallback to the script follows a start of this change.

use super::registry_plan::{RegistryRefusal, check};
use crate::Result;
use crate::ops::{
    AfterInterrupt, Caller, CancelClass, Change, ChangeDeclaration, Danger, Declaration, Field,
    FieldKind, JobContext, Plan, Role, RunMode, Target, TimeRule,
};
use crate::secrets::VaultState;
use crate::system::Host;
use serde::{Deserialize, Serialize};

/// The operation `docker-registry remove`.
pub(crate) struct DockerRegistryRemove;

/// The words of a removal.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RegistryRemoveInput {
    /// The address of the registry.
    pub(crate) host: String,
    /// The address typed again; the removal does not start without it.
    #[serde(default)]
    pub(crate) confirm: Option<String>,
}

/// What the plan saw: the user of the login, as the list names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RemoveFacts {
    /// The user of the login that goes.
    pub(crate) user: String,
}

impl Change for DockerRegistryRemove {
    type Input = RegistryRemoveInput;
    type Facts = RemoveFacts;
    const DECLARATION: Declaration = Declaration {
        name: "docker-registry remove",
        summary: "Remove a registry login: forget the user and delete the token",
        role: Role::AppManager,
        callers: &[Caller::Cli, Caller::Web],
    };
    /// Two quick file changes; starting it again for a login that is gone is refused, and nothing is left half done that a repeat would not finish.
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        run: RunMode::Inline,
        danger: Danger::Normal,
        cancel: CancelClass::Never,
        push_on_success: false,
        time_rule: TimeRule::Limit { seconds: 60 },
        after_interrupt: AfterInterrupt::SafeToRepeat,
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "host",
            kind: FieldKind::Text,
            help: "The address of the registry, such as ghcr.io",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "confirm",
            kind: FieldKind::Text,
            help: "The address typed again",
            is_required: true,
            is_positional: false,
        },
    ];

    fn targets(_input: &RegistryRemoveInput) -> Vec<Target> {
        Vec::new()
    }

    fn plan(input: &RegistryRemoveInput, host: &Host) -> Result<Plan<RemoveFacts>> {
        let registry = input.host.as_str();
        let vault = VaultState::from_usage(&host.scripts().vault_usage());
        check(registry, "", false, vault, host)?;
        if input.confirm.as_deref() != Some(registry) {
            return Err(RegistryRefusal::ConfirmMissing
                .refused("The name did not match. Nothing was removed."));
        }
        let user = host
            .docker_state()
            .registry_lines()?
            .iter()
            .find_map(|line| {
                let mut fields = line.split('\t');
                (fields.next() == Some(registry))
                    .then(|| fields.next().unwrap_or_default().to_string())
            })
            .unwrap_or_default();
        Ok(Plan {
            steps: vec![format!(
                "Forget the user and delete the token of {registry}"
            )],
            notes: Vec::new(),
            confirm: None,
            facts: RemoveFacts { user },
        })
    }

    fn apply(input: &RegistryRemoveInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        job.step(&format!("remove the login of {}", input.host), None)?;
        let (code, _) = host
            .scripts()
            .registry_script(&["forget", input.host.as_str()], None);
        if code == 0 {
            Ok(())
        } else {
            Err(RegistryRefusal::ForgetFailed.refused("The login could not be removed."))
        }
    }
}

#[cfg(test)]
mod tests;
