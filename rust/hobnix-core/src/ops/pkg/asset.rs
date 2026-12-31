//! `pkg asset`: the bytes of the icon or a screenshot of a package, from its newest verified release (`asset` of `scripts/pkg_repo.py`, `hs sys
//! pkg asset <name> <file>`). Only the files the manifest names are served, each with a size limit; an icon that could run or load something is
//! refused. The bytes are those of the script (tests/pkg-asset-rust.sh compares them). Read only.

use super::verified::verified_package;
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use toml::Value as Toml;

mod svg;

#[cfg(test)]
mod tests;

/// The largest icon that is served.
const ICON_LIMIT: usize = 20 * 1024;
/// The largest screenshot that is served.
const PICTURE_LIMIT: usize = 300 * 1024;

/// The operation `pkg asset`.
pub(crate) struct PkgAsset;

/// Which file of which package.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AssetInput {
    /// The name of the package.
    pub(crate) name: String,
    /// The file as the manifest names it.
    pub(crate) file: String,
    /// The repository; empty is as none.
    #[serde(default)]
    pub(crate) repo: Option<String>,
}

/// The bytes of the file; not lines.
pub(crate) struct AssetBytes(Vec<u8>);

impl SysLines for AssetBytes {
    fn sys_lines(&self) -> String {
        String::new()
    }

    fn raw_bytes(&self) -> Option<&[u8]> {
        Some(&self.0)
    }
}

/// `[A-Za-z0-9._/-]+\.(png|webp)`.
fn is_picture(file: &str) -> bool {
    let stem = file
        .strip_suffix(".png")
        .or_else(|| file.strip_suffix(".webp"));
    stem.is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._/-".contains(&byte))
    })
}

impl Read for PkgAsset {
    type Input = AssetInput;
    type Output = AssetBytes;

    const DECLARATION: Declaration = Declaration {
        name: "pkg asset",
        summary: "The bytes of the icon or a screenshot of a package",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[
        Field {
            name: "name",
            help: "the name of the package",
            is_required: true,
            is_positional: true,
            kind: FieldKind::Text,
        },
        Field {
            name: "file",
            help: "a file as the manifest names it",
            is_required: true,
            is_positional: true,
            kind: FieldKind::Text,
        },
        Field {
            name: "repo",
            help: "the repository, when more than one has the package",
            is_required: false,
            is_positional: false,
            kind: FieldKind::Text,
        },
    ];

    fn targets(_input: &AssetInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &AssetInput, host: &Host) -> Result<AssetBytes> {
        let (name, file) = (input.name.as_str(), input.file.as_str());
        let repo = input.repo.as_deref().filter(|repo| !repo.is_empty());
        let package = verified_package(host, name, repo)?;
        let icon = package
            .manifest
            .get("icon")
            .and_then(Toml::as_str)
            .unwrap_or("");
        let is_icon = file == icon && !icon.starts_with("ph:");
        let is_screenshot = package
            .manifest
            .get("screenshots")
            .and_then(Toml::as_array)
            .is_some_and(|shots| shots.iter().any(|shot| shot.as_str() == Some(file)));
        if file.is_empty() || !(is_icon || is_screenshot) {
            return Err(Error::refused(format!(
                "{name} has no store file {file} (the icon and the screenshots of its package.toml are served)"
            )));
        }
        let limit = if file == icon {
            ICON_LIMIT
        } else {
            PICTURE_LIMIT
        };
        let data = package.file(host, file, Some(limit))?;
        if file == icon {
            if file.strip_suffix(".svg").is_none() {
                return Err(Error::refused(format!(
                    "{name}: the icon {file} is not an svg file"
                )));
            }
            if let Some(why) = svg::problem(&String::from_utf8_lossy(&data))? {
                return Err(Error::refused(format!("{name}: the icon {file} {why}")));
            }
        } else if !is_picture(file) {
            return Err(Error::refused(format!(
                "{name}: {file} is not a png or webp picture"
            )));
        }
        Ok(AssetBytes(data))
    }
}
