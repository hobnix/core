//! `new`: a queued record for a new job.

use super::failure::failed;
use super::job_id::{clean_slug, new_id};
use super::record::{Record, non_empty};
use super::report::clean_key;
use super::store::{Claim, Store};
use super::timestamp::{format_iso, now_whole_seconds};
use crate::Result;

/// The values of `--source`.
pub const SOURCES: [&str; 4] = ["cli", "web", "timer", "extension"];
/// The values of `--kind` of `new` (ADR 0018).
pub const KINDS: [&str; 2] = ["orchestration", "step"];

/// How many ids a new record tries before it gives up.
const ID_TRIES: u32 = 10;

/// What a new job is: one field per flag of `new`. An empty text means "not given"; `source` must be one of [`SOURCES`].
#[derive(Debug, Clone, Copy, Default)]
pub struct NewJob<'a> {
    /// A short name that becomes part of the id; other characters than letters and digits become `-`.
    pub slug: &'a str,
    /// What the job does, for a person to read. Never the command line: a record holds no secret.
    pub description: &'a str,
    /// The systemd unit that runs the job; [`Store::find_unit`] and reconcile go by it.
    pub unit: &'a str,
    /// What started the job.
    pub source: &'a str,
    /// The login name of the person who started it.
    pub initiator: &'a str,
    /// The id of the orchestration job this one is part of.
    pub parent: &'a str,
    /// One of [`KINDS`], for the jobs of an orchestration.
    pub kind: &'a str,
    /// The row key (web/src/jobkey.js), cleaned as [`Store::set_key`] cleans it.
    pub key: &'a str,
}

impl Store {
    /// `new`: write a queued record, return its id.
    ///
    /// # Errors
    /// `Failed` for a source or kind that is not in [`SOURCES`] or [`KINDS`], a parent that is not a job id, a directory that cannot be
    /// made, a record that cannot be written and ids that are all in use.
    pub fn new_record(&self, job: &NewJob<'_>) -> Result<String> {
        let NewJob {
            slug,
            description,
            unit,
            source,
            initiator,
            parent,
            kind,
            key,
        } = *job;
        if !SOURCES.contains(&source) {
            return Err(failed(format!("bad source: {source}")));
        }
        if !kind.is_empty() && !KINDS.contains(&kind) {
            return Err(failed(format!("bad kind: {kind}")));
        }
        if !parent.is_empty() {
            self.path_of(parent)?;
        }
        self.ensure_dir()?;
        let queued = now_whole_seconds();
        let slug = clean_slug(slug);
        let record = Record {
            slug: Some(slug.clone()),
            description: Some(description.to_string()),
            source: Some(source.to_string()),
            initiator: non_empty(initiator),
            unit: non_empty(unit),
            queued: Some(format_iso(queued)),
            state: Some("queued".to_string()),
            version: Some(1),
            parent: non_empty(parent),
            kind: non_empty(kind),
            key: clean_key(key),
            ..Record::default()
        };
        let id = self.save_under_free_id(record, || new_id(queued, &slug))?;
        self.retention();
        Ok(id)
    }

    /// Save a new record under the first id from `next_id` that is free, return that id. An existing record is never replaced.
    fn save_under_free_id(
        &self,
        mut record: Record,
        mut next_id: impl FnMut() -> String,
    ) -> Result<String> {
        let mut refusal = None;
        for _ in 0..ID_TRIES {
            let id = next_id();
            record.id = Some(id.clone());
            match self.save_new(&record)? {
                Claim::Made => return Ok(id),
                Claim::Taken(error) => refusal = Some(error),
            }
        }
        let gave_up = failed(format!(
            "cannot write record: no free job id in {ID_TRIES} tries"
        ));
        Err(match refusal {
            Some(error) => gave_up.because(error),
            None => gave_up,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ID_TRIES;
    use crate::jobs::record::Record;
    use crate::jobs::test_support::{TemporaryDirectory, read_file};
    use crate::jobs::{NewJob, Store, valid_id};
    use std::error::Error as _;
    use std::fs;

    const FIRST: &str = "20240101-120000-pool-sync-aaaa";
    const SECOND: &str = "20240101-120000-pool-sync-bbbb";

    fn described(description: &str) -> Record {
        Record {
            description: Some(description.to_string()),
            ..Record::default()
        }
    }

    /// An id source that gives these ids in this order.
    fn ids<'a>(order: &'a [&str]) -> impl FnMut() -> String + 'a {
        let mut rest = order.iter();
        move || rest.next().unwrap().to_string()
    }

    /// The names of everything in the directory of the store, sorted.
    fn files(store: &Store) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&store.dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_taken_id_gives_another_one_and_keeps_the_first_record() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        store.ensure_dir().unwrap();
        let first = store.save_under_free_id(described("one"), ids(&[FIRST]));
        assert_eq!(first.unwrap(), FIRST);
        let before = read_file(&store, FIRST);
        let second = store.save_under_free_id(described("two"), ids(&[FIRST, SECOND]));
        assert_eq!(second.unwrap(), SECOND);
        assert_eq!(read_file(&store, FIRST), before);
        let other = store.load(SECOND).unwrap();
        assert_eq!(other.id.as_deref(), Some(SECOND));
        assert_eq!(other.description.as_deref(), Some("two"));
        assert_eq!(
            files(&store),
            [format!("{FIRST}.json"), format!("{SECOND}.json")]
        );
    }

