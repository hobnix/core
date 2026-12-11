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
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(Error::failed(format!(
            "cannot read {}: {e}",
            path.display()
        ))),
    }
}

fn read_set(path: &Path) -> Result<BTreeSet<String>> {
    Ok(read_text(path)?
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

fn dash(field: &str) -> Option<&str> {
    (field != "-").then_some(field)
}

fn parse_known(line: &str) -> Option<(String, Known)> {
    let mut f = line.split('\t');
    let id = f.next().filter(|s| !s.is_empty())?;
    let instances = f.next()?;
    let last_ok = f.next()?;
    let result = f.next()?;
    if f.next().is_some() {
        return None;
    }
    let last_ok = match dash(last_ok) {
        Some(v) => Some(v.parse().ok()?),
        None => None,
    };
    let result = match result {
        "ok" => Some(true),
        "failed" => Some(false),
        "-" => None,
        _ => return None,
    };
    let instances = dash(instances)
        .map(|v| v.split(',').map(str::to_string).collect())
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
pub(super) fn read_known(s: &Settings) -> Result<BTreeMap<String, Known>> {
    let text = read_text(&s.state_dir.join(KNOWN))?;
    Ok(text.lines().filter_map(parse_known).collect())
}

pub(super) fn read_off(s: &Settings) -> Result<BTreeSet<String>> {
    read_set(&s.state_dir.join(OFF))
}

pub(super) fn read_lists(s: &Settings) -> Result<Lists> {
    Ok(Lists {
        in_backup: read_set(&s.state_dir.join(INSTANCES))?,
        off: read_off(s)?,
        known: read_known(s)?,
    })
}

/// Write to `<file>.tmp`, then rename: a reader never sees half a list.
fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let fail = |e: std::io::Error| Error::failed(format!("cannot write {}: {e}", path.display()));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(fail)?;
    }
    fs::write(&tmp, text).map_err(fail)?;
    fs::rename(&tmp, path).map_err(fail)
}

pub(super) fn write_off(s: &Settings, off: &BTreeSet<String>) -> Result<()> {
    let text = off.iter().fold(String::new(), |mut t, id| {
        t.push_str(id);
        t.push('\n');
        t
    });
    write_atomic(&s.state_dir.join(OFF), &text)
}

pub(super) fn write_known(s: &Settings, known: &BTreeMap<String, Known>) -> Result<()> {
    let mut text = String::new();
    for (id, k) in known {
        let instances = if k.instances.is_empty() {
            "-".to_string()
        } else {
            k.instances.join(",")
        };
        let last_ok = k.last_ok.map_or("-".to_string(), |v| v.to_string());
        let result = match k.result {
            Some(true) => "ok",
            Some(false) => "failed",
            None => "-",
        };
        text.push_str(&[id.as_str(), &instances, &last_ok, result].join("\t"));
        text.push('\n');
    }
    write_atomic(&s.state_dir.join(KNOWN), &text)
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::Tmp;
    use super::*;

    #[test]
    fn malformed_known_lines_are_skipped() {
        let tmp = Tmp::new();
        let s = tmp.settings();
        let text = "a/b\tct1,ct2\t100\tok\nbroken\nc/d\t-\t-\t-\ne/f\t-\tx\tok\ng/h\t-\t1\tmaybe\ni/j\t-\t1\tok\textra\n";
        fs::write(s.state_dir.join(KNOWN), text).unwrap();
        let known = read_known(&s).unwrap();
        assert_eq!(known.keys().collect::<Vec<_>>(), ["a/b", "c/d"]);
        let ab = known.get("a/b").unwrap();
        assert_eq!(ab.instances, ["ct1", "ct2"]);
        assert_eq!((ab.last_ok, ab.result), (Some(100), Some(true)));
        assert_eq!(known.get("c/d").unwrap().result, None);
    }

    #[test]
    fn writes_are_atomic_and_round_trip() {
        let tmp = Tmp::new();
        let s = tmp.settings();
        let mut known = BTreeMap::new();
        known.insert(
            "p/v".to_string(),
            Known {
                instances: vec!["x".into()],
                last_ok: Some(5),
                result: Some(false),
            },
        );
        write_known(&s, &known).unwrap();
        assert!(!s.state_dir.join("backup-volumes.tmp").exists());
        assert_eq!(read_known(&s).unwrap(), known);
        write_off(&s, &BTreeSet::from(["p/v".to_string()])).unwrap();
        assert!(!s.state_dir.join("backup-volumes-off.tmp").exists());
        assert_eq!(read_off(&s).unwrap().len(), 1);
    }

    #[test]
    fn absent_files_are_empty() {
        let tmp = Tmp::new();
        assert_eq!(read_lists(&tmp.settings()).unwrap(), Lists::default());
    }
}
