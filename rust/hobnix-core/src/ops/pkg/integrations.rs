//! `pkg integrations`: what the packages that are there offer to each other through `[integrations.<name>]` of their package.toml
//! (`rows` of `scripts/lib/pkg_integrations.py`, `hs sys pkg integrations`). The lines are those of the script
//! (tests/pkg-integrations-rust.sh compares them): `package integration source api_url key_state extra key_header`, an empty field is `-`.
//! A key file is only looked at, never opened.

use crate::ops::parts::part_rows;
use crate::ops::recipes::installed_names;
use crate::ops::{Caller, Declaration, Field, FieldKind, Read, Role, SysLines, Target};
use crate::secrets::VaultState;
use crate::system::{Host, TokenFile};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use toml::{Table, Value as Toml};

mod address;
mod offer;

#[cfg(test)]
mod tests;

use address::Addresses;
use offer::{Offer, offers};

/// The operation `pkg integrations`.
pub(crate) struct PkgIntegrations;

/// Which integration to keep.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IntegrationsInput {
    /// The name of one integration; none or empty is all.
    #[serde(default)]
    pub(crate) name: Option<String>,
}

/// The lines, each ended by a newline.
pub(crate) struct IntegrationRows(String);

impl SysLines for IntegrationRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// The recipes that are installed and the capabilities that are on.
fn available(host: &Host) -> Result<BTreeSet<String>> {
    let mut names = installed_names(host)?;
    names.extend(
        part_rows(host)?
            .into_values()
            .filter(|row| row.is_on)
            .map(|row| row.name),
    );
    Ok(names)
}

/// The manifests that count, as `manifests(identity=True)` of pkg.py gives them: the name is the folder name, and the first one wins.
fn manifests(host: &Host) -> Result<Vec<(String, Table)>> {
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for file in host.packages().manifests()? {
        let manifest: Table = file.text.parse().map_err(|error: toml::de::Error| {
            Error::failed(format!("{} does not parse: {error}", file.path))
        })?;
        let folder = Path::new(&file.path)
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str());
        let Some(name) = folder else { continue };
        if manifest.get("name").and_then(Toml::as_str) == Some(name)
            && seen.insert(name.to_string())
        {
            found.push((name.to_string(), manifest));
        }
    }
    Ok(found)
}

/// `ok`, `locked` or `missing` (`secret_state` of scripts/lib/secret.sh), `-` without a key file.
fn key_state(host: &Host, key_file: &str) -> &'static str {
    if key_file == "-" {
        return "-";
    }
    match host.packages().key_file(key_file) {
        TokenFile::Present => "ok",
        TokenFile::Dangling
            if VaultState::from_usage(&host.scripts().vault_usage()) == VaultState::Closed =>
        {
            "locked"
        }
        TokenFile::Dangling | TokenFile::Absent => "missing",
    }
}

fn rows(host: &Host, only: Option<&str>) -> Result<String> {
    let on = available(host)?;
    let mut addresses = Addresses::default();
    let mut found: Vec<Offer> = Vec::new();
    for (name, manifest) in manifests(host)? {
        if on.contains(&name) {
            found.extend(offers(host, &mut addresses, &name, &manifest, only));
        }
    }
    found.sort();
    Ok(found
        .iter()
        .map(|offer| {
            let fields = [
                offer.package.as_str(),
                &offer.integration,
                &offer.source,
                &offer.api_url,
                key_state(host, &offer.key_file),
                &offer.extra,
                &offer.key_header,
            ];
            [&fields.join("\t"), "\n"].concat()
        })
        .collect())
}

impl Read for PkgIntegrations {
    type Input = IntegrationsInput;
    type Output = IntegrationRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg integrations",
        summary: "What the packages that are there offer to each other, and whether each key can be read",
        role: Role::Admin,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[Field {
        name: "name",
        kind: FieldKind::Text,
        help: "Keep one integration",
        is_required: false,
        is_positional: true,
    }];

    fn targets(_input: &IntegrationsInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(input: &IntegrationsInput, host: &Host) -> Result<IntegrationRows> {
        let only = input.name.as_deref().filter(|name| !name.is_empty());
        rows(host, only).map(IntegrationRows)
    }
}
