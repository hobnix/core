//! One watcher round of the hub: the change counters, the event log and the heartbeat of the collector, as `poll_counters`, `poll_events`
//! and `poll_heartbeat` of scripts/web-serve.py do them. The first look at each is the baseline: what is there is no news.

use super::{EventHub, Item};
use hobnix_core::db::events::{self, EventsAfter};
use hobnix_core::db::history_store::{EventStore, event_store};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// What the watcher saw last.
#[derive(Debug, Default)]
pub(crate) struct Watch {
    /// Topic to generation; None until the first read, which is the baseline.
    pub(crate) counters: Option<BTreeMap<String, i64>>,
    /// The newest event row seen; None until the first read.
    last_event: Option<i64>,
    /// Whether the heartbeat was fresh; None until the first look.
    collector_up: Option<bool>,
}

/// The collector is down when its heartbeat is older than `max(15, 3 * every)` seconds.
const MIN_FRESH: i64 = 15;

impl EventHub {
    /// The file of the event log by the setting `historyStore`; None when the setting is refused (no event goes by a guess).
    pub(crate) fn event_file(&self) -> Option<PathBuf> {
        let settings = self.settings();
        match event_store(&settings.settings_dir).ok()? {
            EventStore::State => Some(settings.state_db.clone()),
            EventStore::History => Some(settings.state_db.with_file_name("history.db")),
        }
    }

    /// True when the first look or the last one found the collector down.
    pub(crate) fn collector_is_down(&self) -> bool {
        self.watch().collector_up == Some(false)
    }

    /// Every topic whose generation moved gets a `changed`. A change made outside the web interface also clears the read cache; a
    /// `reads:<key>` counter is the collector keeping newer output (the event only), and a `live:<topic>` is the document of a topic.
    pub(crate) fn poll_counters(&self) {
        let Ok(now) = events::read_counters(&self.settings().state_db) else {
            return;
        };
        let before = self.watch().counters.replace(now.clone());
        let Some(before) = before else {
            return;
        };
        let moved: Vec<(&String, &i64)> = now
            .iter()
            .filter(|(topic, generation)| before.get(*topic) != Some(*generation))
            .collect();
        if moved
            .iter()
            .any(|(topic, _)| !topic.starts_with("reads:") && !topic.starts_with("live:"))
        {
            self.changed_outside();
        }
        for (topic, generation) in moved {
            if let Some(name) = topic.strip_prefix("live:") {
                self.feed(&Item::Changed {
                    topic: name.to_owned(),
                    generation: *generation,
                });
            } else if !now.contains_key(&format!("live:{topic}")) {
                // else a hook asked for a new reading and the collector answers with live:<topic>: the same event
                self.feed(&Item::Changed {
                    topic: topic.clone(),
                    generation: *generation,
                });
            }
        }
    }

    /// Every new row of the event log becomes a `domain` item.
    pub(crate) fn poll_events(&self) {
        let Some(file) = self.event_file() else {
            return;
        };
        let last = self.watch().last_event;
        let Some(last) = last else {
            if file.is_file()
                && let Ok(newest) = events::newest_event_id(&file)
            {
                self.watch().last_event = Some(newest.unwrap_or(0));
            }
            return;
        };
        let Ok(EventsAfter::Rows(rows)) =
            events::read_events_after(&file, last, events::DEFAULT_ROWS, false)
        else {
            return;
        };
        for row in rows {
            self.watch().last_event = Some(row.id);
            self.feed(&EventHub::domain(row));
        }
    }

    /// `down` or `up` once per change of the heartbeat; the first look says `down` only when it is down already.
    pub(crate) fn poll_heartbeat(&self, now: i64) {
        let Ok(beat) = events::read_heartbeat(&self.settings().state_db) else {
            return;
        };
        let alive = beat.is_some_and(|beat| {
            now.saturating_sub(beat.time) <= MIN_FRESH.max(beat.every.saturating_mul(3))
        });
        let before = self.watch().collector_up.replace(alive);
        match (before, alive) {
            (None | Some(true), false) => self.feed(&Item::Down),
            (Some(false), true) => self.feed(&Item::Up),
            (None | Some(true), true) | (Some(false), false) => {}
        }
    }
}
