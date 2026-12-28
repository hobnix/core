//! Writing the live documents (ADR 0026, hobnix/core#1341 step 5a): the functions `live_open`, `live_put`, `live_fail`, `live_delete`,
//! `live_delay_put`, `live_beat`, `demand_active` and the counters of `scripts/state-db.py`, row for row. Python owns the schema while
//! both write: [`LIVE_SCHEMA`] is a copy of its `LIVE_SCHEMA` (a test compares the two texts), made with `IF NOT EXISTS` as `live_open` does.
//! Nothing calls this yet; the collector of the daemon is its first user (step 5b).

use super::{StateDb, database_error};
use crate::Result;
use crate::system::socket;
use rusqlite::{OptionalExtension, params};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The tables of the live documents, as `LIVE_SCHEMA` of scripts/state-db.py (the table `demand` is in it, as `DEMAND_SCHEMA`).
pub const LIVE_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS live (topic TEXT PRIMARY KEY, payload TEXT NOT NULL, updated INTEGER NOT NULL, ms INTEGER, rc INTEGER NOT NULL DEFAULT 0,
  gen INTEGER NOT NULL DEFAULT 0, err TEXT, ts_err INTEGER, ttl INTEGER, src TEXT);
CREATE TABLE IF NOT EXISTS heartbeat (name TEXT PRIMARY KEY, time INTEGER NOT NULL, every INTEGER NOT NULL, started INTEGER NOT NULL,
  beats INTEGER NOT NULL DEFAULT 0, docs INTEGER NOT NULL DEFAULT 0, fails INTEGER NOT NULL DEFAULT 0, bytes INTEGER NOT NULL DEFAULT 0,
  slow INTEGER NOT NULL DEFAULT 0, wait_ms INTEGER NOT NULL DEFAULT 0, read INTEGER);
-- #486: the delay per topic in milliseconds, from the trigger to the new generation (collector: ms_*) and from `changed` to the page showing it
-- (browser sample: web_*). last/worst since the row exists, n samples, recent = the last DELAY_KEEP samples as a comma list (the health note looks at it).
CREATE TABLE IF NOT EXISTS live_delay (topic TEXT PRIMARY KEY, ms_last INTEGER, ms_worst INTEGER, ms_n INTEGER NOT NULL DEFAULT 0, ms_recent TEXT, ms_time INTEGER,
  web_last INTEGER, web_worst INTEGER, web_n INTEGER NOT NULL DEFAULT 0, web_recent TEXT, web_time INTEGER);

CREATE TABLE IF NOT EXISTS demand (topic TEXT PRIMARY KEY, until INTEGER NOT NULL);
";

/// How many delay samples a row keeps (`DELAY_KEEP`).
const DELAY_KEEP: usize = 20;

/// One document of the table `live`, as `live_load` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// The output of the last run that had one.
    pub payload: String,
    /// The exit code of the last run.
    pub rc: i64,
    /// Why the last run failed, if it did.
    pub err: Option<String>,
    /// Counts up with each changed output.
    pub generation: i64,
    /// Seconds of the last change.
    pub updated: i64,
    /// Seconds when the failure started.
    pub ts_err: Option<i64>,
}

/// What the collector wrote since it started, for the heartbeat row (`counts` of the Python `DbStore`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Heartbeats written.
    pub beats: i64,
    /// Documents written.
    pub docs: i64,
    /// Failed runs written.
    pub fails: i64,
    /// Bytes of the documents written.
    pub bytes: i64,
    /// Transactions that took longer than the slow limit.
    pub slow: i64,
    /// Milliseconds spent in transactions.
    pub wait_ms: i64,
}

/// One delay sample is from the collector or from a browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelaySource {
    /// From the trigger to the new generation (`ms_*`).
    Collector,
    /// From `changed` to the page showing it (`web_*`).
    Browser,
}

/// What one run of a topic's command left, besides its output (`rc, ms, src, ttl, t` of the Python functions).
#[derive(Debug, Clone, Copy)]
pub struct Run<'a> {
    /// Exit code of the command.
    pub rc: i64,
    /// Milliseconds it took.
    pub millis: i64,
    /// Where the output came from (`src`).
    pub source: &'a str,
    /// Seconds the document counts as fresh.
    pub ttl: i64,
    /// Seconds of the run.
    pub now: i64,
}

/// The state database as the store of the live documents.
#[derive(Debug)]
pub struct LiveStore {
    db: StateDb,
    poke_socket: Option<PathBuf>,
}

