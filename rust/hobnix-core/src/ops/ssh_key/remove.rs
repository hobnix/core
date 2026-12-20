//! `ssh-key remove`: takes one key out of the list. The plan has the lines of `hs sys ssh-key plan remove`; the person types the word
//! `remove`. The last key and the key of this SSH session are never taken out, so nobody locks themselves out.

use super::list::{comment_for_match, no_list, rows};
use super::refusal::KeyRefusal;
use super::{KEYS_CHANGE, ONLY_MACHINE_TOML, SSH_KEYS, TAG, changes_machine_file, toml_list};
use crate::ops::effect::rebuild_sentence;
use crate::ops::{
    AfterInterrupt, Caller, Change, ChangeDeclaration, Danger, Declaration, Field, FieldKind,
    JobContext, Plan, Role, Target,
};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The operation `ssh-key remove`.
pub(crate) struct SshKeyRemove;

/// What to take out.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RemoveInput {
    /// The id column of `ssh-key list`: the fingerprint.
    pub(crate) id: String,
}

/// What the plan found and the job must find again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RemoveFacts {
    /// The heading of the plan.
    pub(crate) heading: String,
    /// What a person must know before typing the word.
    pub(crate) danger: String,
    /// How many keys the list has.
    pub(crate) count: usize,
}

/// The word the person types.
const CONFIRM: &str = "remove";
const LONGEST: usize = 800;
const KEPT_IN: &str = "/var/lib/hs/machine.toml.before-ssh-key";

impl Change for SshKeyRemove {
    type Input = RemoveInput;
    type Facts = RemoveFacts;
    const DECLARATION: Declaration = Declaration {
        name: "ssh-key remove",
        summary: "Take an SSH key out of the keys that may log in as the administrator",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = ChangeDeclaration {
        danger: Danger::Destructive,
        after_interrupt: AfterInterrupt::InspectFirst {
            how: "read the list with hs ssh-key list: the write is one step, so the key is gone or still there",
        },
        ..KEYS_CHANGE
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "id",
        kind: FieldKind::Text,
        help: "The id of the key: its fingerprint, as hs ssh-key list shows it",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &RemoveInput) -> Vec<Target> {
        changes_machine_file()
    }

    fn row_key(_input: &RemoveInput) -> Option<String> {
        Some("ssh-key remove".to_string())
    }

    fn plan(input: &RemoveInput, host: &Host) -> Result<Plan<RemoveFacts>> {
        if input.id.chars().count() > LONGEST {
            return Err(KeyRefusal::TooLong.refused());
        }
        if input
            .id
            .chars()
            .any(|character| character.is_ascii_control())
        {
            return Err(KeyRefusal::NotOneLine.refused());
        }
        let found = rows(host)?;
        let row = found
            .0
            .iter()
            .find(|row| row.id == input.id)
            .ok_or_else(|| KeyRefusal::KeyUnknown.refused())?;
        if found.0.len() <= 1 {
            return Err(KeyRefusal::LastKey.refused());
        }
        if row.is_session {
            return Err(KeyRefusal::SessionKey.refused());
        }
        let admin = host.machine().admin_user()?;
        let (comment, kind) = (&row.comment, &row.kind);
        Ok(Plan {
            steps: vec![format!(
                "take the key ({kind}, {}) out of sshKeys in machine.toml; the old file is kept in {KEPT_IN}",
                input.id
            )],
            notes: vec![
                rebuild_sentence(host.machine().rebuild_seconds()?.as_deref()),
                ONLY_MACHINE_TOML.to_string(),
            ],
            confirm: Some(CONFIRM.to_string()),
            facts: RemoveFacts {
                heading: format!("remove the SSH key {comment}"),
                danger: format!(
                    "Whoever has the private key of '{comment}' ({kind}) can no longer log in as {admin} once the server is rebuilt. Make sure you can still get in with another key."
                ),
                count: found.0.len(),
            },
        })
    }

    fn apply(input: &RemoveInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let machine = host.machine();
        let keys = machine.ssh_keys()?.ok_or_else(|| no_list(host))?;
        let (mut hits, mut rest) = (Vec::new(), Vec::new());
        for key in &keys {
            let fingerprint = machine.fingerprint(key)?.unwrap_or_else(|| "?".to_string());
            let short = fingerprint.strip_prefix("SHA256:").unwrap_or(&fingerprint);
            if comment_for_match(key) == input.id || fingerprint == input.id || short == input.id {
                hits.push((key, fingerprint));
            } else {
                rest.push(key.clone());
            }
        }
        let [(_, fingerprint)] = hits.as_slice() else {
            let reason = if hits.is_empty() {
                "No key with this id."
            } else {
                "Several keys match this id. Use the fingerprint."
            };
            return Err(Error::failed(reason).because(KeyRefusal::Failed));
        };
        if rest.is_empty() {
            return Err(KeyRefusal::LastKey.refused());
        }
        if machine.session_fingerprint()?.as_deref() == Some(fingerprint.as_str()) {
            return Err(KeyRefusal::SessionKey.refused());
        }
        job.step("take the key out of machine.toml", None)?;
        machine.set_value(SSH_KEYS, &toml_list(&rest), TAG)?;
        Ok(())
    }
}
