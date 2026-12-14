//! The lists in the state folder: instances in the backup, volumes switched off, volumes known to be in.

use super::Settings;
use crate::{Error, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

const INSTANCES: &str = "backup-instances";
const OFF: &str = "backup-volumes-off";
const KNOWN: &str = "backup-volumes";

/// What the last run knew of a volume.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Known {
    pub instances: Vec<String>,
    pub last_ok: Option<i64>,
    pub result: Option<bool>,
}

/// The three lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Lists {
    pub in_backup: BTreeSet<String>,
    pub off: BTreeSet<String>,
    pub known: BTreeMap<String, Known>,
}

fn read_text(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(Error::failed(format!(
            "cannot read {}: {error}",
            path.display()
        ))),
    }
}

fn read_set(path: &Path) -> Result<BTreeSet<String>> {
    Ok(read_text(path)?
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect())
}

fn dash(field: &str) -> Option<&str> {
    (field != "-").then_some(field)
}

fn parse_known(line: &str) -> Option<(String, Known)> {
    let mut fields = line.split('\t');
    let id = fields.next().filter(|field| !field.is_empty())?;
    let instances = fields.next()?;
    let last_ok = fields.next()?;
    let result = fields.next()?;
    if fields.next().is_some() {
        return None;
    }
    let last_ok = match dash(last_ok) {
        Some(number) => Some(number.parse().ok()?),
        None => None,
    };
    let result = match result {
        "ok" => Some(true),
        "failed" => Some(false),
        "-" => None,
        _ => return None,
    };
    let instances = dash(instances)
        .map(|list| list.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    Some((
        id.to_string(),
        Known {
            instances,
            last_ok,
            result,
        },
    ))
}

/// The known list; a malformed line is skipped.
pub(super) fn read_known(settings: &Settings) -> Result<BTreeMap<String, Known>> {
    let text = read_text(&settings.state_dir.join(KNOWN))?;
    Ok(text.lines().filter_map(parse_known).collect())
}

pub(super) fn read_off(settings: &Settings) -> Result<BTreeSet<String>> {
    read_set(&settings.state_dir.join(OFF))
}

pub(super) fn read_lists(settings: &Settings) -> Result<Lists> {
    Ok(Lists {
        in_backup: read_set(&settings.state_dir.join(INSTANCES))?,
        off: read_off(settings)?,
        known: read_known(settings)?,
    })
}

/// Write to `<file>.tmp`, then rename: a reader never sees half a list.
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let fail =
        |error: std::io::Error| Error::failed(format!("cannot write {}: {error}", path.display()));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(fail)?;
    }
    fs::write(&tmp, text).map_err(fail)?;
    fs::rename(&tmp, path).map_err(fail)
}

pub(super) fn write_off(settings: &Settings, off: &BTreeSet<String>) -> Result<()> {
    let text = off.iter().fold(String::new(), |mut text, id| {
        text.push_str(id);
        text.push('\n');
        text
    });
    write_atomic(&settings.state_dir.join(OFF), &text)
}

pub(super) fn write_known(settings: &Settings, known: &BTreeMap<String, Known>) -> Result<()> {
    let mut text = String::new();
    for (id, entry) in known {
        let instances = if entry.instances.is_empty() {
            "-".to_string()
        } else {
            entry.instances.join(",")
        };
        let last_ok = entry
            .last_ok
            .map_or("-".to_string(), |stamp| stamp.to_string());
        let result = match entry.result {
            Some(true) => "ok",
            Some(false) => "failed",
            None => "-",
        };
        text.push_str(&[id.as_str(), &instances, &last_ok, result].join("\t"));
        text.push('\n');
    }
    write_atomic(&settings.state_dir.join(KNOWN), &text)
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::Tmp;
    use super::*;

    #[test]
    fn malformed_known_lines_are_skipped() {
        let tmp = Tmp::new();
        let settings = tmp.settings();
        let text = "a/b\tct1,ct2\t100\tok\nbroken\nc/d\t-\t-\t-\ne/f\t-\tx\tok\ng/h\t-\t1\tmaybe\ni/j\t-\t1\tok\textra\n";
        fs::write(settings.state_dir.join(KNOWN), text).unwrap();
        let known = read_known(&settings).unwrap();
        assert_eq!(known.keys().collect::<Vec<_>>(), ["a/b", "c/d"]);
        let ab = known.get("a/b").unwrap();
        assert_eq!(ab.instances, ["ct1", "ct2"]);
        assert_eq!((ab.last_ok, ab.result), (Some(100), Some(true)));
        assert_eq!(known.get("c/d").unwrap().result, None);
    }

    #[test]
    fn writes_are_atomic_and_round_trip() {
        let tmp = Tmp::new();
        let settings = tmp.settings();
        let mut known = BTreeMap::new();
        known.insert(
            "p/v".to_string(),
            Known {
                instances: vec!["x".into()],
                last_ok: Some(5),
                result: Some(false),
            },
        );
        write_known(&settings, &known).unwrap();
        assert!(!settings.state_dir.join("backup-volumes.tmp").exists());
        assert_eq!(read_known(&settings).unwrap(), known);
        write_off(&settings, &BTreeSet::from(["p/v".to_string()])).unwrap();
        assert!(!settings.state_dir.join("backup-volumes-off.tmp").exists());
        assert_eq!(read_off(&settings).unwrap().len(), 1);
    }

    #[test]
    fn absent_files_are_empty() {
        let tmp = Tmp::new();
        assert_eq!(read_lists(&tmp.settings()).unwrap(), Lists::default());
    }
}
