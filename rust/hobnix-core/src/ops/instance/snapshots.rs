//! `instance snapshots`: the snapshots of one instance, one line each: name, date and time to the minute. The lines are those of
//! `<ct> --snapshots` of scripts/manage-ct.sh (jq `@tsv`), byte for byte (tests/ct-snapshots-rust.sh compares them). An instance that
//! does not exist, or an Incus that does not answer, is an error and the row then runs the script, which says so in words.

use super::profiles::tsv_field;
use crate::Result;
use crate::locks::InstanceName;
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::Host;
use serde::{Deserialize, Serialize};

/// The operation `instance snapshots`.
pub(crate) struct InstanceSnapshots;

/// Which instance.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SnapshotsInput {
    /// The instance.
    pub(crate) instance: InstanceName,
}

/// The lines, each ended by a newline.
pub(crate) struct SnapshotRows(String);

impl SysLines for SnapshotRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// `.created_at | .[0:16] | sub("T"; " ")`: the first sixteen characters, the first `T` a space.
fn minute_of(created_at: &str) -> String {
    let kept: String = created_at.chars().take(16).collect();
    kept.replacen('T', " ", 1)
}

impl Read for InstanceSnapshots {
    type Input = SnapshotsInput;
    type Output = SnapshotRows;

    const DECLARATION: Declaration = Declaration {
        name: "instance snapshots",
        summary: "The snapshots of an instance",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "instance",
        kind: FieldKind::Text,
        help: "The instance",
        is_required: true,
        is_positional: true,
    }];

    fn targets(_input: &SnapshotsInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &SnapshotsInput, host: &Host) -> Result<SnapshotRows> {
        let name = String::from(input.instance.clone());
        let mut lines = String::new();
        for snapshot in host.incus_reads().snapshots(&name)? {
            // `.name | sub(".*/"; "")`: what follows the last slash
            let short = snapshot.name.rsplit('/').next().unwrap_or_default();
            lines.push_str(&tsv_field(short));
            lines.push('\t');
            lines.push_str(&tsv_field(&minute_of(&snapshot.created_at)));
            lines.push('\n');
        }
        Ok(SnapshotRows(lines))
    }
}
