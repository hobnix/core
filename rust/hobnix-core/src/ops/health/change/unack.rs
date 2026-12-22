//! `health unack`: take the acknowledgement of a problem back.

use super::refusal::{HealthRefusal, check_id};
use super::{ChangeFacts, FILE_CHANGE, now};
use crate::health::{is_acked, listed};
use crate::ops::{
    Caller, Change, ChangeDeclaration, Declaration, Field, FieldKind, JobContext, Plan, Role,
    Target,
};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The operation `health unack`.
pub(crate) struct HealthUnack;

/// What to take back.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UnackInput {
    /// The key of the problem.
    pub(crate) id: String,
}

impl Change for HealthUnack {
    type Input = UnackInput;
    type Facts = ChangeFacts;
    const DECLARATION: Declaration = Declaration {
        name: "health unack",
        summary: "Take the acknowledgement of a health problem back",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = FILE_CHANGE;
    const FIELDS: &'static [Field] = &[Field {
        name: "id",
        kind: FieldKind::Text,
        help: "The key of the problem (hs health list-acks)",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &UnackInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(_input: &UnackInput) -> Option<String> {
        Some("health unack".to_string())
    }

    fn plan(input: &UnackInput, host: &Host) -> Result<Plan<ChangeFacts>> {
        let id = &input.id;
        if id.is_empty() {
            return Err(HealthRefusal::IdMissing.refused());
        }
        check_id(id).map_err(HealthRefusal::refused)?;
        let row = listed(host)?.into_iter().find(|row| &row.key == id);
        let Some(row) = row else {
            return Err(HealthRefusal::NotActive(id.clone()).refused());
        };
        if !row.is_acked {
            return Err(HealthRefusal::NotAcked(id.clone()).refused());
        }
        Ok(Plan {
            steps: vec!["the problem is reported and counted again".to_string()],
            notes: Vec::new(),
            confirm: None,
            facts: ChangeFacts {
                heading: format!("take back the acknowledgement of {id}"),
                command: format!("bash {} unack {id}", host.health_state().ack_script_path()?),
            },
        })
    }

    fn apply(input: &UnackInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let state = host.health_state();
        let id = &input.id;
        if !state.acks_writable()? {
            return Err(Error::refused(format!(
                "Cannot write {}: run it with sudo.",
                state.acks_path()?
            )));
        }
        if !is_acked(host, id, now(host)?)? {
            return Err(Error::refused(format!("{id} is not acknowledged.")));
        }
        job.step("take the acknowledgement back", None)?;
        let text = state.acknowledgements_text()?.unwrap_or_default();
        let mut records: Vec<&str> = text.split('\n').collect();
        if text.ends_with('\n') || text.is_empty() {
            records.pop();
        }
        let kept: String = records
            .into_iter()
            .filter(|record| record.split('\t').next().unwrap_or_default() != id)
            .map(|record| format!("{record}\n"))
            .collect::<Vec<_>>()
            .concat();
        // the event follows whether or not the rewrite worked, as in the script
        let _replaced = state.replace_acks(&kept)?;
        drop(host.scripts().emit_event(
            "health.unacked",
            id,
            &format!("Acknowledgement taken back by {}", state.actor()?),
            None,
            Some("{\"reason\":\"taken back\"}"),
        ));
        Ok(())
    }
}