impl LiveStore {
    /// Opens `state.db` for writing and makes the live tables when they are not there, as `live_open` does.
    ///
    /// `poke_socket` is the datagram socket of the web server: after a counter changed, one datagram goes there.
    ///
    /// # Errors
    /// What [`StateDb::open_rw`] gives; `Failed` when the tables cannot be made.
    pub fn open(path: &std::path::Path, poke_socket: Option<PathBuf>) -> Result<Self> {
        let db = StateDb::open_rw(path)?;
        database_error(db.connection.execute_batch(LIVE_SCHEMA))?;
        Ok(Self { db, poke_socket })
    }

    /// Every document (`live_load`).
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message.
    pub fn load(&self) -> Result<BTreeMap<String, Document>> {
        let mut statement = database_error(
            self.db
                .connection
                .prepare("SELECT topic, payload, rc, err, gen, updated, ts_err FROM live"),
        )?;
        let rows = database_error(statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Document {
                    payload: row.get(1)?,
                    rc: row.get(2)?,
                    err: row.get(3)?,
                    generation: row.get(4)?,
                    updated: row.get(5)?,
                    ts_err: row.get(6)?,
                },
            ))
        }))?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (topic, document) = database_error(row)?;
            out.insert(topic, document);
        }
        Ok(out)
    }

    /// A document whose output changed (`live_put`): generation + 1, `updated` = `now`, the failure cleared, and the counter `live:<topic>`
    /// up, in one transaction; then one poke. Gives the new generation.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message.
    pub fn put(&mut self, topic: &str, payload: &str, run: Run<'_>) -> Result<i64> {
        let transaction = database_error(self.db.connection.transaction())?;
        database_error(transaction.execute(
            "INSERT INTO live (topic, payload, updated, ms, rc, gen, err, ts_err, ttl, src) VALUES (?1, ?2, ?3, ?4, ?5, 1, NULL, NULL, ?6, ?7) \
             ON CONFLICT(topic) DO UPDATE SET payload = excluded.payload, updated = excluded.updated, ms = excluded.ms, rc = excluded.rc, \
             gen = gen + 1, err = NULL, ts_err = NULL, ttl = excluded.ttl, src = excluded.src",
            params![topic, payload, run.now, run.millis, run.rc, run.ttl, run.source],
        ))?;
        let generation: i64 = database_error(transaction.query_row(
            "SELECT gen FROM live WHERE topic = ?1",
            [topic],
            |row| row.get(0),
        ))?;
        bump(&transaction, &format!("live:{topic}"), run.now)?;
        database_error(transaction.commit())?;
        self.poke();
        Ok(generation)
    }

    /// The snapshot of an extension service (`SnapshotWatch`): as [`LiveStore::put`], but no command made it, so `ms`, `src` and `ttl`
    /// stay empty and the code is 0.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message.
    pub fn put_snapshot(&mut self, topic: &str, payload: &str, now: i64) -> Result<i64> {
        let generation = self.put(
            topic,
            payload,
            Run {
                rc: 0,
                millis: 0,
                source: "",
                ttl: 0,
                now,
            },
        )?;
        database_error(self.db.connection.execute(
            "UPDATE live SET ms = NULL, src = NULL, ttl = NULL WHERE topic = ?1",
            [topic],
        ))?;
        Ok(generation)
    }

    /// A run with no output (`live_fail`): payload, `updated` and generation stay; rc, ms, err, `ts_err` (the time this failure started),
    /// src and ttl change. No counter.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message.
    pub fn fail(&mut self, topic: &str, error: &str, run: Run<'_>) -> Result<()> {
        database_error(self.db.connection.execute(
            "INSERT INTO live (topic, payload, updated, ms, rc, gen, err, ts_err, ttl, src) VALUES (?1, '', 0, ?2, ?3, 0, ?4, ?5, ?6, ?7) \
             ON CONFLICT(topic) DO UPDATE SET rc = excluded.rc, ms = excluded.ms, err = excluded.err, ts_err = excluded.ts_err, \
             src = excluded.src, ttl = excluded.ttl",
            params![topic, run.millis, run.rc, error, run.now, run.ttl, run.source],
        ))?;
        Ok(())
    }

    /// The document of a topic that went away (`live_delete`).
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message.
    pub fn delete(&mut self, topic: &str) -> Result<()> {
        database_error(
            self.db
                .connection
                .execute("DELETE FROM live WHERE topic = ?1", [topic]),
        )?;
        Ok(())
    }

    /// One delay sample in milliseconds (`live_delay_put`); a negative number is stored as 0.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message.
    pub fn delay(&mut self, topic: &str, millis: i64, now: i64, source: DelaySource) -> Result<()> {
        let prefix = match source {
            DelaySource::Collector => "ms",
            DelaySource::Browser => "web",
        };
        let millis = millis.max(0);
        let transaction = database_error(self.db.connection.transaction())?;
        let row: Option<(Option<i64>, Option<i64>, Option<String>)> = database_error(
            transaction
                .query_row(
                    &format!("SELECT {prefix}_worst, {prefix}_n, {prefix}_recent FROM live_delay WHERE topic = ?1"),
                    [topic],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional(),
        )?;
        if row.is_none() {
            database_error(
                transaction.execute("INSERT INTO live_delay (topic) VALUES (?1)", [topic]),
            )?;
        }
        let (worst, count, recent) = row.unwrap_or((None, Some(0), None));
        let mut samples: Vec<String> = recent
            .unwrap_or_default()
            .split(',')
            .filter(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .map(str::to_string)
            .collect();
        let keep_from = samples.len().saturating_sub(DELAY_KEEP - 1);
        samples.drain(..keep_from);
        samples.push(millis.to_string());
        database_error(transaction.execute(
            &format!(
                "UPDATE live_delay SET {prefix}_last = ?1, {prefix}_worst = ?2, {prefix}_n = ?3, {prefix}_recent = ?4, {prefix}_time = ?5 WHERE topic = ?6"
            ),
            params![
                millis,
                millis.max(worst.unwrap_or(0)),
                count.unwrap_or(0) + 1,
                samples.join(","),
                now,
                topic
            ],
        ))?;
        database_error(transaction.commit())
    }

    /// The one heartbeat row of the collector (`live_beat`); `counts` are cumulative since `started`.
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message.
    pub fn beat(
        &mut self,
        name: &str,
        every: i64,
        started: i64,
        now: i64,
        counts: Counts,
        read: Option<i64>,
    ) -> Result<()> {
        database_error(self.db.connection.execute(
            "INSERT INTO heartbeat (name, time, every, started, beats, docs, fails, bytes, slow, wait_ms, read) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT(name) DO UPDATE SET time = excluded.time, every = excluded.every, started = excluded.started, beats = excluded.beats, \
             docs = excluded.docs, fails = excluded.fails, bytes = excluded.bytes, slow = excluded.slow, wait_ms = excluded.wait_ms, read = excluded.read",
            params![
                name,
                now,
                every,
                started,
                counts.beats,
                counts.docs,
                counts.fails,
                counts.bytes,
                counts.slow,
                counts.wait_ms,
                read
            ],
        ))?;
        Ok(())
    }

    /// The change counters, topic to generation and the second of the last change (the table `topics`).
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message.
    pub fn counters(&self) -> Result<BTreeMap<String, (i64, i64)>> {
        let mut statement = database_error(
            self.db
                .connection
                .prepare("SELECT topic, gen, time FROM topics"),
        )?;
        let rows = database_error(statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<i64>>(2)?.unwrap_or(0),
                ),
            ))
        }))?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (topic, value) = database_error(row)?;
            out.insert(topic, value);
        }
        Ok(out)
    }

    /// The leases of the web server that have not run out, topic to `until` (`demand_active`; the topic `*` is every topic).
    ///
    /// # Errors
    /// `Failed` with the `SQLite` message.
    pub fn demand(&self, now: i64) -> Result<BTreeMap<String, i64>> {
        let mut statement = database_error(
            self.db
                .connection
                .prepare("SELECT topic, until FROM demand WHERE until > ?1"),
        )?;
        let rows = database_error(statement.query_map([now], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        }))?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (topic, until) = database_error(row)?;
            out.insert(topic, until);
        }
        Ok(out)
    }

    fn poke(&self) {
        if let Some(path) = &self.poke_socket {
            socket::poke(path);
        }
    }
}

/// Counts one topic up (inserts it at 1), as `bump` of state-db.py; the caller owns the transaction.
fn bump(transaction: &rusqlite::Transaction<'_>, topic: &str, now: i64) -> Result<()> {
    database_error(transaction.execute(
        "INSERT INTO topics (topic, gen, time) VALUES (?1, 1, ?2) ON CONFLICT(topic) DO UPDATE SET gen = gen + 1, time = excluded.time",
        params![topic, now],
    ))?;
    Ok(())
}

#[cfg(test)]
mod tests;
