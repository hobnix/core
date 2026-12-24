//! `pkg list`: every package as `hs sys pkg list` prints it (`list --all` of scripts/pkg.py): name, kind, version, the version that was
//! applied (`-` = never), audience and title, tab separated, one line each. The lines are those of the script, byte for byte
//! (tests/pkg-list-rust.sh compares them). Read only.

use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};
use toml::{Table, Value};

#[cfg(test)]
mod tests;

/// The operation `pkg list`.
pub(crate) struct PkgList;

/// The lines, each ended by a newline.
pub(crate) struct PackageRows(String);

impl SysLines for PackageRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// A key of a table that must be text: pkg.py joins the fields with `"\t".join`, which stops at anything else.
pub(super) fn text<'table>(
    table: &'table Table,
    key: &str,
    standard: Option<&'table str>,
) -> Result<&'table str> {
    match table.get(key) {
        Some(Value::String(text)) => Ok(text),
        None => standard.ok_or_else(|| Error::failed(format!("a package.toml has no {key}"))),
        Some(_) => Err(Error::failed(format!(
            "{key} of a package.toml is not text"
        ))),
    }
}

/// What `installed.toml` says was applied, by package name. A file that does not parse says nothing (`installed()` of pkg.py).
pub(super) fn applied(text: Option<&str>) -> Table {
    text.and_then(|text| text.parse::<Table>().ok())
        .and_then(|mut file| match file.remove("package") {
            Some(Value::Table(packages)) => Some(packages),
            _ => None,
        })
        .unwrap_or_default()
}

impl Read for PkgList {
    type Input = NoInput;
    type Output = PackageRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg list",
        summary: "Every package with its version and the version that was applied",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<PackageRows> {
        let record = applied(host.packages().installed()?.as_deref());
        let mut lines = String::new();
        for file in host.packages().manifests()? {
            let manifest: Table = file.text.parse().map_err(|error: toml::de::Error| {
                Error::failed(format!("{} does not parse: {error}", file.path))
            })?;
            let name = text(&manifest, "name", None)?;
            let have = match record.get(name) {
                None => "-",
                Some(Value::Table(entry)) => text(entry, "version", Some("-"))?,
                Some(_) => return Err(Error::failed("installed.toml is not as expected")),
            };
            let fields = [
                name,
                text(&manifest, "kind", None)?,
                text(&manifest, "version", None)?,
                have,
                text(&manifest, "audience", Some("generic"))?,
                text(&manifest, "title", Some(""))?,
            ];
            lines.push_str(&fields.join("\t"));
            lines.push('\n');
        }
        Ok(PackageRows(lines))
    }
}
