//! The signed index of a repository: downloaded beside the kept one, checked (signature, schema, name), refused when its serial goes
//! back, written to the serial floor and swapped in. Then the clone gets the commits the index names.

use super::super::{CatalogFiles, Verdict};
use super::{RemoteRepository, Synced, download, git, index_folder, lock, write_failure};
use crate::auth::hex;
use crate::jobs::timestamp::days_from_civil;
use crate::system::error::SystemError;
use crate::system::package_folder::remove_all;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// An expired index keeps working; the warning starts this long after it expired.
const GRACE_DAYS: i64 = 7;
/// A folder of the cache that was made or read this recently may be in use.
const CACHE_KEEP_SECONDS: u64 = 600;

pub(super) fn fetch(
    files: &CatalogFiles,
    repository: &RemoteRepository,
    address: &str,
) -> Result<Verdict<Synced>, SystemError> {
    let name = &repository.described.name;
    let _held = match lock(files, name)? {
        Verdict::Accepted(held) => held,
        Verdict::Refused(reason) => return Ok(Verdict::Refused(reason)),
    };
    let folder = index_folder(files, name);
    let new = folder.join(".new");
    remove_all(&new);
    fs::create_dir_all(&new).map_err(|error| write_failure(&new, error))?;
    let accepted = keep(files, repository, address, &new);
    remove_all(&new);
    let document = match accepted? {
        Verdict::Accepted(document) => document,
        Verdict::Refused(reason) => return Ok(Verdict::Refused(reason)),
    };
    let mut warnings = Vec::new();
    prune_cache(files, name, &document);
    if let Some(expired) = expired_since(&document) {
        warnings.push(format!("the index of {name} expired on {expired}"));
    }
    let clone = files.state.join("repos").join(name);
    if let Verdict::Refused(reason) = git::update_clone(files, &clone, &repository.url)? {
        return Ok(Verdict::Refused(reason));
    }
    warnings.extend(fetch_commits(files, repository, &clone, &document)?);
    let serial = document.get("serial").and_then(Value::as_u64).unwrap_or(0);
    Ok(Verdict::Accepted(Synced {
        tag: format!("serial-{serial}"),
        commit: String::new(),
        warnings,
    }))
}

/// Downloads into `new`, checks and puts it in the place of the kept index; the accepted document.
fn keep(
    files: &CatalogFiles,
    repository: &RemoteRepository,
    address: &str,
    new: &Path,
) -> Result<Verdict<Value>, SystemError> {
    let name = &repository.described.name;
    let index = new.join("index.json");
    for (source, into) in [
        (address.to_string(), index.clone()),
        (format!("{address}.sig"), new.join("index.json.sig")),
    ] {
        if let Verdict::Refused(reason) = download::load(files, &source, &into)? {
            return Ok(Verdict::Refused(reason));
        }
    }
    let document = match files.checked_document(&repository.described, &index)? {
        Verdict::Accepted(document) => document,
        Verdict::Refused(reason) => return Ok(Verdict::Refused(reason)),
    };
    if let Some(why) = rollback(files, name, &document, &index)? {
        return Ok(Verdict::Refused(why));
    }
    write_floor(files, name, &document, &index)?;
    swap(files, name, new)?;
    Ok(Verdict::Accepted(document))
}

fn serial_of(document: &Value) -> u64 {
    document.get("serial").and_then(Value::as_u64).unwrap_or(0)
}

/// `(serial, digest)` of the floor file; None without one, `Err(())` when it is damaged.
fn floor(files: &CatalogFiles, name: &str) -> Result<Option<(u64, String)>, ()> {
    let text = match fs::read_to_string(index_folder(files, name).join("serial")) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    let [serial, digest] = words.as_slice() else {
        return Err(());
    };
    let serial = serial.parse().map_err(|_unreadable| ())?;
    Ok(Some((serial, (*digest).to_string())))
}

fn digest_of(path: &Path) -> Result<String, SystemError> {
    let bytes = fs::read(path).map_err(|error| write_failure(path, error))?;
    Ok(hex(&Sha256::digest(bytes)))
}

