//! The subscriber that turns events into push messages (ADR 0005; hobnix/core#1341 step 4): the work of scripts/event-notify.py, run
//! by `hobnixd` at its start and every 30 s and by `hobnix event-notify` from the timer while the daemon is stopped.
//!
//! The spool folders are taken into the event log first, then notify.sh gets one push for every row after the cursor
//! (`<state>/event-notify.cursor`) that a rule asks for. The cursor is written after every row, once its push returned, so a crash repeats
//! at most that one message. A push that fails is a warning and the row counts as dealt with. The first run (no cursor) starts at the
//! newest row: history is never replayed. A log that cannot be read moves nothing. One run at a time (`event-notify.lock`, as python).

mod rules;

pub(crate) use rules::glob;
mod spool;
mod value;
pub(crate) use value::python_json;

use super::KindFiles;
use crate::db::history_store::{EventStore, event_store};
use crate::system::{Config, Push, Scripts, SystemErrorKind};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value};
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Rows read per run, the newest after the cursor (as `state-db.py event-list 500 --after`).
const BATCH: i64 = 500;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Where the notifier reads and writes.
#[derive(Debug, Clone)]
pub struct NotifyPaths {
    /// `HS_STATE_DIR`: the cursor, the lock and the payload files.
    pub state_dir: PathBuf,
    /// The file the event log is in: `HS_STATE_DB`, or with the setting `historyStore = history` `HS_HISTORY_DB` (ADR 0042).
    pub database: PathBuf,
    /// Why the setting could not be read; the run says so and reads `state.db`, as before the setting existed.
    pub setting_warning: Option<String>,
    /// `HS_NOTIFY_RULES_DIR`, else `<state>/notify-rules.d`.
    pub rules_dir: PathBuf,
    /// `HS_NOTIFY_RULES`, else lib/notify-rules.tsv of the scripts.
    pub core_rules: PathBuf,
    /// The package declarations and event-kinds.tsv.
    pub kinds: KindFiles,
}

impl NotifyPaths {
    /// The paths the environment names, with the defaults of a server.
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        let path = |name: &str| config.filled(name).map(PathBuf::from);
        let state_dir = path("HS_STATE_DIR").unwrap_or_else(|| PathBuf::from("/var/lib/hs"));
        let scripts = path("HS_SCRIPTS").unwrap_or_else(|| PathBuf::from("/etc/nixos/scripts"));
        let settings_dir = path("HS_SETTINGS_DIR").unwrap_or_else(|| state_dir.join("settings"));
        let state_database = path("HS_STATE_DB").unwrap_or_else(|| state_dir.join("state.db"));
        let (database, setting_warning) = match event_store(&settings_dir) {
            Ok(EventStore::State) => (state_database, None),
            Ok(EventStore::History) => (
                path("HS_HISTORY_DB").unwrap_or_else(|| state_dir.join("history.db")),
                None,
            ),
            Err(error) => (state_database, Some(error.to_string())),
        };
        Self {
            database,
            setting_warning,
            rules_dir: path("HS_NOTIFY_RULES_DIR")
                .unwrap_or_else(|| state_dir.join("notify-rules.d")),
            core_rules: path("HS_NOTIFY_RULES")
                .unwrap_or_else(|| scripts.join("lib").join("notify-rules.tsv")),
            kinds: KindFiles {
                installed: path("HS_PKG_EVENTS_DIR")
                    .unwrap_or_else(|| state_dir.join("pkg-events")),
                scripts,
            },
            state_dir,
        }
    }
}

/// What one run did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct NotifyReport {
    /// Pushes that notify.sh took.
    pub sent: usize,
    /// Events taken in from the spool folders.
    pub taken: usize,
    /// Another run held the lock: this one did nothing.
    pub busy: bool,
    /// Lines for the journal, in the words of event-notify.py.
    pub warnings: Vec<String>,
}

/// One row of the event log.
struct Row {
    id: i64,
    kind: String,
    subject: String,
    level: String,
    text: String,
    payload: Map<String, Value>,
}

fn open(database: &Path) -> Option<Connection> {
    if !database.is_file() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(database, flags).ok()?;
    connection.busy_timeout(BUSY_TIMEOUT).ok()?;
    Some(connection)
}

/// The newest id, 0 for an empty log; None when the log cannot be read (never move the cursor on a guess).
fn newest_id(database: &Path) -> Option<i64> {
    let connection = open(database)?;
    connection
        .query_row("SELECT COALESCE(MAX(id), 0) FROM events", [], |row| {
            row.get(0)
        })
        .ok()
}

/// `-` and empty read as empty, as from `state-db.py event-list`.
fn field(value: Option<String>) -> String {
    value.filter(|text| text != "-").unwrap_or_default()
}

fn read_rows(database: &Path, after: i64) -> Vec<Row> {
    let Some(connection) = open(database) else {
        return Vec::new();
    };
    let query = "SELECT id, source, kind, subject, level, text, payload FROM events WHERE id > ?1 ORDER BY id DESC LIMIT ?2";
    let Ok(mut statement) = connection.prepare(query) else {
        return Vec::new();
    };
    let rows = statement.query_map([after, BATCH], |row| {
        let payload: Option<String> = row.get(6)?;
        let payload = match payload.and_then(|text| serde_json::from_str(&text).ok()) {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        };
        let source: String = row.get(1)?;
        let kind: String = row.get(2)?;
        Ok(Row {
            id: row.get(0)?,
            kind: format!("{source}.{kind}"),
            subject: field(row.get(3)?),
            level: row.get(4)?,
            text: field(row.get(5)?),
            payload,
        })
    });
    let mut found: Vec<Row> = rows
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default();
    found.sort_by_key(|row| row.id);
    found
}

