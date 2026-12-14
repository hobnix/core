//! What the watchers of Docker and Incus decide from the lines they follow (`parse_incus_event`, `IncusWatch._admit`, the coalescing of
//! `DockerWatch` in `scripts/live-collect.py`). Pure: the clock is a number the caller gives, in seconds.

use std::collections::BTreeMap;

/// The actions of an Incus lifecycle event that ask for a refresh (`INCUS_REFRESH`).
const REFRESHING: [&str; 12] = [
    "created",
    "started",
    "stopped",
    "shutdown",
    "deleted",
    "restarted",
    "renamed",
    "paused",
    "resumed",
    "ready",
    "updated",
    "rebuilt",
];

/// The path of an instance in the `source` of an event.
const INSTANCE_PATH: &str = "/1.0/instances/";

/// The longest name of an instance or project (`NAME_RE`: a letter or digit, then 62 of letters, digits, `.`, `_` and `-`).
const NAME_LIMIT: usize = 63;

/// A change of an instance that the lists show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lifecycle {
    /// What happened, without the `instance-` prefix: `started`, `renamed` ...
    pub action: String,
    /// The instance.
    pub instance: String,
    /// Its project (`default` when the event names none).
    pub project: String,
}

fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && text.len() <= NAME_LIMIT
        && chars.all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
}

/// One line of `incus monitor --type=lifecycle --format=json`: the change it names, or None when it is no change of an instance that matters
/// (an image, a network, a snapshot, exec, console, a malformed line). Only the three fields are read: the context of the event, which can
/// hold device and config values, is never looked at.
pub fn parse_lifecycle(line: &str) -> Option<Lifecycle> {
    let event: serde_json::Value = serde_json::from_str(line).ok()?;
    if event.get("type")?.as_str()? != "lifecycle" {
        return None;
    }
    let metadata = event.get("metadata")?;
    let action = metadata
        .get("action")?
        .as_str()?
        .strip_prefix("instance-")?;
    let source = metadata.get("source")?.as_str()?;
    let (path, _) = source.split_once('?').unwrap_or((source, ""));
    let instance = path.strip_prefix(INSTANCE_PATH)?;
    let project = match event.get("project") {
        None | Some(serde_json::Value::Null) => None,
        Some(value) => Some(value.as_str()?),
    };
    let named = is_name(instance) && project.is_none_or(is_name);
    (REFRESHING.contains(&action) && named).then(|| Lifecycle {
        action: action.to_string(),
        instance: instance.to_string(),
        project: project.unwrap_or("default").to_string(),
    })
}

/// The event of the log that an action also becomes (`INCUS_KIND`): the four facts created, started, stopped (and shutdown) and deleted.
pub fn event_kind(action: &str) -> Option<&'static str> {
    match action {
        "created" => Some("ct.created"),
        "started" => Some("ct.started"),
        "stopped" | "shutdown" => Some("ct.stopped"),
        "deleted" => Some("ct.deleted"),
        _ => None,
    }
}

/// The text of the event `kind` for the instance `name` (`INCUS_TEXT`).
pub fn event_text(kind: &str, name: &str) -> String {
    match kind {
        "ct.created" => format!("{name} was created"),
        "ct.started" => format!("{name} started"),
        "ct.stopped" => format!("{name} stopped"),
        _ => format!("{name} was deleted"),
    }
}

/// How the events of the log are held back: the same kind and instance again within a short time is one event, and a few at most in a
/// minute are written (a host shutdown or a mass delete stays a refresh).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Seconds in which the same kind and instance is one event (`DEDUP`).
    pub same: f64,
    /// Events a window lets through (`LIMIT`).
    pub per_window: usize,
    /// Seconds of a window (`WINDOW`).
    pub window: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            same: 10.0,
            per_window: 30,
            window: 60.0,
        }
    }
}

/// What the limiter says about one event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admission {
    /// Whether the event is written.
    pub write: bool,
    /// How many events the window that has just ended did not write; said once, in the journal.
    pub skipped_before: usize,
}

/// The state of the limit (`seen`, `win_start`, `win_n`, `win_skipped`).
#[derive(Debug, Default)]
pub struct Limiter {
    limits: Limits,
    seen: BTreeMap<(String, String), f64>,
    window_start: Option<f64>,
    written: usize,
    skipped: usize,
}

/// Remembered kinds and instances before the old ones are dropped.
const SEEN_LIMIT: usize = 512;

impl Limiter {
    /// A limiter with these limits.
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    /// Whether the event `kind` of `name` at `now` is written.
    pub fn admit(&mut self, kind: &str, name: &str, now: f64) -> Admission {
        let key = (kind.to_string(), name.to_string());
        if self
            .seen
            .get(&key)
            .is_some_and(|before| now - before < self.limits.same)
        {
            return Admission {
                write: false,
                skipped_before: 0,
            };
        }
        self.seen.insert(key, now);
        if self.seen.len() > SEEN_LIMIT {
            let same = self.limits.same;
            self.seen.retain(|_, before| now - *before < same);
        }
        let mut skipped_before = 0;
        if self
            .window_start
            .is_none_or(|start| now - start >= self.limits.window)
        {
            skipped_before = self.skipped;
            (self.window_start, self.written, self.skipped) = (Some(now), 0, 0);
        }
        if self.written >= self.limits.per_window {
            self.skipped += 1;
            return Admission {
                write: false,
                skipped_before,
            };
        }
        self.written += 1;
        Admission {
            write: true,
            skipped_before,
        }
    }
}

/// A burst of events, which is asked for as one refresh: it ends a short time after its last event, or at the latest a longer time after
/// its first.
#[derive(Debug, Clone, Copy, Default)]
pub struct Burst {
    first: Option<f64>,
    last: f64,
}

/// Seconds without a new event that end a burst (`COALESCE`), and the most a burst waits (`MAX_WAIT`).
pub const COALESCE: f64 = 1.0;
/// See [`COALESCE`].
pub const MAX_WAIT: f64 = 5.0;

impl Burst {
    /// An event came at `now`.
    pub fn note(&mut self, now: f64) {
        self.first.get_or_insert(now);
        self.last = now;
    }

    /// When the burst ends, if there is one: the earlier of the quiet time after its last event and the longest wait after its first.
    pub fn due(&self) -> Option<f64> {
        self.first
            .map(|first| (self.last + COALESCE).min(first + MAX_WAIT))
    }

    /// Whether the burst ends by `now`.
    pub fn ended(&self, now: f64) -> bool {
        self.due().is_some_and(|due| now >= due)
    }

    /// Whether any event waits.
    pub fn is_open(&self) -> bool {
        self.first.is_some()
    }

    /// Ends the burst.
    pub fn clear(&mut self) {
        self.first = None;
    }
}

#[cfg(test)]
mod tests;
