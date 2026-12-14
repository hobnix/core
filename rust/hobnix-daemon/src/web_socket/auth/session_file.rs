//! `sessions.json` (web-serve.py `Sessions._rows` and `_save`): `{ "<sha256 of the token>": SessionRecord }`, mode 0600, written to
//! `sessions.json.tmp` and renamed; rows that ended are dropped on write. A file that cannot be read loads as no sessions.

use super::AuthSettings;
use hobnix_core::auth::SessionRecord;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// The most of the file that is read (the sessions of a home server are a few KiB).
const READ_LIMIT: u64 = 4 << 20;

/// The rows of the file with a 64-hex key and the fields `user`, `realm`, `created`, `seen`; none when it cannot be read.
pub fn load(path: &Path) -> HashMap<String, SessionRecord> {
    let Ok(file) = fs::File::open(path) else {
        return HashMap::new();
    };
    let reader = std::io::Read::take(file, READ_LIMIT);
    let Ok(rows) = serde_json::from_reader::<_, HashMap<String, serde_json::Value>>(reader) else {
        return HashMap::new();
    };
    rows.into_iter()
        .filter(|(key, _)| is_key(key))
        .filter_map(|(key, row)| serde_json::from_value(row).ok().map(|row| (key, row)))
        .collect()
}

/// True for the sha256 hex of a token.
fn is_key(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Writes the rows that still live at `now` (not idle, not too old); never fails loudly: a failed write leaves the old file. Writes
/// nothing when the folder of the file is not there (systemd makes it).
pub fn save<S: std::hash::BuildHasher>(
    path: &Path,
    rows: &HashMap<String, SessionRecord, S>,
    now: f64,
    settings: &AuthSettings,
) {
    let Some(folder) = path.parent().filter(|folder| folder.is_dir()) else {
        return;
    };
    let live: HashMap<&String, &SessionRecord> = rows
        .iter()
        .filter(|(_, row)| now - row.seen <= settings.idle && now - row.created <= settings.max_age)
        .collect();
    let Ok(text) = serde_json::to_vec(&live) else {
        return;
    };
    let name = path
        .file_name()
        .map(|name| format!("{}.tmp", name.to_string_lossy()))
        .unwrap_or_default();
    let tmp = folder.join(name);
    let written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut file| file.write_all(&text))
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        // the old file stays; the next change writes again
        fs::remove_file(&tmp).unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(seen: f64) -> SessionRecord {
        SessionRecord {
            user: "adminuser".to_owned(),
            realm: "local".to_owned(),
            role: Some("admin".to_owned()),
            created: seen,
            seen,
            ip: "192.168.1.5".to_owned(),
            ua: "Firefox".to_owned(),
            fp: None,
        }
    }

    fn settings() -> AuthSettings {
        AuthSettings::from_vars(|_| None)
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("hobnixd-sessions-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn rows_written_load_again_and_ended_rows_are_dropped() {
        let path = folder("roundtrip").join("sessions.json");
        let live = "a".repeat(64);
        let old = "b".repeat(64);
        let rows = HashMap::from([(live.clone(), record(1000.0)), (old, record(-100_000.0))]);
        save(&path, &rows, 1000.0, &settings());
        let loaded = load(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded.get(&live), Some(&record(1000.0)));
    }

    #[test]
    fn a_python_file_loads_and_bad_rows_are_skipped() {
        let path = folder("python").join("sessions.json");
        let key = "c".repeat(64);
        let text = format!(
            r#"{{"{key}": {{"user": "HOME\\anna", "realm": "domain", "role": "viewer", "created": 5.5, "seen": 6.5, "ip": "10.0.0.2", "ua": "Edge"}},
                "short": {{"user": "x", "realm": "local", "created": 1, "seen": 1}},
                "{bad}": {{"user": "x"}}}}"#,
            bad = "d".repeat(64)
        );
        fs::write(&path, text).unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(
            loaded.get(&key).map(|row| row.user.as_str()),
            Some("HOME\\anna")
        );
    }

    /// tests/fixtures/web-signin/sessions.json, which tests/web-session-file-test.py reads with web-serve.py in reader mode.
    fn shared_file() -> (std::path::PathBuf, HashMap<String, SessionRecord>) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/web-signin/sessions.json");
        let local = SessionRecord {
            created: 1_700_000_000.5,
            seen: 1_700_000_060.25,
            fp: Some("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08".to_owned()),
            ..record(0.0)
        };
        let domain = SessionRecord {
            user: "anna".to_owned(),
            realm: "domain".to_owned(),
            role: Some("viewer".to_owned()),
            created: 1_700_000_000.0,
            seen: 1_700_000_030.0,
            ip: "10.0.0.2".to_owned(),
            ua: "Edge".to_owned(),
            fp: None,
        };
        let rows = HashMap::from([
            (
                "0f007385b6f9d4b7eeb2748605afe1a984a0a3bfa3f014d09e2a784ce9e5cd1a".to_owned(),
                local,
            ),
            (
                "ea866a757e4c38babfa8127cbe9a409d3e1f93a00ff1488ff735fcf917afffd0".to_owned(),
                domain,
            ),
        ]);
        (path, rows)
    }

    #[test]
    fn the_daemon_writes_the_shared_file_python_reads() {
        let (shared, rows) = shared_file();
        let written = folder("shared").join("sessions.json");
        save(&written, &rows, 1_700_000_100.0, &settings());
        let parse = |file: &Path| {
            serde_json::from_slice::<serde_json::Value>(&fs::read(file).unwrap()).unwrap()
        };
        assert_eq!(parse(&written), parse(&shared));
    }

    #[test]
    fn the_shared_file_loads_as_written() {
        let (shared, rows) = shared_file();
        assert_eq!(load(&shared), rows);
    }

    #[test]
    fn a_missing_file_is_no_sessions() {
        assert!(load(Path::new("/nonexistent/hobnix/sessions.json")).is_empty());
    }
}
