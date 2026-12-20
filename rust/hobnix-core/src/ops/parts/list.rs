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
        let rows = part_rows(host)?;
        Ok(PartRows(
            rows.values().map(PartRow::line).collect::<String>(),
        ))
    }
}

/// What switches the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PartKind {
    /// An extension: `hs ext` switches it.
    Extension,
    /// A part of the core: a line in machine.toml.
    Part,
}

/// One part as `parts list` knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PartRow {
    /// The name of the folder.
    pub(crate) name: String,
    /// Whether it is on now.
    pub(crate) is_on: bool,
    /// An extension, which `hs ext` switches, or a part of the core.
    pub(crate) kind: PartKind,
    /// Whether it brings a NixOS module, so that a switch needs a rebuild.
    pub(crate) brings_module: bool,
    /// Whether it is switched by hand (the edge parts follow the role).
    pub(crate) is_switchable: bool,
    title: String,
}

impl PartRow {
    /// `name state kind nix switch title`, tab separated and ended by a newline.
    fn line(&self) -> String {
        let yes_no = |flag: bool| if flag { "yes" } else { "no" };
        [
            self.name.as_str(),
            if self.is_on { "on" } else { "off" },
            match self.kind {
                PartKind::Extension => "extension",
                PartKind::Part => "part",
            },
            yes_no(self.brings_module),
            yes_no(self.is_switchable),
            &self.title,
        ]
        .join("\t")
            + "\n"
    }
}

/// Every part by name: the first folder of a name that has a manifest counts.
pub(crate) fn part_rows(host: &Host) -> Result<BTreeMap<String, PartRow>> {
    let mut rows: BTreeMap<String, PartRow> = BTreeMap::new();
    for folder in host.parts().folders()? {
        let Some(manifest) = manifest_of(&folder) else {
            continue;
        };
        if !is_part_name(&folder.name) || rows.contains_key(&folder.name) {
            continue;
        }
        let is_on = is_on(&folder.name, host)?;
        let row = row_of(&folder, manifest, is_on);
        rows.insert(folder.name, row);
    }
    Ok(rows)
}

/// The text that describes the part: `capability.toml`, else `package.toml` of a capability package; None for any other folder.
fn manifest_of(folder: &PartFolder) -> Option<&str> {
    match folder.capability_toml.as_deref() {
        Some(text) => Some(text),
        None if is_capability_package(folder) => folder.package_toml.as_deref(),
        None => None,
    }
}

/// The row of a folder: the edge parts follow the role, so they are not switched by hand.
fn row_of(folder: &PartFolder, manifest: &str, is_on: bool) -> PartRow {
    let title = title_of(manifest).filter(|text| !text.is_empty());
    PartRow {
        name: folder.name.clone(),
        is_on,
        kind: if has_line(manifest, |line| assigns(line, "extension", "true")) {
            PartKind::Extension
        } else {
            PartKind::Part
        },
        brings_module: folder.has_module_file
            || has_line(manifest, |line| assigns(line, "module", "")),
        is_switchable: !folder.name.starts_with("edge-"),
        title: title
            .unwrap_or_else(|| folder.name.clone())
            .replace('\t', " "),
    }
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
