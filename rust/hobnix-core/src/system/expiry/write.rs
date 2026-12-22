//! The writes of the list of expiry dates, as scripts/expiry.sh `add` and `remove` do them: the lines of the other names stay as they are, the
//! new list is written to a staged file of mode 0644 next to the list and renamed over it.

use crate::system::error::{SystemError, SystemErrorKind, SystemName};
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

fn refused(file: &Path, detail: &str) -> SystemError {
    SystemError::new(
        SystemName::Expiry,
        "write",
        file.display().to_string(),
        SystemErrorKind::Refused,
    )
    .with_detail(detail)
}

/// `awk -F'\t' -v n=<name> '$1 != n'`: the lines whose first field is not the name, each ended by a newline (also a last one that had none).
fn without(text: &str, name: &str) -> String {
    let mut records: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') || text.is_empty() {
        records.pop();
    }
    records
        .into_iter()
        .filter(|record| record.split('\t').next().unwrap_or_default() != name)
        .map(|record| format!("{record}\n"))
        .collect::<Vec<_>>()
        .concat()
}

/// `mktemp "$file.XXXXXX"`, `chmod 644`, `mv`.
fn replace(file: &Path, text: &str) -> Result<(), SystemError> {
    let mut staged_name = file.as_os_str().to_os_string();
    staged_name.push(format!(
        ".{}{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.subsec_nanos())
    ));
    let staged = PathBuf::from(staged_name);
    let written = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&staged)
        .and_then(|mut handle| handle.write_all(text.as_bytes()))
        .and_then(|()| fs::set_permissions(&staged, fs::Permissions::from_mode(0o644)))
        .and_then(|()| fs::rename(&staged, file));
    written.map_err(|error| {
        drop(fs::remove_file(&staged));
        refused(file, &error.to_string())
    })
}

pub(super) fn set_entry(file: &Path, name: &str, date: &str, how: &str) -> Result<(), SystemError> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|error| refused(file, &error.to_string()))?;
    }
    let old = fs::read(file)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    // `how=${how//$'\t'/ }` is the caller's: a tab in it has become a blank by now
    let text = format!("{}{name}\t{date}\t{how}\n", without(&old, name));
    replace(file, &text)
}

pub(super) fn remove_entry(file: &Path, name: &str) -> Result<bool, SystemError> {
    let Ok(bytes) = fs::read(file) else {
        return Ok(false);
    };
    let old = String::from_utf8_lossy(&bytes).into_owned();
    let mut records: Vec<&str> = old.split('\n').collect();
    if old.ends_with('\n') || old.is_empty() {
        records.pop();
    }
    if !records
        .iter()
        .any(|record| record.split('\t').next().unwrap_or_default() == name)
    {
        return Ok(false);
    }
    replace(file, &without(&old, name))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("hobnix-expiry-{tag}-{}", std::process::id()));
        drop(fs::remove_dir_all(&path));
        path
    }

    #[test]
    fn an_entry_replaces_the_line_of_its_name_and_goes_last() {
        let dir = folder("set");
        let file = dir.join("sub").join("expiry");
        set_entry(&file, "a", "2027-01-01", "renew a").expect("written");
        set_entry(&file, "b", "2027-02-01", "").expect("written");
        set_entry(&file, "a", "2028-01-01", "again").expect("written");
        assert_eq!(
            fs::read_to_string(&file).expect("file"),
            "b\t2027-02-01\t\na\t2028-01-01\tagain\n"
        );
        assert_eq!(
            fs::metadata(&file).expect("meta").permissions().mode() & 0o777,
            0o644
        );
    }

    #[test]
    fn a_line_without_a_newline_gets_one_and_comments_stay() {
        let dir = folder("keep");
        fs::create_dir_all(&dir).expect("folder");
        let file = dir.join("expiry");
        fs::write(&file, "# note\tx\nold\t2026-01-01\tlast without newline").expect("file");
        set_entry(&file, "new", "2027-01-01", "h").expect("written");
        assert_eq!(
            fs::read_to_string(&file).expect("file"),
            "# note\tx\nold\t2026-01-01\tlast without newline\nnew\t2027-01-01\th\n"
        );
    }

    #[test]
    fn remove_takes_the_lines_of_the_name_and_says_when_there_is_none() {
        let dir = folder("remove");
        fs::create_dir_all(&dir).expect("folder");
        let file = dir.join("expiry");
        assert!(!remove_entry(&file, "a").expect("no file"));
        fs::write(&file, "a\t1\t\nb\t2\t\na\t3\tagain\n").expect("file");
        assert!(!remove_entry(&file, "zzz").expect("no line"));
        assert!(remove_entry(&file, "a").expect("removed"));
        assert_eq!(fs::read_to_string(&file).expect("file"), "b\t2\t\n");
        let leftovers = fs::read_dir(&dir).expect("dir").count();
        assert_eq!(leftovers, 1);
    }

    #[test]
    fn nothing_is_written_where_the_folder_cannot_be_made() {
        let dir = folder("below");
        fs::create_dir_all(&dir).expect("folder");
        fs::write(dir.join("plain"), "x").expect("file");
        let result = set_entry(&dir.join("plain").join("expiry"), "a", "2027-01-01", "");
        assert!(result.is_err());
    }
}
