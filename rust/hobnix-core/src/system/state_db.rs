//! The reads of the state database that `hs sys state problems` makes (ADR 0036 SA1; scripts/state-db.py `problems`): the disks the server has
//! had, the rating of the daily SMART check and the times the collectors noted. Read only: the file is opened read-only and nothing is made.

use super::config::Config;
use super::error::{SystemError, SystemErrorKind, SystemName};
use super::process::{self, Call, Stderr, Stdin, Streams};
use super::program::Program;
use rusqlite::{Connection, OpenFlags};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// One row of the table `disks`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskRow {
    /// The serial number (or `dev:<name>` for a disk without one).
    pub serial: String,
    /// The model; None when it is not known.
    pub model: Option<String>,
    /// The device name; None when it is not known.
    pub dev: Option<String>,
    /// When it was last seen (epoch seconds); None when never.
    pub last_seen: Option<i64>,
    /// `ok`, `missing` or another word of the collector.
    pub state: Option<String>,
    /// Whether it got worse since it was first seen.
    pub worse: bool,
    /// What got worse; None when the collector wrote nothing.
    pub note: Option<String>,
}

/// One row of the table `baseline` that rates a disk `watch` or `failing`, with the state of its row of `disks`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatedRow {
    /// The serial number.
    pub serial: String,
    /// The device name.
    pub dev: Option<String>,
    /// `watch` or `failing`.
    pub level: String,
    /// What changed.
    pub note: Option<String>,
    /// The model of the disk in `disks`; None when that row is not there.
    pub model: Option<String>,
    /// The state of the disk in `disks`; None when that row is not there.
    pub state: Option<String>,
}

/// The collector is stale after this many seconds when `HS_STATE_STALE` says nothing.
const COLLECTOR_STALE_SECONDS: i64 = 1800;
/// The daily SMART check is stale after this many seconds when `HS_SMART_STALE` says nothing: two days and an hour.
const BASELINE_STALE_SECONDS: i64 = 2 * 86_400 + 3_600;

/// What `problems` of state-db.py reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskState {
    /// After how many seconds the collector counts as stopped (`STALE_S`).
    pub collector_stale: i64,
    /// After how many seconds the daily SMART check counts as not run (`BASELINE_STALE_S`).
    pub baseline_stale: i64,
    /// The rows of `disks`, in the order of the table.
    pub disks: Vec<DiskRow>,
    /// The serials that have a row in `baseline`.
    pub based: BTreeSet<String>,
    /// The rated rows of `baseline`, by serial.
    pub rated: Vec<RatedRow>,
    /// The table `meta`.
    pub meta: BTreeMap<String, String>,
}

impl Default for DiskState {
    fn default() -> DiskState {
        DiskState {
            collector_stale: COLLECTOR_STALE_SECONDS,
            baseline_stale: BASELINE_STALE_SECONDS,
            disks: Vec::new(),
            based: BTreeSet::new(),
            rated: Vec::new(),
            meta: BTreeMap::new(),
        }
    }
}

/// The state database.
pub trait StateDb: fmt::Debug + Send + Sync {
    /// Read. What the problems are made of; None while the file or the table `disks` is not there (the readers then say nothing).
    ///
    /// # Errors
    /// `Unparsable` when a row cannot be read as it should be.
    fn disk_state(&self) -> Result<Option<DiskState>, SystemError>;

    /// Read. `time.strftime("%Y-%m-%d", time.localtime(epoch))`: the day of the epoch second in the time zone of this server.
    ///
    /// # Errors
    /// `NotFound` without `date`, `Exited` when it fails.
    fn local_day(&self, epoch: i64) -> Result<String, SystemError>;
}

/// The [`StateDb`] of this machine.
#[derive(Debug)]
pub(crate) struct StateFile {
    path: PathBuf,
    date: Option<Program>,
    search_path: OsString,
    time_zone: Option<OsString>,
    collector_stale: i64,
    baseline_stale: i64,
}

impl StateFile {
    /// `HS_STATE_DB`, else `state.db` in the state folder; `TZ` as the process has it.
    pub(crate) fn new(config: &Config) -> StateFile {
        StateFile {
            path: config
                .filled("HS_STATE_DB")
                .map_or_else(|| config.state_folder().join("state.db"), PathBuf::from),
            date: config.program("date"),
            search_path: config.search_path().to_os_string(),
            time_zone: config.text("TZ").map(OsString::from),
            collector_stale: config
                .text("HS_STATE_STALE")
                .and_then(|text| text.trim().parse().ok())
                .unwrap_or(COLLECTOR_STALE_SECONDS),
            baseline_stale: config
                .text("HS_SMART_STALE")
                .and_then(|text| text.trim().parse().ok())
                .unwrap_or(BASELINE_STALE_SECONDS),
        }
    }

    fn failure(&self, action: &'static str, kind: SystemErrorKind) -> SystemError {
        SystemError::new(
            SystemName::State,
            action,
            self.path.display().to_string(),
            kind,
        )
    }
}

/// A column as the text python would print: text as it is, a number in decimal, nothing as None.
fn text_of(value: rusqlite::types::ValueRef<'_>) -> Option<String> {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Integer(number) => Some(number.to_string()),
        ValueRef::Real(number) => Some(number.to_string()),
        ValueRef::Null | ValueRef::Blob(_) => None,
    }
}