fn read_cursor(path: &Path) -> Option<i64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn write_cursor(path: &Path, id: i64) -> std::io::Result<()> {
    let fresh = path.with_extension("cursor.new");
    std::fs::write(&fresh, format!("{id}\n"))?;
    std::fs::rename(&fresh, path)
}

/// Sends the push of one row; false after a warning.
fn send(
    row: &mut Row,
    rule: &rules::Rule,
    paths: &NotifyPaths,
    scripts: &dyn Scripts,
    warnings: &mut Vec<String>,
) -> bool {
    if let Some(declared) = paths.kinds.find(&row.kind) {
        for (key, value) in [("label", &declared.label), ("icon", &declared.icon)] {
            if value != "-" && !row.payload.contains_key(key) {
                row.payload
                    .insert(key.to_string(), Value::String(value.clone()));
            }
        }
    }
    let mut values = row.payload.clone();
    for (key, value) in [
        ("kind", &row.kind),
        ("subject", &row.subject),
        ("level", &row.level),
        ("text", &row.text),
    ] {
        values.insert(key.to_string(), Value::String(value.clone()));
    }
    let payload_file = (!row.payload.is_empty()).then(|| {
        paths
            .state_dir
            .join(format!(".event-notify-payload-{}.json", std::process::id()))
    });
    if let Some(file) = &payload_file
        && let Err(error) = std::fs::write(file, python_json(&row.payload))
    {
        warnings.push(format!("{} (id {}): {error}", row.kind, row.id));
        return false;
    }
    let push = Push {
        category: rule.category.clone(),
        priority: (rule.priority != "-").then(|| rule.priority.clone()),
        title: rules::render(&rule.title, &values),
        message: rules::render(&rule.message, &values),
        payload_file: payload_file.clone(),
    };
    let sent = scripts.push(&push);
    if let Some(file) = payload_file {
        std::fs::remove_file(file).unwrap_or_default();
    }
    match sent {
        Ok(()) => true,
        Err(error) => {
            let said = if let SystemErrorKind::Exited(Some(code)) = error.kind() {
                format!("hs notify exited {code}")
            } else {
                error.to_string()
            };
            warnings.push(format!("{} (id {}): {said}", row.kind, row.id));
            false
        }
    }
}

/// Takes the lock of the notifier: None when another run holds it or it cannot be taken (`report` says which).
fn take_lock(paths: &NotifyPaths, report: &mut NotifyReport) -> Option<File> {
    if let Err(error) = std::fs::create_dir_all(&paths.state_dir) {
        report
            .warnings
            .push(format!("{}: {error}", paths.state_dir.display()));
        return None;
    }
    let lock = File::create(paths.state_dir.join("event-notify.lock")).ok()?;
    match lock.try_lock() {
        Ok(()) => Some(lock),
        Err(TryLockError::WouldBlock) => {
            report.busy = true;
            None
        }
        Err(TryLockError::Error(_)) => None,
    }
}

/// The pushes of the rows after `cursor`, the cursor written after each.
fn send_rows(
    paths: &NotifyPaths,
    cursor_path: &Path,
    cursor: i64,
    scripts: &dyn Scripts,
    report: &mut NotifyReport,
) {
    let rules = rules::load(
        &paths.rules_dir,
        &paths.core_rules,
        &paths.kinds,
        &mut report.warnings,
    );
    for mut row in read_rows(&paths.database, cursor) {
        let rule = rules::find(&rules, &row.kind).filter(|rule| rule.category != "-");
        if let Some(rule) = rule
            && send(&mut row, rule, paths, scripts, &mut report.warnings)
        {
            report.sent += 1;
        }
        if let Err(error) = write_cursor(cursor_path, row.id) {
            report
                .warnings
                .push(format!("{}: {error}", cursor_path.display()));
            break;
        }
    }
}

/// One run: the spool folders, then the pushes after the cursor. Never fails; what went wrong is in [`NotifyReport::warnings`].
pub fn notify_pending(
    paths: &NotifyPaths,
    spools: &[PathBuf],
    scripts: &dyn Scripts,
) -> NotifyReport {
    const UNREADABLE: &str = "the event log cannot be read";
    let mut report = NotifyReport::default();
    report.warnings.extend(paths.setting_warning.clone());
    // held until the run ends
    let Some(_lock) = take_lock(paths, &mut report) else {
        return report;
    };
    let cursor_path = paths.state_dir.join("event-notify.cursor");
    // the first run starts at the newest row, before the spool is taken in: what the helpers left until now is news
    let Some(cursor) = read_cursor(&cursor_path).or_else(|| newest_id(&paths.database)) else {
        report.warnings.push(UNREADABLE.to_string());
        return report;
    };
    for folder in spools {
        report.taken += spool::ingest(folder, &paths.kinds, scripts, &mut report.warnings);
    }
    let Some(newest) = newest_id(&paths.database) else {
        report.warnings.push(UNREADABLE.to_string());
        return report;
    };
    // the log was started again: do not wait for ids that will never come
    let cursor = cursor.min(newest);
    if read_cursor(&cursor_path) != Some(cursor)
        && let Err(error) = write_cursor(&cursor_path, cursor)
    {
        report
            .warnings
            .push(format!("{}: {error}", cursor_path.display()));
        return report;
    }
    send_rows(paths, &cursor_path, cursor, scripts, &mut report);
    report
}

#[cfg(test)]
mod tests;
