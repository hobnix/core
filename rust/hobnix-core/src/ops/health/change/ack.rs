//! `health ack`: silence a problem until it clears, or for a time.

use super::refusal::{HealthRefusal, check_for, check_id, check_note, parse_for};
use super::{ChangeFacts, FILE_CHANGE, add_ack, now};
use crate::health::{is_acked, listed};
use crate::ops::{
    Caller, Change, ChangeDeclaration, Declaration, Field, FieldKind, JobContext, Plan, Role,
    Target,
};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The operation `health ack`.
pub(crate) struct HealthAck;

/// What to silence.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AckInput {
    /// The key of the problem.
    pub(crate) id: String,
    /// How long: `<n><m|h|d|w>`; empty for until it clears.
    #[serde(default, rename = "for")]
    pub(crate) duration: String,
    /// Why.
    #[serde(default)]
    pub(crate) note: String,
}

impl Change for HealthAck {
    type Input = AckInput;
    type Facts = ChangeFacts;
    const DECLARATION: Declaration = Declaration {
        name: "health ack",
        summary: "Silence a health problem until it clears",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = FILE_CHANGE;
    const FIELDS: &'static [Field] = &[
        Field {
            name: "id",
            kind: FieldKind::Text,
            help: "The key of the problem (hs sys health list)",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "for",
            kind: FieldKind::Text,
            help: "How long, such as 90m, 12h, 7d or 2w; without it until the problem clears",
            is_required: false,
            is_positional: false,
        },
        Field {
            name: "note",
            kind: FieldKind::Text,
            help: "Why, at most 200 characters",
            is_required: false,
            is_positional: false,
        },
    ];

    fn targets(_input: &AckInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(_input: &AckInput) -> Option<String> {
        Some("health ack".to_string())
    }

    fn plan(input: &AckInput, host: &Host) -> Result<Plan<ChangeFacts>> {
        let id = &input.id;
        if id.is_empty() {
            return Err(HealthRefusal::IdMissing.refused());
        }
        check_for(&input.duration).map_err(HealthRefusal::refused)?;
        check_note(&input.note).map_err(HealthRefusal::refused)?;
        check_id(id).map_err(HealthRefusal::refused)?;
        let row = listed(host)?.into_iter().find(|row| &row.key == id);
        let Some(row) = row else {
            return Err(HealthRefusal::NotActive(id.clone()).refused());
        };
        if row.is_acked {
            return Err(HealthRefusal::AckedAlready(id.clone()).refused());
        }
        let script = host.health_state().ack_script_path()?;
        let mut words = vec!["bash", &script, "ack", id];
        if !input.duration.is_empty() {
            words.extend(["--for", &input.duration]);
        }
        if !input.note.is_empty() {
            words.extend(["--note", &input.note]);
        }
        let command = words.join(" ");
        Ok(Plan {
            steps: vec![format!(
                "silence the problem until it clears: {}",
                row.text.split('\t').next().unwrap_or_default()
            )],
            notes: vec![
                "It is no longer sent or counted. When it has cleared and comes back, it is reported again."
                    .to_string(),
            ],
            confirm: None,
            facts: ChangeFacts {
                heading: format!("acknowledge {id}"),
                command,
            },
        })
    }

    fn apply(input: &AckInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let mut until = "-".to_string();
        if !input.duration.is_empty() {
            let (count, seconds) =
                parse_for(&input.duration).ok_or_else(|| HealthRefusal::ForInvalid.refused())?;
            if count <= 0 {
                return Err(Error::refused("--for needs a time above zero."));
            }
            until = (now(host)? + count * seconds).to_string();
        }
        let id = &input.id;
        let active = listed(host)?.iter().any(|row| &row.key == id);
        if !active && !is_acked(host, id, now(host)?)? {
            return Err(Error::refused(format!(
                "{id} is not an active problem. List the ids: hs health ack"
            )));
        }
        job.step("acknowledge the problem", None)?;
        add_ack(host, id, &until, &input.note)
    }
}
