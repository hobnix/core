//! What the tests of the job store share.

use super::{AfterInterruptNote, DetailTarget, Details, NewJob, RequestId, Store, System};
use crate::db::tests::remove_directory;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A directory of its own for one test, removed at the end. It is not made yet: the store does that.
pub(crate) struct TemporaryDirectory(pub(super) PathBuf);

impl TemporaryDirectory {
    pub(crate) fn new() -> TemporaryDirectory {
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "hobnix-jobs-test-{}-{number}-{nanos}",
            std::process::id()
        ));
        TemporaryDirectory(path)
    }

    pub(crate) fn store(&self) -> Store {
        Store::new(&self.0)
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        remove_directory(&self.0);
    }
}

pub(super) struct FakeSystem {
    pub(super) alive: Vec<&'static str>,
    pub(super) boot: Option<f64>,
}

impl System for FakeSystem {
    fn unit_alive(&self, unit: &str) -> bool {
        self.alive.contains(&unit)
    }
    fn boot_time(&self) -> Option<f64> {
        self.boot
    }
}

pub(super) fn new_job(store: &Store, unit: &str) -> String {
    store
        .new_record(&NewJob {
            slug: "pool sync",
            description: "hs pool sync",
            unit,
            source: "cli",
            initiator: "alice",
            ..NewJob::default()
        })
        .unwrap()
}

/// The details of an `instance start` with this request id and input.
pub(super) fn sample_details(request_id: Option<&str>, input: serde_json::Value) -> Details {
    Details {
        version: 1,
        operation: "instance start".to_string(),
        input,
        plan: serde_json::json!({"steps": ["start web"], "confirm": null, "facts": {}}),
        targets: vec![DetailTarget {
            resource: "instance:web".to_string(),
            access: "changes".to_string(),
            extra: serde_json::Map::new(),
        }],
        request_id: request_id.map(|id| RequestId::try_from(id.to_string()).unwrap()),
        long: false,
        destructive: false,
        after_interrupt: AfterInterruptNote {
            word: "safe-to-repeat".to_string(),
            how: None,
            extra: serde_json::Map::new(),
        },
        extra: serde_json::Map::new(),
    }
}

pub(super) fn read_file(store: &Store, id: &str) -> String {
    fs::read_to_string(store.dir.join(format!("{id}.json"))).unwrap()
}
