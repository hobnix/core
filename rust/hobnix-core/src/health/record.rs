//! What a run of the health check leaves behind when it lists the problems (scripts/health-check.sh, after the problems and before the list):
//! the file of the times (`health-since`: since when each problem is open), the events `health.new` and `health.resolved` for the change of the
//! set, and the forgetting of the channels told about problems that are gone. Only where the file of the times can be written; never for a
//! test message, never for `--keys`.

use super::Problem;
use super::listing::parse_since;
use crate::Result;
use crate::system::Host;

/// Writes the file of the times, tells the events and prunes the memory of the channels told, for these problems at `now`.
///
/// The first run (no file of the times yet) only takes the baseline and tells no event. The events of resolved problems come in the order of
/// the keys, where the script's order is that of its hash table.
///
/// # Errors
/// What the files cannot be read; a write that fails is as it is in the script: the old files stay.
pub(super) fn record_run(host: &Host, problems: &[Problem], now: i64) -> Result<()> {
    let state = host.health_state();
    if !state.since_writable()? {
        return Ok(());
    }
    let existing = state.since_text()?;
    let since = existing.as_deref().map(parse_since).unwrap_or_default();
    if existing.is_some() {
        // best effort, as `event_emit`: a write that fails says nothing
        for problem in problems {
            if !since.contains_key(&problem.key) {
                drop(
                    host.scripts()
                        .emit_event("health.new", &problem.key, "", None, None),
                );
            }
        }
        for key in since.keys() {
            if !problems.iter().any(|problem| &problem.key == key) {
                drop(
                    host.scripts()
                        .emit_event("health.resolved", key, "", None, None),
                );
            }
        }
    }
    let lines = problems
        .iter()
        .map(|problem| {
            let first = since
                .get(&problem.key)
                .cloned()
                .unwrap_or_else(|| now.to_string());
            format!("{}\t{first}\n", problem.key)
        })
        .collect::<Vec<_>>()
        .concat();
    state.write_since(&lines)?;
    let keys: Vec<String> = problems.iter().map(|problem| problem.key.clone()).collect();
    host.notify_channels().prune_told(&keys)?;
    Ok(())
}

#[cfg(test)]
mod tests;
