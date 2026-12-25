//! `--rules <instance>` of scripts/backup.sh: which parts of an instance are in the backup, from `backup-rules/<instance>` and
//! `backup-dump/<instance>` in the state folder. The lines are the contract of `hs sys backup rules <ct>`; the details of
//! scripts/lib/backup-rules.sh are kept, quirks included.

use super::listing::read_limited;
use crate::system::Host;
use crate::{Error, Result};
use std::path::{Path, PathBuf};

/// Where a dump of an instance is written inside it.
const DUMP_PATH: &str = "/var/backups/hs";

/// What the read needs, all of it resolved by the caller.
#[derive(Debug, Clone)]
pub struct RulesSettings {
    /// The state folder.
    pub state_dir: PathBuf,
    /// The folder of the root file systems, `<incus_root>/<instance>/rootfs`.
    pub incus_root: PathBuf,
    /// The instance.
    pub instance: String,
}

/// `^[A-Za-z0-9][A-Za-z0-9._-]*$`: the name is a part of a path.
fn is_instance_name(name: &str) -> bool {
    name.bytes()
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

/// The arguments of the lines `<kind> <argument>`. A last line without a line end is left out, as the `read` loop of the shell does.
fn arguments<'a>(rules: &'a [u8], kind: &'a [u8]) -> impl Iterator<Item = &'a [u8]> {
    rules
        .split_inclusive(|byte| *byte == b'\n')
        .filter_map(move |line| line.strip_suffix(b"\n")?.strip_prefix(kind))
        .filter(|argument| !argument.is_empty())
}

/// Whether the dump descriptor holds a line that is neither blank nor a comment.
fn has_dump_command(descriptor: &[u8]) -> bool {
    descriptor.split(|byte| *byte == b'\n').any(|line| {
        line.iter()
            .find(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c))
            .is_some_and(|first| *first != b'#')
    })
}

fn text(argument: &[u8]) -> Result<&str> {
    std::str::from_utf8(argument)
        .map_err(|error| Error::failed(format!("a backup rule is not UTF-8 text: {error}")))
}

/// The bytes of `path` inside the instance, or `-` when it is not there or cannot be measured.
fn size(host: &Host, settings: &RulesSettings, path: &str) -> Result<String> {
    let mut full = settings.incus_root.clone().into_os_string();
    full.push("/");
    full.push(&settings.instance);
    full.push("/rootfs");
    full.push(path);
    let full = Path::new(&full);
    if !full.exists() {
        return Ok("-".to_string());
    }
    let bytes = host.folder_sizes().apparent_bytes(full)?;
    Ok(bytes.map_or_else(|| "-".to_string(), |count| count.to_string()))
}

/// The lines: `partial`, then every `include` with its size, every `exclude`, and the `dump` of a partial backup.
///
/// # Errors
/// Refused for a name that is no instance name; failed when a file is over its size limit or a rule is not text.
pub fn rules_lines(host: &Host, settings: &RulesSettings) -> Result<Vec<String>> {
    if !is_instance_name(&settings.instance) {
        return Err(Error::refused("not the name of an instance".to_string()));
    }
    let state = &settings.state_dir;
    let rules =
        read_limited(&state.join("backup-rules").join(&settings.instance))?.unwrap_or_default();
    let is_partial = rules
        .split(|byte| *byte == b'\n')
        .any(|line| line.starts_with(b"include "));
    let mut lines = vec![format!(
        "partial\t{}",
        if is_partial { "yes" } else { "no" }
    )];
    for argument in arguments(&rules, b"include ") {
        let path = text(argument)?;
        lines.push(format!("include\t{path}\t{}", size(host, settings, path)?));
    }
    for argument in arguments(&rules, b"exclude ") {
        lines.push(format!("exclude\t{}\t-", text(argument)?));
    }
    let descriptor = read_limited(&state.join("backup-dump").join(&settings.instance))?;
    if is_partial && descriptor.is_some_and(|content| has_dump_command(&content)) {
        let bytes = size(host, settings, DUMP_PATH)?;
        lines.push(format!("dump\t{DUMP_PATH}\t{bytes}"));
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(rules: &'a [u8], kind: &'a [u8]) -> Vec<&'a [u8]> {
        arguments(rules, kind).collect()
    }

    #[test]
    fn only_whole_lines_of_the_kind_are_arguments() {
        let rules = b"# note\ninclude /a b\nexclude *.tmp\ninclude \ninclude /last";
        assert_eq!(found(rules, b"include "), [b"/a b".as_slice()]);
        assert_eq!(found(rules, b"exclude "), [b"*.tmp".as_slice()]);
    }

    #[test]
    fn a_dump_needs_a_command() {
        assert!(!has_dump_command(b""));
        assert!(!has_dump_command(b"\n  \n # pg_dump\n"));
        assert!(has_dump_command(b"# db\n  pg_dumpall\n"));
    }

    #[test]
    fn a_name_that_leaves_the_folder_is_no_instance() {
        assert!(is_instance_name("web-1.a_b"));
        for name in ["", "..", "-x", "a/b", "a;b"] {
            assert!(!is_instance_name(name), "{name}");
        }
    }
}
