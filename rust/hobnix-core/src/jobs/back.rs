//! The way back of the job records (ADR 0043, step S4): the files of a server on `historyStore = state` are there again.
//!
//! `<id>.json.moved` is renamed to `<id>.json`, and a job that has only a row gets its file from the stored whole record. Only the jobs that
//! the old rules keep (the newest `KEEP_COUNT` or the ones ended within `KEEP_DAYS`) are written, or the first retention would remove the rest.

use super::moved::MOVED_ENDING;
use super::retention::{KEEP_COUNT, KEEP_DAYS};
use super::store::{Store, record_id};
use super::timestamp::{now_epoch_seconds, parse_iso, seconds_as_float};
use crate::db::history::HistoryDb;
use crate::{Error, Result};
use std::fs;

/// What the way back did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct JobsBack {
    /// Files renamed from `<id>.json.moved` back to `<id>.json`.
    pub renamed: usize,
    /// Files written from a stored record.
    pub written: usize,
}

impl Store {
    /// Give the job files back, see the module. The rows stay in `history.db`.
    ///
    /// # Errors
    /// `Failed` when the folder cannot be made or read, or a record cannot be written; what was done before stays.
    pub fn give_back_files(&self, history: &HistoryDb) -> Result<JobsBack> {
        fs::create_dir_all(&self.dir).map_err(|error| {
            Error::failed(format!("cannot make {}: {error}", self.dir.display())).because(error)
        })?;
        let mut back = JobsBack {
            renamed: self.rename_moved_files()?,
            written: 0,
        };
        let limit = now_epoch_seconds() - KEEP_DAYS * 86_400.0;
        let rows = history.job_record_texts("", None, i64::MAX, false)?;
        for (position, (id, text)) in rows.iter().enumerate() {
            let path = self.path_of(id)?;
            if path.exists() || !(position < KEEP_COUNT || ended_after(text, limit)) {
                continue;
            }
            Self::write_text(&path, text)?;
            back.written += 1;
        }
        Ok(back)
    }

    fn rename_moved_files(&self) -> Result<usize> {
        let entries = fs::read_dir(&self.dir).map_err(|error| {
            Error::failed(format!("cannot read {}: {error}", self.dir.display())).because(error)
        })?;
        let mut renamed = 0;
        for name in entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok()) {
            let Some(base) = name.strip_suffix(MOVED_ENDING) else {
                continue;
            };
            let target = self.dir.join(base);
            if record_id(base).is_some() && !target.exists() {
                fs::rename(self.dir.join(&name), &target).map_err(|error| {
                    Error::failed(format!("cannot rename {name}: {error}")).because(error)
                })?;
                renamed += 1;
            }
        }
        Ok(renamed)
    }

    /// Atomic write of a stored record text, mode 0644, as a record file is written.
    fn write_text(path: &std::path::Path, text: &str) -> Result<()> {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let mut temporary = path.as_os_str().to_os_string();
        temporary.push(format!(".{}.back.tmp", std::process::id()));
        let temporary = std::path::PathBuf::from(temporary);
        let written = (|| {
            let mut file = fs::File::create(&temporary)?;
            file.write_all(text.as_bytes())?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))?;
            fs::rename(&temporary, path)
        })();
        written.map_err(|error| {
            fs::remove_file(&temporary).unwrap_or_default();
            Error::failed(format!("cannot write {}: {error}", path.display())).because(error)
        })
    }
}

/// True when the record says it ended after the time (seconds since the epoch); a record without a readable end counts as young.
fn ended_after(text: &str, limit: f64) -> bool {
    let ended = serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|value| value.get("ended")?.as_str().and_then(parse_iso));
    ended.is_none_or(|seconds| seconds_as_float(seconds) > limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::TempDir;
    use crate::jobs::NewJob;

    fn store(dir: &TempDir) -> Store {
        fs::create_dir_all(dir.0.join("settings")).unwrap();
        fs::write(dir.0.join("settings").join("historyStore"), "history\n").unwrap();
        drop(HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap());
        let config =
            crate::system::Config::from_variables([("HS_STATE_DIR", dir.0.as_os_str().to_owned())]);
        Store::new(dir.0.join("jobs")).mirrored_to_history(&config)
    }

    fn ended(store: &Store, slug: &str) -> String {
        let id = store
            .new_record(&NewJob {
                slug,
                description: "d",
                unit: "hs-job-x",
                source: "cli",
                ..NewJob::default()
            })
            .unwrap();
        store.run(&id).unwrap();
        store.finish(&id, 0).unwrap();
        id
    }

    #[test]
    fn moved_files_come_back_and_a_row_without_file_is_written_whole() {
        let dir = TempDir::new("back-files");
        let store = store(&dir);
        let renamed = ended(&store, "renamed");
        let lost = ended(&store, "lost");
        let jobs = dir.0.join("jobs");
        assert!(jobs.join(format!("{renamed}.json.moved")).is_file());
        // a job whose moved file is gone is a row only
        fs::remove_file(jobs.join(format!("{lost}.json.moved"))).unwrap();
        let history = HistoryDb::open_existing(&dir.0.join("history.db")).unwrap();
        let back = store.give_back_files(&history).unwrap();
        assert_eq!(
            back,
            JobsBack {
                renamed: 1,
                written: 1
            }
        );
        for id in [&renamed, &lost] {
            let text = fs::read_to_string(jobs.join(format!("{id}.json"))).unwrap();
            let record: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(record["state"], "ok");
            assert!(!jobs.join(format!("{id}.json.moved")).exists());
        }
        // the file is the stored record, whole
        let stored = history.job_record_text(&lost).unwrap().unwrap();
        assert_eq!(
            fs::read_to_string(jobs.join(format!("{lost}.json"))).unwrap(),
            format!("{stored}\n")
        );
        assert_eq!(
            store.give_back_files(&history).unwrap(),
            JobsBack::default(),
            "a second run finds nothing to do"
        );
    }

    #[test]
    fn an_old_row_beyond_the_count_is_not_written_and_a_file_is_never_replaced() {
        let dir = TempDir::new("back-old");
        let store = store(&dir);
        let mut history = HistoryDb::open_existing(&dir.0.join("history.db")).unwrap();
        let old = r#"{"id":"20200101-000000-old-abcd","slug":"old","state":"ok","queued":"2020-01-01T00:00:00Z","ended":"2020-01-01T00:00:05Z","version":1}"#;
        let old_record: crate::jobs::Record = serde_json::from_str(old).unwrap();
        history.record_job(&old_record, old).unwrap();
        // 200 younger rows come first, so this one is beyond the count and old
        for number in 0..KEEP_COUNT {
            let id = format!("20240101-{number:06}-new-abcd");
            let text = format!(
                r#"{{"id":"{id}","slug":"new","state":"ok","queued":"2024-01-01T00:00:00Z","ended":"2024-01-01T00:00:05Z","version":1}}"#
            );
            let record: crate::jobs::Record = serde_json::from_str(&text).unwrap();
            history.record_job(&record, &text).unwrap();
        }
        fs::create_dir_all(dir.0.join("jobs")).unwrap();
        let kept = dir.0.join("jobs").join("20240101-000000-new-abcd.json");
        fs::write(&kept, "mine").unwrap();
        let back = store.give_back_files(&history).unwrap();
        assert_eq!(back.written, KEEP_COUNT - 1);
        assert_eq!(fs::read_to_string(&kept).unwrap(), "mine");
        assert!(
            !dir.0
                .join("jobs")
                .join("20200101-000000-old-abcd.json")
                .exists()
        );
    }
}
