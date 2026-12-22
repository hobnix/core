//! `state problems`: what the state database knows to be wrong, as `hs sys state problems` prints it (`problems` of scripts/state-db.py): a
//! disk that is missing or getting worse, a disk the daily SMART check rates `watch` or `failing`, a collector that stopped and a daily check
//! that did not run. One line for each, key and text, tab separated. The lines are those of the script, byte for byte
//! (tests/state-problems-rust.sh compares them). Read only.

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;

#[cfg(test)]
mod tests;

/// The operation `state problems`.
pub(crate) struct StateProblems;

/// The lines, each ended by a newline.
pub(crate) struct ProblemRows(String);

impl SysLines for ProblemRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// `label(model, serial)`: the model (`disk` without one), and the serial number unless it is `dev:<name>`.
fn label(model: Option<&str>, serial: &str) -> String {
    let model = model.filter(|model| !model.is_empty()).unwrap_or("disk");
    if serial.is_empty() || serial.starts_with("dev:") {
        model.to_string()
    } else {
        format!("{model} (S/N {serial})")
    }
}

/// What python prints for a column that may be empty: `None`.
fn shown(text: Option<&str>) -> &str {
    text.unwrap_or("None")
}

/// `num(s)`: a whole number made of digits only, else None.
fn number(text: Option<&String>) -> Option<i64> {
    let text = text?.trim();
    (!text.is_empty() && text.chars().all(|character| character.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

impl Read for StateProblems {
    type Input = NoInput;
    type Output = ProblemRows;

    const DECLARATION: Declaration = Declaration {
        name: "state problems",
        summary: "What the state database knows to be wrong: disks that are missing or getting worse, a collector that stopped",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<ProblemRows> {
        let Some(state) = host.state_db().disk_state()? else {
            return Ok(ProblemRows(String::new()));
        };
        let now = host.health_state().check_seconds()?;
        let mut rows: Vec<String> = Vec::new();
        for disk in &state.disks {
            let name = label(disk.model.as_deref(), &disk.serial);
            if disk.state.as_deref() == Some("missing") {
                let when = host
                    .state_db()
                    .local_day(disk.last_seen.unwrap_or_default())?;
                rows.push(format!(
                    "disk:{serial}:missing\tdisk {name} is missing since {when} (it was {dev}). Gone for good? Run: hs disk {serial} forget\n",
                    serial = disk.serial,
                    dev = shown(disk.dev.as_deref()),
                ));
            } else if disk.worse && !state.based.contains(&disk.serial) {
                rows.push(format!(
                    "disk:{serial}:worse\tdisk {name} is getting worse: {note}. Details: hs disk {dev} health\n",
                    serial = disk.serial,
                    note = shown(disk.note.as_deref()),
                    dev = shown(disk.dev.as_deref()),
                ));
            }
        }
        for rated in &state.rated {
            if rated.state.as_deref() == Some("missing") {
                continue;
            }
            let name = label(rated.model.as_deref(), &rated.serial);
            let (note, dev) = (shown(rated.note.as_deref()), shown(rated.dev.as_deref()));
            if rated.level == "failing" {
                rows.push(format!(
                    "disk:{serial}:smart-failing\tdisk {name} got worse since the last daily SMART check: {note}. Replace it soon. Details: hs disk {dev} health\n",
                    serial = rated.serial,
                ));
            } else {
                rows.push(format!(
                    "disk:{serial}:smart-watch\tdisk {name} changed since the last daily SMART check: {note}. Details: hs disk baseline\n",
                    serial = rated.serial,
                ));
            }
        }
        if let Some(collected) = number(state.meta.get("collect_time"))
            && now - collected > state.collector_stale
        {
            rows.push(format!(
                "state:stale\tthe disk inventory was not updated for {} minutes. Check: systemctl status hs-state-collect hs-deck-status\n",
                (now - collected).div_euclid(60)
            ));
        }
        if let Some(checked) = number(state.meta.get("baseline_time"))
            && now - checked > state.baseline_stale
        {
            rows.push(format!(
                "smart:stale\tthe daily SMART check has not run for {} days. Check: systemctl status hs-smart-baseline\n",
                (now - checked).div_euclid(86_400)
            ));
        }
        Ok(ProblemRows(rows.concat()))
    }
}
