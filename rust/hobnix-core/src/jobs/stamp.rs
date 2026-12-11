//! The files beside a record: the stamps of the rate limit, removed with the lock file when a job ends.

use super::store::{Store, remove_leftover};
use super::timestamp::seconds_between;
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

impl Store {
    pub(super) fn stamp_path(&self, id: &str, kind: &str) -> PathBuf {
        self.dir.join(format!("{id}.{kind}.stamp"))
    }

    /// True when the last write of this kind was less than `rate` seconds ago (mtime of the stamp file).
    pub(super) fn is_rate_limited(&self, id: &str, kind: &str) -> bool {
        match fs::metadata(self.stamp_path(id, kind)).and_then(|metadata| metadata.modified()) {
            Ok(written) => seconds_between(written, SystemTime::now()) < self.rate,
            Err(_) => false,
        }
    }

    pub(super) fn touch_stamp(&self, id: &str, kind: &str) {
        if fs::File::create(self.stamp_path(id, kind)).is_err() {
            // The record is written already, so the caller must not fail. Without a new stamp the next write of this kind may not be
            // rate limited: one write more, nothing lost.
        }
    }

    pub(super) fn remove_stamps_and_lock(&self, id: &str) {
        for kind in ["step", "progress"] {
            remove_leftover(&self.stamp_path(id, kind));
        }
        remove_leftover(&self.lock_path(id));
    }
}