fn number_of(value: rusqlite::types::ValueRef<'_>) -> Option<i64> {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Integer(number) => Some(number),
        ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).trim().parse().ok(),
        ValueRef::Real(_) | ValueRef::Null | ValueRef::Blob(_) => None,
    }
}

impl StateDb for StateFile {
    fn disk_state(&self) -> Result<Option<DiskState>, SystemError> {
        if !self.path.exists() {
            return Ok(None);
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let Ok(connection) = Connection::open_with_flags(&self.path, flags) else {
            return Ok(None);
        };
        // `open_ro`: a database without the table `disks` says nothing
        if connection.busy_timeout(Duration::from_secs(10)).is_err()
            || connection.pragma_update(None, "query_only", 1).is_err()
            || connection.prepare("SELECT 1 FROM disks LIMIT 1").is_err()
        {
            return Ok(None);
        }
        let mut state = read_state(&connection).map_err(|error| {
            self.failure("read", SystemErrorKind::Unparsable)
                .with_detail(&error.to_string())
        })?;
        state.collector_stale = self.collector_stale;
        state.baseline_stale = self.baseline_stale;
        Ok(Some(state))
    }

    fn local_day(&self, epoch: i64) -> Result<String, SystemError> {
        let Some(program) = self.date.as_ref() else {
            return Err(self.failure("date", SystemErrorKind::NotFound));
        };
        let argument = format!("@{epoch}");
        let zone = self.time_zone.as_deref().map(|zone| ("TZ", zone));
        let environment: Vec<(&str, &OsStr)> = zone.into_iter().collect();
        let call = Call {
            program,
            args: &["-d", &argument, "+%Y-%m-%d"],
            search_path: &self.search_path,
            env: &environment,
            streams: Streams::Unkept {
                stdin: Stdin::Closed,
                stderr: Stderr::Dropped,
            },
            time_limit: Some(Duration::from_secs(10)),
            output_limit: 1 << 10,
            run_as: None,
        };
        let finished = process::run(&call, SystemName::State, "date", &argument)?;
        if finished.code != Some(0) {
            return Err(self.failure("date", SystemErrorKind::Exited(finished.code)));
        }
        Ok(String::from_utf8_lossy(&finished.stdout)
            .trim_end_matches('\n')
            .to_string())
    }
}

/// The queries of `cmd_problems`.
fn read_state(connection: &Connection) -> rusqlite::Result<DiskState> {
    let mut state = DiskState {
        // a database without the table `baseline` has no rating (`except sqlite3.Error`)
        based: based(connection),
        ..DiskState::default()
    };
    state.disks = disks(connection)?;
    state.rated = rated(connection).unwrap_or_default();
    state.meta = meta(connection).unwrap_or_default();
    Ok(state)
}

fn based(connection: &Connection) -> BTreeSet<String> {
    let Ok(mut statement) = connection.prepare("SELECT serial FROM baseline") else {
        return BTreeSet::new();
    };
    let Ok(rows) = statement.query_map([], |row| row.get::<_, Option<String>>(0)) else {
        return BTreeSet::new();
    };
    rows.flatten().flatten().collect()
}

fn disks(connection: &Connection) -> rusqlite::Result<Vec<DiskRow>> {
    let mut statement = connection
        .prepare("SELECT serial, model, dev, last_seen, state, worse, note FROM disks")?;
    let mut rows = statement.query([])?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push(DiskRow {
            serial: text_of(row.get_ref(0)?).unwrap_or_default(),
            model: text_of(row.get_ref(1)?),
            dev: text_of(row.get_ref(2)?),
            last_seen: number_of(row.get_ref(3)?),
            state: text_of(row.get_ref(4)?),
            worse: number_of(row.get_ref(5)?).is_some_and(|worse| worse != 0),
            note: text_of(row.get_ref(6)?),
        });
    }
    Ok(found)
}

fn rated(connection: &Connection) -> rusqlite::Result<Vec<RatedRow>> {
    let mut statement = connection.prepare(
        "SELECT b.serial, b.dev, b.level, b.note, d.model, d.state FROM baseline b LEFT JOIN disks d ON d.serial = b.serial \
         WHERE b.level IN ('watch', 'failing') ORDER BY b.serial",
    )?;
    let mut rows = statement.query([])?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push(RatedRow {
            serial: text_of(row.get_ref(0)?).unwrap_or_default(),
            dev: text_of(row.get_ref(1)?),
            level: text_of(row.get_ref(2)?).unwrap_or_default(),
            note: text_of(row.get_ref(3)?),
            model: text_of(row.get_ref(4)?),
            state: text_of(row.get_ref(5)?),
        });
    }
    Ok(found)
}

fn meta(connection: &Connection) -> rusqlite::Result<BTreeMap<String, String>> {
    let mut statement = connection.prepare("SELECT key, value FROM meta")?;
    let mut rows = statement.query([])?;
    let mut found = BTreeMap::new();
    while let Some(row) = rows.next()? {
        if let Some(key) = text_of(row.get_ref(0)?) {
            found.insert(key, text_of(row.get_ref(1)?).unwrap_or_default());
        }
    }
    Ok(found)
}
