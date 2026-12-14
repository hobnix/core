//! The list of the job records for `hs sys jobs records` and `children` (scripts/job-records.py is the contract, byte for byte): the record
//! files and, when the setting `historyStore` says history, the rows of `history.db` for the jobs that have no file any more (ADR 0043, S2).

use super::store::{Store, record_id};
use crate::Result;
use crate::db::history::HistoryDb;
use crate::jobs::valid_id;
use serde_json::Value;
use std::fs;

/// The most rows a list has, as job-records.py has.
const MOST: usize = 500;
const DEFAULT: usize = 50;

/// What a list asks for.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ListRequest {
    /// Only jobs in this state; empty: any.
    pub state: String,
    /// Only the sub-jobs of this job, oldest first.
    pub parent: Option<String>,
    /// How many, at most; none: 50. Never above 500.
    pub limit: Option<usize>,
}

/// One cell: nothing is `-`, white space runs become one space, an empty text is `-` (the `cell` of job-records.py).
fn cell(value: Option<&Value>) -> String {
    let text = match value {
        None | Some(Value::Null) => return "-".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    };
    let mut words = String::new();
    let mut gap = false;
    for character in text.chars() {
        if matches!(character, '\t' | '\r' | '\n') {
            gap = true;
        } else {
            if gap {
                words.push(' ');
                gap = false;
            }
            words.push(character);
        }
    }
    if gap {
        words.push(' ');
    }
    let trimmed = words.trim();
    if trimmed.is_empty() {
        "-".to_string()
    } else {
        trimmed.to_string()
    }
}

fn line_of(id: &str, record: &Value) -> String {
    let empty = Value::Object(serde_json::Map::new());
    let step = record
        .get("step")
        .filter(|entry| entry.is_object())
        .unwrap_or(&empty);
    let progress = record
        .get("progress")
        .filter(|entry| entry.is_object())
        .unwrap_or(&empty);
    let cells = [
        id.to_string(),
        cell(record.get("slug")),
        cell(record.get("description")),
        cell(record.get("state")),
        cell(record.get("queued")),
        cell(record.get("started")),
        cell(record.get("ended")),
        cell(record.get("exit")),
        cell(step.get("n")),
        cell(step.get("of")),
        cell(step.get("text")),
        cell(progress.get("done")),
        cell(progress.get("total")),
        cell(progress.get("unit")),
        cell(record.get("key")),
    ];
    format!("{}\n", cells.join("\t"))
}

fn matches(value: &Value, request: &ListRequest) -> bool {
    let state_ok = request.state.is_empty()
        || value.get("state").and_then(Value::as_str) == Some(request.state.as_str());
    let parent_ok = request
        .parent
        .as_deref()
        .is_none_or(|parent| value.get("parent").and_then(Value::as_str) == Some(parent));
    state_ok && parent_ok
}

impl Store {
    /// The ids of the record files that can be records, as job-records.py reads them: every `*.json` whose name is a job id.
    fn file_ids(&self) -> Vec<String> {
        self.record_file_names()
            .unwrap_or_default()
            .iter()
            .filter_map(|name| record_id(name).map(str::to_string))
            .filter(|id| valid_id(id))
            .collect()
    }

    fn file_value(&self, id: &str) -> Option<Value> {
        let bytes = fs::read(self.path_of(id).ok()?).ok()?;
        serde_json::from_slice::<Value>(&bytes)
            .ok()
            .filter(Value::is_object)
    }

