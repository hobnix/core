//! `health resume`: lift the pause of the bulk jobs and acknowledge what caused it.

use super::refusal::HealthRefusal;
use super::{ChangeFacts, FILE_CHANGE, add_ack};
use crate::ops::{
    Caller, Change, ChangeDeclaration, Declaration, Field, JobContext, NoInput, Plan, Role, Target,
};
use crate::system::Host;
use crate::{Error, Result};

/// The operation `health resume`.
pub(crate) struct HealthResume;

impl Change for HealthResume {
    type Input = NoInput;
    type Facts = ChangeFacts;
    const DECLARATION: Declaration = Declaration {
        name: "health resume",
        summary: "Lift the pause of the parity sync, the scrub and the cache mover",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const CHANGE: ChangeDeclaration = FILE_CHANGE;
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn row_key(_input: &NoInput) -> Option<String> {
        Some("health resume".to_string())
    }

    fn plan(_input: &NoInput, host: &Host) -> Result<Plan<ChangeFacts>> {
        if host.health_state().mitigation_marks()?.bulk_pause.is_none() {
            return Err(HealthRefusal::NothingPaused.refused());
        }
        Ok(Plan {
            steps: vec![
                "the parity sync, the scrub and the cache mover run again".to_string(),
                "acknowledge the problems that caused the pause, so the next health check does not pause again"
                    .to_string(),
            ],
            notes: vec!["Fix the cause first. Take an acknowledgement back on the Health page.".to_string()],
            confirm: None,
            facts: ChangeFacts {
                heading: "lift the pause of the bulk jobs".to_string(),
                command: format!("bash {} resume", host.health_state().ack_script_path()?),
            },
        })
    }

    fn apply(_input: &NoInput, job: &mut dyn JobContext, host: &Host) -> Result<()> {
        let state = host.health_state();
        let Some(pause) = state.mitigation_marks()?.bulk_pause else {
            // `Nothing is paused.` is a note and a success
            return Ok(());
        };
        let keys = pause
            .split('\n')
            .find_map(|line| line.strip_prefix("keys="))
            .unwrap_or_default();
        if !state.acks_writable()? {
            return Err(Error::refused(format!(
                "Cannot write {}: run it with sudo.",
                state.acks_path()?
            )));
        }
        job.step("acknowledge the causes and lift the pause", None)?;
        for key in keys.split(',').filter(|key| !key.is_empty()) {
            add_ack(host, key, "-", "")?;
        }
        state.lift_pause()?;
        Ok(())
    }
}
