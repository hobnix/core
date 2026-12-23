//! `preset plan`: what applying a preset would do, the read of `hs sys preset plan apply <name>` (scripts/preset-change.sh `plan`): `status ok`,
//! the heading, a `step` for every option that is not set yet, a `note` for every one that is, and `long no`. A refusal carries its code
//! (scripts/lib/error-codes.tsv) as its cause. Nothing is written: `sys preset start` stays on the script.
//!
//! The rows of a preset come from its `[machine]` and `[settings]` tables, each key checked against `config/items.gen.json` (the same options
//! and stores as `config/schema.toml`, which `scripts/lib/schema_options.py` reads). Where the script prints the rows before a broken one and
//! goes on, this refuses the whole preset (`preset.unreadable`): a plan must not show half of what a start would do.

use super::{PresetFile, rows};
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fmt;
use toml::Table;

/// The operation `preset plan`.
pub(crate) struct PresetPlan;

/// What the plan is asked for: the words of the call, as they were typed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PresetPlanInput {
    /// `apply`.
    pub(crate) action: String,
    /// The name of the preset.
    pub(crate) name: String,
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
pub enum PresetRefusal {
    /// The action is not `apply` (`action.unknown`).
    ActionUnknown,
    /// No preset has this name (`preset.unknown`).
    Unknown,
    /// The preset has a key or a value that cannot be read (`preset.unreadable`).
    Unreadable,
    /// A write of the start failed; the options before it stay set (`preset.apply-failed`).
    ApplyFailed,
}

impl PresetRefusal {
    /// The code of the refusal.
    pub fn code(self) -> &'static str {
        match self {
            PresetRefusal::ActionUnknown => "action.unknown",
            PresetRefusal::Unknown => "preset.unknown",
            PresetRefusal::Unreadable => "preset.unreadable",
            PresetRefusal::ApplyFailed => "preset.apply-failed",
        }
    }

    pub(super) fn refused(self, reason: impl Into<String>) -> Error {
        Error::refused(reason.into()).because(self)
    }
}

impl fmt::Display for PresetRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for PresetRefusal {}

impl Read for PresetPlan {
    type Input = PresetPlanInput;
    type Output = PlanLines;

    const DECLARATION: Declaration = Declaration {
        name: "preset plan",
        summary: "What applying a preset would do",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "action",
            kind: FieldKind::Text,
            help: "apply",
            is_required: true,
            is_positional: true,
        },
        Field {
            name: "name",
            kind: FieldKind::Text,
            help: "The name of the preset",
            is_required: true,
            is_positional: true,
        },
    ];

    fn targets(_input: &PresetPlanInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &PresetPlanInput, host: &Host) -> Result<PlanLines> {
        let (title, rows) = load(host, &input.action, &input.name)?;
        let mut lines = format!("status\tok\nheading\tapply the preset {title}\n");
        let mut to_set = false;
        let mut machine = false;
        for row in &rows {
            if row.is_set(host)? {
                lines.push_str(&["note\t", &row.key, " is set already and is kept\n"].concat());
            } else {
                lines.push_str(&["step\tset ", &row.key, " = ", &row.value, "\n"].concat());
                to_set = true;
                machine |= row.in_machine;
            }
        }
        if !to_set {
            lines.push_str("note\teverything in this preset is set already\n");
        }
        if machine {
            lines.push_str("note\tmachine.toml changes; hs rebuild applies them\n");
        }
        lines.push_str("long\tno\n");
        Ok(PlanLines(lines))
    }
}

/// The longest name of a preset the script takes.
const LONGEST_NAME: usize = 41;

/// A name the script takes: `^[a-z0-9][a-z0-9-]{0,40}$`.
fn is_name(name: &str) -> bool {
    let mut letters = name.bytes();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && name.len() <= LONGEST_NAME
        && letters
            .all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == b'-')
}

/// The title and the rows of the preset, after the checks the script makes first: the action, the name, the file.
pub(super) fn load(host: &Host, action: &str, name: &str) -> Result<(String, Vec<rows::Row>)> {
    if action != "apply" {
        return Err(PresetRefusal::ActionUnknown.refused("unknown action (apply)"));
    }
    let unknown = || PresetRefusal::Unknown.refused(format!("No preset called '{name}'."));
    if !is_name(name) {
        return Err(unknown());
    }
    let file = host
        .presets()
        .files()?
        .into_iter()
        .find(|file: &PresetFile| file.name == name)
        .ok_or_else(unknown)?;
    let table: Table = file.text.parse().map_err(|_cause| unknown())?;
    let unreadable = || PresetRefusal::Unreadable.refused("the preset could not be read");
    let title = rows::title(&table, name).ok_or_else(unreadable)?;
    let rows = rows::rows(&table, host)?;
    Ok((title, rows))
}

#[cfg(test)]
mod tests;
