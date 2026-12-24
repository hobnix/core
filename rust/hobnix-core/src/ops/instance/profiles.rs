//! `instance profiles`: the network profiles an instance can be created on, one line each: name, network or bridge (`-` when it names none),
//! description. The lines are those of `--profiles` of scripts/manage-ct.sh (jq `@tsv`), byte for byte (tests/ct-profiles-rust.sh compares
//! them). A profile without a network card is no line. An Incus that does not answer is an error: the row then runs the script.

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;

/// The operation `instance profiles`.
pub(crate) struct InstanceProfiles;

/// The lines, each ended by a newline.
pub(crate) struct ProfileRows(String);

impl SysLines for ProfileRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// A field as jq `@tsv` writes it: a backslash, a tab, a newline and a carriage return are escaped.
pub(super) fn tsv_field(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' => written.push_str("\\\\"),
            '\t' => written.push_str("\\t"),
            '\n' => written.push_str("\\n"),
            '\r' => written.push_str("\\r"),
            other => written.push(other),
        }
    }
    written
}

impl Read for InstanceProfiles {
    type Input = NoInput;
    type Output = ProfileRows;

    const DECLARATION: Declaration = Declaration {
        name: "instance profiles",
        summary: "The network profiles an instance can be created on",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<ProfileRows> {
        let mut lines = String::new();
        for profile in host.incus_reads().profiles()? {
            let Some(nic) = profile.nic else {
                continue;
            };
            let network = nic
                .network
                .or(nic.parent)
                .unwrap_or_else(|| "-".to_string());
            // the script turns a tab or a newline of the description into a space before jq writes the field
            let description = profile
                .description
                .unwrap_or_else(|| "-".to_string())
                .replace(['\t', '\n'], " ");
            let fields = [
                tsv_field(&profile.name),
                tsv_field(&network),
                tsv_field(&description),
            ];
            lines.push_str(&fields.join("\t"));
            lines.push('\n');
        }
        Ok(ProfileRows(lines))
    }
}
