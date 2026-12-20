//! `ssh-key add`: allows one more public key. The plan has the lines of `hs sys ssh-key plan add` (scripts/ssh-key-change.sh); the
//! job writes the list into `machine.toml`. It takes effect with the next rebuild.

use super::list::{body_of, no_list, type_word};
use super::refusal::KeyRefusal;
use super::{KEYS_CHANGE, ONLY_MACHINE_TOML, SSH_KEYS, TAG, changes_machine_file, toml_list};
use crate::Result;
use crate::ops::effect::rebuild_sentence;
use crate::ops::{
    Caller, Change, ChangeDeclaration, Declaration, Field, FieldKind, JobContext, Plan, Role,
    Target,
};
use crate::system::Host;
use regex::Regex;
use serde::{Deserialize, Serialize};

/// The operation `ssh-key add`.
pub(crate) struct SshKeyAdd;

/// What to allow.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AddInput {
    /// The public key as one line: type, base64 body and an optional comment.
    pub(crate) key: String,
}

/// What the plan found and the job must find again: the keys that are in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AddFacts {
    /// The heading of the plan.
    pub(crate) heading: String,
    /// The bodies of the keys of the list, in the order of the file.
    pub(crate) listed: Vec<String>,
}

/// The longest key line.
const LONGEST: usize = 800;
/// The shape of a public key line (the check of scripts/ssh-key-change.sh: no option in front, no character that could break the
/// line of `machine.toml`).
const SHAPE: &str = r"^(ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp(256|384|521)|sk-ssh-ed25519@openssh\.com|sk-ecdsa-sha2-nistp256@openssh\.com) [A-Za-z0-9+/]{16,}={0,3}( [A-Za-z0-9@._:+=, -]{1,100})?$";
/// Where the old file is kept, as the plan says.
const KEPT_IN: &str = "/var/lib/hs/machine.toml.before-ssh-key";

impl Change for SshKeyAdd {
    type Input = AddInput;
    type Facts = AddFacts;
    const DECLARATION: Declaration = Declaration {
        name: "ssh-key add",
        summary: "Allow one more SSH key to log in as the administrator",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = KEYS_CHANGE;
    const FIELDS: &'static [Field] = &[Field {
        name: "key",
        kind: FieldKind::Text,
        help: "The public key as one line (ssh-ed25519 AAAA... comment)",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &AddInput) -> Vec<Target> {
        changes_machine_file()
    }

    fn row_key(_input: &AddInput) -> Option<String> {
        Some("ssh-key add".to_string())
    }

    fn plan(input: &AddInput, host: &Host) -> Result<Plan<AddFacts>> {
        let line = checked(&input.key, host)?;
        let machine = host.machine();
        let listed = listed_bodies(host)?;
        if listed.contains(&body_of(&line).to_string()) {
            return Err(KeyRefusal::KeyListed.refused());
        }
        let comment = comment_or_none(&line);
        let fingerprint = machine
            .fingerprint(&line)?
            .unwrap_or_else(|| "?".to_string());
        let kind = type_word(&line);
        let kind = kind.strip_prefix("ssh-").unwrap_or(kind);
        Ok(Plan {
            steps: vec![format!(
                "add the key ({kind}, {fingerprint}) to sshKeys in machine.toml; the old file is kept in {KEPT_IN}"
            )],
            notes: vec![
                rebuild_sentence(machine.rebuild_seconds()?.as_deref()),
                ONLY_MACHINE_TOML.to_string(),
            ],
            confirm: None,
            facts: AddFacts {
                heading: format!("allow the SSH key {comment}"),
                listed,
            },
        })
    }

    fn apply(input: &AddInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let line = normalised(&input.key);
        let mut keys = host.machine().ssh_keys()?.ok_or_else(|| no_list(host))?;
        if keys.iter().any(|key| body_of(key) == body_of(&line)) {
            // listed since the plan: nothing to do, as ssh-key.sh says
            return Ok(());
        }
        job.step("add the key to machine.toml", None)?;
        keys.push(line);
        host.machine().set_value(SSH_KEYS, &toml_list(&keys), TAG)?;
        Ok(())
    }
}

/// The comment of the line, or `no comment`.
fn comment_or_none(line: &str) -> String {
    let comment = line.splitn(3, ' ').nth(2).unwrap_or_default();
    if comment.is_empty() {
        "no comment"
    } else {
        comment
    }
    .to_string()
}

/// The bodies of the keys in the list.
fn listed_bodies(host: &Host) -> Result<Vec<String>> {
    let keys = host.machine().ssh_keys()?.unwrap_or_default();
    Ok(keys
        .iter()
        .filter(|key| !key.is_empty())
        .map(|key| body_of(key).to_string())
        .collect())
}

/// The line with the white space of its ends gone and each run of it one space (`ssh-key.sh add`).
fn normalised(key: &str) -> String {
    key.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The line, when it is one public key line `ssh-keygen` accepts.
fn checked(key: &str, host: &Host) -> Result<String> {
    if key.chars().count() > LONGEST {
        return Err(KeyRefusal::TooLong.refused());
    }
    if key.chars().any(|character| character.is_ascii_control()) {
        return Err(KeyRefusal::NotOneLine.refused());
    }
    let shape = Regex::new(SHAPE).map_err(|error| {
        crate::Error::failed("the shape of a key is not a pattern").because(error)
    })?;
    if !shape.is_match(key) {
        return Err(KeyRefusal::NotPublicKey.refused());
    }
    let machine = host.machine();
    if machine.has_key_tool() && machine.fingerprint(key)?.is_none() {
        return Err(KeyRefusal::KeyInvalid.refused());
    }
    Ok(key.to_string())
}
