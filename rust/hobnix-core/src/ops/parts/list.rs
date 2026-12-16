//! `parts list`: the optional parts of this machine with their state. The lines are those of `--list` of scripts/parts.sh, byte for byte
//! (tests/parts-list-rust.sh compares them, with the sort of the shell in the C locale).

use super::{assigns, has_line, is_capability_package, is_part_name};
use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::{Host, Overlay, PartFolder};
use std::collections::BTreeMap;

/// The operation `parts list`.
pub(crate) struct PartsList;

/// The lines, each ended by a newline.
pub(crate) struct PartRows(String);

impl SysLines for PartRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for PartsList {
    type Input = NoInput;
    type Output = PartRows;

    const DECLARATION: Declaration = Declaration {
        name: "parts list",
        summary: "The optional parts of this server and whether each is on",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<PartRows> {
        let mut rows: BTreeMap<String, String> = BTreeMap::new();
        for folder in host.parts().folders()? {
            let Some(manifest) = manifest_of(&folder) else {
                continue;
            };
            // the first folder of a name counts
            if !is_part_name(&folder.name) || rows.contains_key(&folder.name) {
                continue;
            }
            let state = if is_on(&folder.name, host)? {
                "on"
            } else {
                "off"
            };
            let row = columns(&folder, manifest, state);
            rows.insert(folder.name, row);
        }
        Ok(PartRows(rows.into_values().collect()))
    }
}

/// The text that describes the part: `capability.toml`, else `package.toml` of a capability package; None for any other folder.
fn manifest_of(folder: &PartFolder) -> Option<&str> {
    match folder.capability_toml.as_deref() {
        Some(text) => Some(text),
        None if is_capability_package(folder) => folder.package_toml.as_deref(),
        None => None,
    }
}

/// `name state kind nix switch title`, tab separated: the edge parts follow the role, so no switch.
fn columns(folder: &PartFolder, manifest: &str, state: &str) -> String {
    let is_extension = has_line(manifest, |line| assigns(line, "extension", "true"));
    let brings_module =
        folder.has_module_file || has_line(manifest, |line| assigns(line, "module", ""));
    let name = folder.name.as_str();
    let title = title_of(manifest).filter(|text| !text.is_empty());
    let fields = [
        name,
        state,
        if is_extension { "extension" } else { "part" },
        if brings_module { "yes" } else { "no" },
        if name.starts_with("edge-") {
            "no"
        } else {
            "yes"
        },
        &title.unwrap_or_else(|| name.to_string()).replace('\t', " "),
    ];
    fields.join("\t") + "\n"
}

/// `sed -n 's/^title[[:space:]]*=[[:space:]]*"\(.*\)"[[:space:]]*$/\1/p' | head -n 1`: the text between the first quote and the last one
/// of the first line that is a `title`.
fn title_of(manifest: &str) -> Option<String> {
    manifest.split('\n').find_map(|line| {
        let value = line
            .strip_prefix("title")?
            .trim_start_matches(char::is_whitespace)
            .strip_prefix('=')?
            .trim_start_matches(char::is_whitespace)
            .strip_prefix('"')?
            .trim_end_matches(char::is_whitespace);
        value.strip_suffix('"').map(str::to_string)
    })
}

/// `capability_on` of scripts/lib/capability.sh: switched off at once wins; then the file of the built system and the list switched on at
/// once; then a runtime setting that implies it and is neither empty nor `false` nor `0`.
pub(crate) fn is_on(name: &str, host: &Host) -> Result<bool> {
    let parts = host.parts();
    let lists =
        |text: Option<String>| text.is_some_and(|text| text.split('\n').any(|line| line == name));
    if lists(parts.overlay(Overlay::Off)?) {
        return Ok(false);
    }
    if lists(parts.built_capabilities()?) || lists(parts.overlay(Overlay::On)?) {
        return Ok(true);
    }
    for row in parts.switches()?.iter().filter(|row| row.name == name) {
        for key in &row.settings {
            let value = parts.setting(key)?;
            if value.is_some_and(|text| !matches!(text.as_str(), "" | "false" | "0")) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
