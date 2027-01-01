//! `pkg repos`: the package repositories as `hs sys pkg repos` prints them (`repo list` of `scripts/pkg_repo.py`): name, address, `signed` or
//! `unsigned`, `default` or `added`, tab separated. The lines are those of the script, byte for byte (tests/pkg-repos-rust.sh compares
//! them). Read only.

use crate::ops::{Caller, Declaration, Field, NoInput, Read, Role, SysLines, Target};
use crate::system::Host;
use crate::{Error, Result};
use toml::{Table, Value};

#[cfg(test)]
mod tests;

/// The operation `pkg repos`.
pub(crate) struct PkgRepos;

/// The lines, each ended by a newline.
pub(crate) struct RepositoryRows(String);

impl SysLines for RepositoryRows {
    fn sys_lines(&self) -> String {
        self.0.clone()
    }
}

/// One repository of the two lists.
pub(super) struct Repository {
    pub(super) name: String,
    pub(super) address: String,
    pub(super) unsigned: bool,
    pub(super) default: bool,
    pub(super) index: bool,
    /// The address of the signed index; None when the row has no text there.
    pub(super) index_address: Option<String>,
}

/// Python's truth of a value: what `if r.get("unsigned")` takes as set.
fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        None => false,
        Some(Value::Boolean(flag)) => *flag,
        Some(Value::Integer(number)) => *number != 0,
        Some(Value::Float(number)) => *number != 0.0,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Table(table)) => !table.is_empty(),
        Some(Value::Datetime(_)) => true,
    }
}

fn text(table: &Table, key: &str) -> Result<String> {
    match table.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(Error::failed(format!("a repository has no text {key}"))),
    }
}

/// The `[[repo]]` rows of a file. None for a text that is not there; `strict` makes a text that does not parse an error, as for the
/// default list (`defaults()` of `pkg_repo.py` does not catch it, `added()` does).
fn rows(file: Option<&str>, default: bool, strict: bool) -> Result<Vec<Repository>> {
    let Some(file) = file else {
        return Ok(Vec::new());
    };
    let table: Table = match file.parse() {
        Ok(table) => table,
        Err(error) if strict => {
            return Err(Error::failed(format!(
                "the list of repositories does not parse: {error}"
            )));
        }
        Err(_) => return Ok(Vec::new()),
    };
    let rows = match table.get("repo") {
        None => return Ok(Vec::new()),
        Some(Value::Array(rows)) => rows,
        Some(_) => return Err(Error::failed("repo in the list of repositories is no list")),
    };
    rows.iter()
        .map(|row| {
            let Value::Table(row) = row else {
                return Err(Error::failed("a repository is no table"));
            };
            Ok(Repository {
                name: text(row, "name")?,
                address: text(row, "url")?,
                unsigned: is_truthy(row.get("unsigned")),
                index: is_truthy(row.get("index")),
                index_address: row
                    .get("index")
                    .and_then(Value::as_str)
                    .filter(|address| !address.is_empty())
                    .map(str::to_string),
                default,
            })
        })
        .collect()
}

impl Read for PkgRepos {
    type Input = NoInput;
    type Output = RepositoryRows;

    const DECLARATION: Declaration = Declaration {
        name: "pkg repos",
        summary: "The package repositories: the defaults and the ones that were added",
        role: Role::Viewer,
        callers: &[Caller::Cli, Caller::Web],
    };
    const FIELDS: &'static [Field] = &[];

    fn targets(_input: &NoInput) -> Vec<Target> {
        Vec::new()
    }

    fn read(_input: &NoInput, host: &Host) -> Result<RepositoryRows> {
        let all = all(host)?;
        let mut lines = String::new();
        for repository in &all {
            let signed = if repository.unsigned {
                "unsigned"
            } else {
                "signed"
            };
            let from = if repository.default {
                "default"
            } else {
                "added"
            };
            lines.push_str(
                &[repository.name.as_str(), &repository.address, signed, from].join("\t"),
            );
            lines.push('\n');
        }
        Ok(RepositoryRows(lines))
    }
}

/// The added repositories, for a write: a list that does not parse is an error, so that it is never written over.
pub(super) fn added(host: &Host) -> Result<Vec<Repository>> {
    rows(
        host.packages().repositories()?.added.as_deref(),
        false,
        true,
    )
}

/// The text of `repos.toml` (`save_added` of `pkg_repo.py`).
pub(super) fn added_text(rows: &[Repository]) -> String {
    let quoted = |text: &str| serde_json::Value::from(text).to_string();
    rows.iter()
        .map(|row| {
            let unsigned = if row.unsigned {
                "unsigned = true\n"
            } else {
                ""
            };
            let index = row
                .index_address
                .as_ref()
                .map_or_else(String::new, |index| format!("index = {}\n", quoted(index)));
            let table = format!(
                "[[repo]]\nname = {}\nurl = {}\n{unsigned}{index}",
                quoted(&row.name),
                quoted(&row.address)
            );
            table + "\n"
        })
        .collect()
}

/// The names the default repositories took over: no added repository may use one of them.
pub(super) fn replaced_by(host: &Host, name: &str) -> Result<Option<String>> {
    let Some(file) = host.packages().repositories()?.defaults else {
        return Ok(None);
    };
    let table: Table = file.parse().map_err(|error| {
        Error::failed(format!("the list of repositories does not parse: {error}"))
    })?;
    let rows = table.get("repo").and_then(Value::as_array);
    Ok(rows.into_iter().flatten().find_map(|row| {
        let replaces = row.get("replaces")?.as_array()?;
        let is_replaced = replaces.iter().any(|old| old.as_str() == Some(name));
        is_replaced.then(|| row.get("name")?.as_str().map(str::to_string))?
    }))
}

/// A row for a repository that is being added: signed, read from its release tags.
pub(super) fn new_row(name: &str, address: &str) -> Repository {
    Repository {
        name: name.to_string(),
        address: address.to_string(),
        unsigned: false,
        default: false,
        index: false,
        index_address: None,
    }
}

/// Every repository, defaults first: `all()` of `pkg_repo.py`. A name keeps the place of its first row and the content of its last.
pub(super) fn all(host: &Host) -> Result<Vec<Repository>> {
    let files = host.packages().repositories()?;
    let mut all: Vec<Repository> = Vec::new();
    let listed = rows(files.defaults.as_deref(), true, true)?
        .into_iter()
        .chain(rows(files.added.as_deref(), false, false)?);
    for repository in listed {
        match all.iter_mut().find(|known| known.name == repository.name) {
            Some(known) => *known = repository,
            None => all.push(repository),
        }
    }
    Ok(all)
}