    #[test]
    fn gives_up_after_the_limit_of_tries() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        store.ensure_dir().unwrap();
        store
            .save_under_free_id(described("one"), ids(&[FIRST]))
            .unwrap();
        let before = read_file(&store, FIRST);
        let mut tries = 0;
        let error = store
            .save_under_free_id(described("two"), || {
                tries += 1;
                FIRST.to_string()
            })
            .unwrap_err();
        assert_eq!(tries, ID_TRIES);
        assert_eq!(
            error.to_string(),
            "cannot write record: no free job id in 10 tries"
        );
        let cause = error.source().unwrap().downcast_ref::<std::io::Error>();
        assert_eq!(cause.unwrap().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(read_file(&store, FIRST), before);
        assert_eq!(files(&store), [format!("{FIRST}.json")]);
    }

    #[test]
    fn writers_that_want_the_same_id_at_once_never_share_it() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        store.ensure_dir().unwrap();
        let writers = ["one", "two", "three", "four"];
        let order = [
            FIRST,
            SECOND,
            "20240101-120000-pool-sync-cccc",
            "20240101-120000-pool-sync-dddd",
        ];
        let made: Vec<(String, &str)> = std::thread::scope(|scope| {
            let running: Vec<_> = writers
                .iter()
                .map(|name| {
                    let (store, order) = (&store, &order);
                    scope.spawn(move || {
                        let id = store.save_under_free_id(described(name), ids(order));
                        (id.unwrap(), *name)
                    })
                })
                .collect();
            running
                .into_iter()
                .map(|writer| writer.join().unwrap())
                .collect()
        });
        for (id, name) in &made {
            let record = store.load(id).unwrap();
            assert_eq!(record.description.as_deref(), Some(*name), "{id}");
        }
        assert_eq!(files(&store), order.map(|id| format!("{id}.json")));
    }

    fn queue_cafe_sync(store: &Store) -> String {
        store
            .new_record(&NewJob {
                slug: "-- Pool/Sync!! --",
                description: "Café sync",
                unit: "hs-job-x-1",
                source: "web",
                ..NewJob::default()
            })
            .unwrap()
    }

    #[test]
    fn new_writes_the_documented_record() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = queue_cafe_sync(&store);
        assert!(valid_id(&id), "{id}");
        assert!(id.contains("-Pool-Sync-"));
        let text = read_file(&store, &id);
        let keys = [
            "id",
            "slug",
            "description",
            "source",
            "initiator",
            "unit",
            "queued",
            "started",
            "ended",
            "state",
            "exit",
            "step",
            "progress",
            "error",
            "result",
            "cancel",
            "version",
        ];
        let mut rest = text.as_str();
        for key in keys {
            rest = rest.split_once(&format!("\n  \"{key}\": ")).unwrap().1;
        }
        assert!(text.contains("\"description\": \"Café sync\""));
        assert!(text.contains("\"initiator\": null"));
        assert!(text.contains("\"state\": \"queued\""));
        assert!(text.contains(
            "\"version\": 1,\n  \"parent\": null,\n  \"kind\": null,\n  \"waiting\": null,\n  \"key\": null\n}\n"
        ));
    }

    #[test]
    fn new_writes_the_cleaned_row_key_and_an_old_record_without_one_still_reads() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = store
            .new_record(&NewJob {
                slug: "ct-stop-web",
                description: "stop the instance",
                source: "web",
                key: " ct web stop;$(x) ",
                ..NewJob::default()
            })
            .unwrap();
        assert_eq!(
            store.load(&id).unwrap().key.as_deref(),
            Some("ct web stopx")
        );
        let path = store.dir.join(format!("{id}.json"));
        let text = read_file(&store, &id).replace(",\n  \"key\": \"ct web stopx\"", "");
        assert!(!text.contains("\"key\""), "{text}");
        fs::write(&path, text).unwrap();
        assert_eq!(store.load(&id).unwrap().key, None);
    }

    #[cfg(unix)]
    #[test]
    fn new_sets_the_documented_file_modes() {
        use std::os::unix::fs::PermissionsExt;
        use std::path::Path;
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let id = queue_cafe_sync(&store);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&store.dir), 0o755);
        assert_eq!(mode(&store.dir.join(format!("{id}.json"))), 0o644);
    }

    #[test]
    fn new_refuses_unknown_values_and_names_an_empty_slug() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let job = NewJob {
            slug: "x",
            description: "d",
            source: "cli",
            ..NewJob::default()
        };
        let refusal = |refused: NewJob<'_>| store.new_record(&refused).unwrap_err().to_string();
        assert_eq!(
            refusal(NewJob {
                source: "bogus",
                ..job
            }),
            "bad source: bogus"
        );
        assert_eq!(
            refusal(NewJob {
                kind: "bogus",
                ..job
            }),
            "bad kind: bogus"
        );
        assert_eq!(
            refusal(NewJob {
                parent: "bogus",
                ..job
            }),
            "bad job id"
        );
        let unnamed = store.new_record(&NewJob { slug: "!!!", ..job }).unwrap();
        assert!(unnamed.contains("-job-"));
    }
}