/// Why `document` goes back to an older index than this machine has seen, as a whole refusal; None when it does not.
fn rollback(
    files: &CatalogFiles,
    name: &str,
    document: &Value,
    path: &Path,
) -> Result<Option<String>, SystemError> {
    let refused = |why: String| {
        Some(format!(
            "{name}: the index is refused: {why} (no rollback to an older index)"
        ))
    };
    let serial = serial_of(document);
    let old = fs::read_to_string(files.live_folder(name).join("index.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    if let Some(old) = &old {
        let seen = serial_of(old);
        if serial < seen {
            return Ok(refused(format!(
                "serial {serial} is below the one already seen ({seen})"
            )));
        }
        if serial == seen && document != old {
            return Ok(refused(format!(
                "serial {serial} was already used for a different index"
            )));
        }
    }
    // the floor outlives the kept pair: with live and .old gone an older signed index is still refused
    match floor(files, name) {
        Err(()) if old.is_none() => {
            let file = index_folder(files, name).join("serial");
            Ok(Some(format!(
                "{name}: the serial floor file {file} is damaged and no kept index remains to check against; nothing was changed. \
                 Delete that file by hand (rm {file}) to accept the current index as the first one; this works for the default \
                 repositories too",
                file = file.display()
            )))
        }
        Ok(Some((seen, _))) if serial < seen => Ok(refused(format!(
            "serial {serial} is below the one already seen ({seen})"
        ))),
        Ok(Some((seen, digest))) if serial == seen && digest_of(path)? != digest => Ok(refused(
            format!("serial {serial} was already used for a different index"),
        )),
        Err(()) | Ok(_) => Ok(None),
    }
}

/// The floor is written and synced before the swap and never removed by it: a crash in the swap cannot lose it.
fn write_floor(
    files: &CatalogFiles,
    name: &str,
    document: &Value,
    path: &Path,
) -> Result<(), SystemError> {
    let floor = index_folder(files, name).join("serial");
    let beside = floor.with_extension("new");
    let line = format!("{} {}\n", serial_of(document), digest_of(path)?);
    File::create(&beside)
        .and_then(|mut file| {
            file.write_all(line.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&beside, &floor))
        .map_err(|error| write_failure(&floor, error))
}

/// `.old` is not removed before `live` exists again: it may be the only kept pair.
fn swap(files: &CatalogFiles, name: &str, new: &Path) -> Result<(), SystemError> {
    let folder = index_folder(files, name);
    let (live, old) = (folder.join("live"), folder.join(".old"));
    if live.is_dir() {
        remove_all(&old);
        fs::rename(&live, &old).map_err(|error| write_failure(&old, error))?;
    }
    fs::rename(new, &live).map_err(|error| write_failure(&live, error))?;
    remove_all(&old);
    Ok(())
}

fn packages(document: &Value) -> impl Iterator<Item = (&String, &Value)> {
    document
        .get("packages")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
}

fn field<'entry>(entry: &'entry Value, key: &str) -> &'entry str {
    entry.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Drops the cached folders of commits the accepted index no longer names. A folder that cannot be looked at stays.
fn prune_cache(files: &CatalogFiles, name: &str, document: &Value) {
    let cache = files.state.join("index-cache").join(name);
    let kept: Vec<String> = packages(document)
        .map(|(_, entry)| {
            let mut path = hex(&Sha256::digest(field(entry, "path")));
            path.truncate(12);
            format!("{}-{path}", field(entry, "commit"))
        })
        .collect();
    let Ok(listed) = fs::read_dir(&cache) else {
        return;
    };
    for found in listed.filter_map(Result::ok) {
        let age = found
            .metadata()
            .and_then(|data| data.modified())
            .ok()
            .and_then(|time| time.elapsed().ok());
        let is_old = age.is_some_and(|age| age.as_secs() >= CACHE_KEEP_SECONDS);
        if is_old && !kept.iter().any(|kept| found.file_name() == kept.as_str()) {
            remove_all(&found.path());
        }
    }
}

/// The day `expires` names, when it is more than the grace time ago.
fn expired_since(document: &Value) -> Option<String> {
    let expires = document.get("expires").and_then(Value::as_str)?;
    let number = |from: usize, to: usize| expires.get(from..to)?.parse::<i64>().ok();
    let days = days_from_civil(number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let seconds = number(11, 13)? * 3600 + number(14, 16)? * 60 + number(17, 19)?;
    let end = days
        .checked_mul(86_400)?
        .checked_add(seconds + GRACE_DAYS * 86_400)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    (i64::try_from(now).ok()? > end).then(|| expires.to_string())
}

/// Fetches the commits the index names that the clone lacks, all within one time limit, and keeps which could not be had.
fn fetch_commits(
    files: &CatalogFiles,
    repository: &RemoteRepository,
    clone: &Path,
    document: &Value,
) -> Result<Vec<String>, SystemError> {
    let name = &repository.described.name;
    let start = Instant::now();
    let mut missing = Map::new();
    let mut warnings = Vec::new();
    for (package, entry) in packages(document) {
        let commit = field(entry, "commit");
        if git::has_commit(files, clone, commit)? {
            continue;
        }
        let left = files.git_limit.saturating_sub(start.elapsed());
        if !left.is_zero() {
            git::fetch_commit(files, clone, commit, left)?;
        }
        if !git::has_commit(files, clone, commit)? {
            let short = commit.get(..12).unwrap_or(commit);
            let later = if left.is_zero() {
                " (time used up; the next fetch tries again)"
            } else {
                ""
            };
            let why = format!(
                "the commit {short} cannot be fetched from {}{later}",
                repository.url
            );
            warnings.push(format!("{name}: {package} is not available: {why}"));
            missing.insert(package.clone(), json!([commit, why]));
        }
    }
    write_unfetchable(files, name, &missing);
    Ok(warnings)
}

/// A list that cannot be written only costs the reason: a package whose commit is missing is refused anyway when it is read.
fn write_unfetchable(files: &CatalogFiles, name: &str, missing: &Map<String, Value>) {
    let file = index_folder(files, name).join("unfetchable.json");
    if missing.is_empty() {
        let _gone = fs::remove_file(file);
        return;
    }
    let beside = file.with_extension("json.new");
    let _written = serde_json::to_string(missing)
        .map_err(std::io::Error::from)
        .and_then(|text| fs::write(&beside, text))
        .and_then(|()| fs::rename(&beside, &file));
}
