//! The files of ended jobs that have a row in `history.db` (ADR 0043, step S3): `<id>.json` becomes `<id>.json.moved`.
//!
//! Only while the setting `historyStore` says history. The `.moved` file stays one release as the way back; `hs history back` renames it
//! again (step S4). Retention counts `<id>.json` files only, so a moved file is not pruned by the 200 files or 30 days rule.

use super::store::{Store, record_id};
use crate::db::history::HistoryDb;
use std::fs;

/// The ending of a record file that has moved to `history.db`.
pub(super) const MOVED_ENDING: &str = ".moved";

impl Store {
    /// Rename the file of one ended job when its row is there; a lost rename changes nothing, the reader takes file or row.
    pub(super) fn retire_file(&self, id: &str) {
        let Some(history) = self.history_path() else {
            return;
        };
        let Ok(path) = self.path_of(id) else {
            return;
        };
        let has_row = HistoryDb::open_existing(history)
            .ok()
            .and_then(|db| db.job_record_text(id).ok())
            .is_some_and(|text| text.is_some());
        if !has_row {
            return;
        }
        let mut target = path.clone().into_os_string();
        target.push(MOVED_ENDING);
        // best effort: the file stays, and the next move takes it again
        fs::rename(&path, target).unwrap_or_default();
    }

    /// Rename the files of all ended jobs that have a row; how many were renamed. Active jobs and jobs without a row keep their file.
    pub fn retire_ended_files(&self) -> usize {
        let Some(names) = self.record_file_names() else {
            return 0;
        };
        let mut renamed = 0;
        for name in names {
            let Some(id) = record_id(&name) else {
                continue;
            };
            let ended = self.load(id).is_ok_and(|record| !record.is_active());
            if ended && self.path_of(id).is_ok_and(|path| path.exists()) {
                self.retire_file(id);
                if self.path_of(id).is_ok_and(|path| !path.exists()) {
                    renamed += 1;
                }
            }
        }
        renamed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::TempDir;
    use crate::jobs::NewJob;

    fn store(dir: &TempDir, history: bool) -> Store {
        fs::create_dir_all(dir.0.join("settings")).unwrap();
        if history {
            fs::write(dir.0.join("settings").join("historyStore"), "history\n").unwrap();
            drop(HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap());
        }
        let config =
            crate::system::Config::from_variables([("HS_STATE_DIR", dir.0.as_os_str().to_owned())]);
        Store::new(dir.0.join("jobs")).mirrored_to_history(&config)
    }

    fn new_job(store: &Store) -> String {
        store
            .new_record(&NewJob {
                slug: "move",
                description: "d",
                unit: "hs-job-x",
                source: "cli",
                ..NewJob::default()
            })
            .unwrap()
    }

    fn files(dir: &TempDir, id: &str) -> (bool, bool) {
        let base = dir.0.join("jobs").join(format!("{id}.json"));
        (
            base.exists(),
            dir.0.join("jobs").join(format!("{id}.json.moved")).exists(),
        )
    }

    #[test]
    fn an_ended_job_with_a_row_keeps_only_the_moved_file_and_loads_from_the_row() {
        let dir = TempDir::new("moved-ended");
        let store = store(&dir, true);
        let id = new_job(&store);
        store.run(&id).unwrap();
        assert_eq!(
            files(&dir, &id),
            (true, false),
            "a running job keeps its file"
        );
        store.finish(&id, 0).unwrap();
        assert_eq!(files(&dir, &id), (false, true));
        let record = store.load(&id).unwrap();
        assert_eq!(record.state.as_deref(), Some("ok"));
    }

    #[test]
    fn the_setting_state_keeps_every_file() {
        let dir = TempDir::new("moved-state");
        let store = store(&dir, false);
        let id = new_job(&store);
        store.run(&id).unwrap();
        store.finish(&id, 0).unwrap();
        assert_eq!(files(&dir, &id), (true, false));
        assert_eq!(store.retire_ended_files(), 0);
    }

    #[test]
    fn a_file_without_a_row_stays_and_the_move_renames_it_once_the_row_is_there() {
        let dir = TempDir::new("moved-late");
        let plain = store(&dir, false);
        let id = new_job(&plain);
        plain.run(&id).unwrap();
        plain.finish(&id, 0).unwrap();
        let running = new_job(&plain);
        plain.run(&running).unwrap();
        // the setting is switched later and the import takes the file
        fs::write(dir.0.join("settings").join("historyStore"), "history\n").unwrap();
        let mut db = HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap();
        db.import_job_records(&dir.0.join("jobs")).unwrap();
        drop(db);
        let mirrored = store(&dir, true);
        assert_eq!(mirrored.retire_ended_files(), 1);
        assert_eq!(files(&dir, &id), (false, true));
        assert_eq!(files(&dir, &running), (true, false));
        assert_eq!(
            mirrored.retire_ended_files(),
            0,
            "the second run finds nothing"
        );
    }

    #[test]
    fn moved_files_are_not_records_for_the_retention() {
        assert_eq!(record_id("a.json.moved"), None);
    }
}
