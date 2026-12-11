//! `instance list`: every instance with its state. The `hs sys ct list` lines are those of `list()` in scripts/manage-ct.sh,
//! byte for byte (tests/ct-list-rust.sh compares them).

use crate::Result;
use crate::ops::{
    Access, Caller, Declaration, Field, NoInput, Read, Resource, Role, SysLines, Target,
};
use crate::system::{Host, Instance, InstanceType};

/// The operation `instance list`.
pub(crate) struct InstanceList;

impl Read for InstanceList {
    type Input = NoInput;
    type Output = InstanceRows;

    const DECLARATION: Declaration = Declaration {
        name: "instance list",
        summary: "Instances with state, address, limits and use",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web, Caller::Timer],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        vec![Target {
            resource: Resource::Instances,
            access: Access::Reads,
        }]
    }

    fn read(_input: &NoInput, host: &Host) -> Result<InstanceRows> {
        Ok(InstanceRows(host.incus().instances()?))
    }
}

/// The instances, in the order of Incus.
pub(crate) struct InstanceRows(Vec<Instance>);

impl SysLines for InstanceRows {
    fn sys_lines(&self) -> String {
        self.0.iter().map(line).collect()
    }
}

/// What a column holds when there is no value.
const NO_VALUE: &str = "-";

/// One line: the columns of `["ct list"]` in docs/api/sys.toml, in that order. A column without a value is [`NO_VALUE`] (the
/// state stays empty, and docker is `false`); an empty text that Incus gives for another column stays empty.
fn line(instance: &Instance) -> String {
    let or_dash = |value: &Option<String>| value.as_deref().unwrap_or(NO_VALUE).to_string();
    let kind = match instance.instance_type {
        InstanceType::VirtualMachine => "vm",
        InstanceType::Container => "ct",
    };
    let has_pinned_mac = if instance.has_pinned_mac { "yes" } else { "no" };
    let last_snapshot = instance.last_snapshot_created_at.as_deref();
    let owner = instance.managed_by.as_deref().filter(|it| !it.is_empty());
    let columns: [String; 17] = [
        instance.name.clone(),
        kind.to_string(),
        instance.status.clone().unwrap_or_default(),
        or_dash(&instance.ipv4),
        or_dash(&instance.memory_limit),
        or_dash(&instance.cpu_limit),
        instance.is_autostart.to_string(),
        has_pinned_mac.to_string(),
        instance.nesting.clone().unwrap_or_else(|| "false".into()),
        or_dash(&instance.root_size),
        instance.snapshot_count.to_string(),
        first_characters(last_snapshot.unwrap_or(NO_VALUE), 10),
        instance.memory_usage.to_string(),
        instance.cpu_usage.to_string(),
        instance.bindings.to_string(),
        last_start(instance.last_used_at.as_deref()),
        owner.unwrap_or(NO_VALUE).to_string(),
    ];
    let escaped: Vec<String> = columns.iter().map(|column| escape(column)).collect();
    escaped.join("\t") + "\n"
}

/// Counted in characters, not bytes, as `jq` slices a text.
fn first_characters(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// Date and time of the last start, such as `2026-11-28 10:11:12`. Incus writes the year 1 for an instance that never started.
fn last_start(last_used_at: Option<&str>) -> String {
    let started = last_used_at.filter(|time| !time.is_empty() && !time.starts_with("0001"));
    started.map_or_else(
        || NO_VALUE.to_string(),
        |time| first_characters(time, 19).replacen('T', " ", 1),
    )
}

/// A column as `@tsv` of `jq` writes it: a character that would break the line is written with a backslash.
fn escape(column: &str) -> String {
    let mut escaped = String::with_capacity(column.len());
    for character in column.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '\t' => escaped.push_str("\\t"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\0' => escaped.push_str("\\0"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests;