    /// The list, one tab separated line for each job. A job that has a file is shown from the file (it is the newer text while the file is
    /// there); a job that has only a row is shown from the row.
    ///
    /// # Errors
    /// `Refused` for a parent that is no job id.
    pub fn list_records(&self, request: &ListRequest) -> Result<String> {
        if let Some(parent) = &request.parent
            && !valid_id(parent)
        {
            return Err(crate::Error::refused("bad job id"));
        }
        let limit = request.limit.unwrap_or(DEFAULT).min(MOST);
        let oldest_first = request.parent.is_some();
        let mut ids = self.file_ids();
        ids.sort();
        if !oldest_first {
            ids.reverse();
        }
        let mut entries: Vec<(String, Value)> = ids
            .into_iter()
            .filter_map(|id| self.file_value(&id).map(|value| (id, value)))
            .filter(|(_, value)| matches(value, request))
            .collect();
        let wanted = i64::try_from(limit).unwrap_or(i64::MAX);
        if let Some(rows) = self.history_rows(request, wanted, oldest_first) {
            for (id, text) in rows {
                if entries.iter().any(|(known, _)| *known == id) {
                    continue;
                }
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    entries.push((id, value));
                }
            }
        }
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        if !oldest_first {
            entries.reverse();
        }
        Ok(entries
            .iter()
            .take(limit)
            .map(|(id, value)| line_of(id, value))
            .collect())
    }

    /// The rows of `history.db` for this request, best effort: none when the setting does not name it or it cannot be read.
    fn history_rows(
        &self,
        request: &ListRequest,
        limit: i64,
        oldest_first: bool,
    ) -> Option<Vec<(String, String)>> {
        let path = self.history_path()?;
        let rows = HistoryDb::open_existing(path).and_then(|db| {
            db.job_record_texts(
                &request.state,
                request.parent.as_deref(),
                limit,
                oldest_first,
            )
        });
        match rows {
            Ok(rows) => Some(rows),
            Err(error) => {
                // the file is private (root): a reader that is not root sees only the files, and says so
                let line = crate::log::format(
                    crate::log::Level::Warn,
                    "history_job_rows_not_read",
                    &[("error", &error.to_string())],
                );
                // best effort: a lost line changes nothing
                std::io::Write::write_all(&mut std::io::stderr(), format!("{line}\n").as_bytes())
                    .unwrap_or_default();
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::history::HistoryDb;
    use crate::db::tests::TempDir;
    use crate::jobs::NewJob;

    fn store(dir: &TempDir, mirrored: bool) -> Store {
        fs::create_dir_all(dir.0.join("settings")).unwrap();
        if mirrored {
            fs::write(dir.0.join("settings").join("historyStore"), "history\n").unwrap();
            drop(HistoryDb::open_or_create(&dir.0.join("history.db")).unwrap());
        }
        let config =
            crate::system::Config::from_variables([("HS_STATE_DIR", dir.0.as_os_str().to_owned())]);
        Store::new(dir.0.join("jobs")).mirrored_to_history(&config)
    }

    fn ended_job(store: &Store, slug: &str, description: &str) -> String {
        let id = store
            .new_record(&NewJob {
                slug,
                description,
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
    fn a_line_has_fifteen_cells_with_dashes_and_a_tab_in_a_text_is_a_space() {
        let dir = TempDir::new("list-cells");
        let store = store(&dir, false);
        let id = ended_job(&store, "alpha", "first\tjob");
        let list = store.list_records(&ListRequest::default()).unwrap();
        let cells: Vec<&str> = list.trim_end().split('\t').collect();
        assert_eq!(cells.len(), 15);
        assert_eq!(&cells[..4], [id.as_str(), "alpha", "first job", "ok"]);
        assert_eq!(cells[8], "-");
        assert_eq!(cells[7], "0");
    }

    #[test]
    fn a_job_with_only_a_row_is_listed_and_a_file_wins_over_its_row() {
        let dir = TempDir::new("list-rows");
        let store = store(&dir, true);
        let gone = ended_job(&store, "gone", "will lose its file");
        let kept = ended_job(&store, "kept", "keeps its file");
        // both files were renamed (ADR 0043, S3): the second job gets its file back, the first has only its row
        fs::rename(
            dir.0.join("jobs").join(format!("{kept}.json.moved")),
            dir.0.join("jobs").join(format!("{kept}.json")),
        )
        .unwrap();
        let list = store.list_records(&ListRequest::default()).unwrap();
        let ids: Vec<&str> = list
            .lines()
            .map(|line| line.split('\t').next().unwrap())
            .collect();
        assert!(
            ids.contains(&gone.as_str()) && ids.contains(&kept.as_str()),
            "{ids:?}"
        );
        assert_eq!(ids.len(), 2, "a job with a file is not listed twice");
        // a row is the record that was stored: get reads it too
        let text = String::from_utf8(store.get(&gone).unwrap()).unwrap();
        assert!(text.contains("\"state\": \"ok\""), "{text}");
        // the state filter and the limit apply to both
        let failed = ListRequest {
            state: "failed".to_string(),
            ..ListRequest::default()
        };
        assert_eq!(store.list_records(&failed).unwrap(), "");
        let one = ListRequest {
            limit: Some(1),
            ..ListRequest::default()
        };
        assert_eq!(store.list_records(&one).unwrap().lines().count(), 1);
    }

    #[test]
    fn a_parent_that_is_no_job_id_is_refused() {
        let dir = TempDir::new("list-parent");
        let store = store(&dir, false);
        let request = ListRequest {
            parent: Some("nope".to_string()),
            ..ListRequest::default()
        };
        assert!(matches!(
            store.list_records(&request),
            Err(crate::Error::Refused(_))
        ));
    }
}
