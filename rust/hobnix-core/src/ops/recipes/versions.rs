//! `recipes versions`: the app recipes with the version the tree offers and the version the last run applied. The lines are those of
//! `--list` of scripts/recipes-versions.sh, byte for byte (tests/recipes-versions-rust.sh compares them).

use crate::Result;
use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use toml::Table;

/// The operation `recipes versions`.
pub(crate) struct RecipesVersions;

/// The lines, each ended by a newline.
pub(crate) struct VersionRows(String);

impl SysLines for VersionRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

impl Read for RecipesVersions {
    type Input = NoInput;
    type Output = VersionRows;

    const DECLARATION: Declaration = Declaration {
        name: "recipes versions",
        summary: "The app recipes with the version offered and the version applied",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<VersionRows> {
        let installed = host
            .recipes()
            .installed_text()?
            .and_then(|text| text.parse::<Table>().ok());
        let mut lines = String::new();
        for recipe in host.recipes().recipes()? {
            let available = recipe
                .package_toml
                .as_deref()
                .and_then(offered_version)
                .unwrap_or_else(|| "-".to_string());
            let applied = installed
                .as_ref()
                .and_then(|table| applied_version(table, &recipe.name))
                .unwrap_or_else(|| "-".to_string());
            let state = if available == "-" || applied == "-" {
                "unknown"
            } else if available == applied {
                "current"
            } else {
                "update"
            };
            lines.push_str(&[recipe.name.as_str(), &available, &applied, state].join("\t"));
            lines.push('\n');
        }
        Ok(VersionRows(lines))
    }
}

/// `sed -n '/^version *= *"/{s/^version *= *"\([^"]*\)".*/\1/p;q}'`: the first line that starts `version = "` decides; without a closing
/// quote, or with nothing inside, there is no version.
fn offered_version(package_toml: &str) -> Option<String> {
    let line = package_toml.split('\n').find_map(|line| {
        let rest = line.strip_prefix("version")?.trim_start_matches(' ');
        rest.strip_prefix('=')?
            .trim_start_matches(' ')
            .strip_prefix('"')
    })?;
    let (version, _) = line.split_once('"')?;
    (!version.is_empty()).then(|| version.to_string())
}

/// `pkg.py applied`, then the second field of the line of the name: the text up to a tab, never empty.
fn applied_version(installed: &Table, name: &str) -> Option<String> {
    let value = installed.get("package")?.get(name)?.get("applied")?;
    // a value that is no text is not a version here (the script prints Python's word for it; tests/recipes-versions-rust.sh)
    let text = value.as_str()?;
    let first = text.split('\t').next().unwrap_or("");
    (!first.is_empty()).then(|| first.to_string())
}
