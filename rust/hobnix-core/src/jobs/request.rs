//! Request ids (ADR 0038 JR5, ADR 0036 OP9): a click that is sent twice starts one core job, not two.

use super::create::NewJob;
use super::details::Details;
use super::failure::{failed, strerror};
use super::record::ErrorInfo;
use super::store::{Store, record_id};
use super::timestamp::{floor_seconds, now_epoch_seconds, now_iso, parse_iso};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs;

/// The longest request id.
const REQUEST_ID_LENGTH: usize = 64;

/// How long a request id names its job, counted from the job's `queued` time.
pub const REQUEST_ID_SECONDS: i64 = 24 * 60 * 60;

/// A request id (JR5, ADR 0036 OP9): 1 to 64 characters of `A-Z a-z 0-9 - _`; the web sends one per click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RequestId(String);

impl RequestId {
    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// An id whose text a stricter check passed already (an `Idempotency-Key`: the same characters, 16 to 64 of them).
    pub(crate) fn from_checked(text: String) -> RequestId {
        RequestId(text)
    }

    /// The request id the web passed to this command (`HS_REQUEST_ID`, set by `scripts/web-serve.py` for a Start), if any (JR5).
    /// A caller of [`crate::runner::start_change`] passes it on as `request`. An empty variable counts as none.
    ///
    /// # Errors
    ///
    /// `Refused` when the variable is set but is no valid request id.
    pub fn from_env() -> Result<Option<RequestId>> {
        match std::env::var("HS_REQUEST_ID") {
            Ok(text) => Self::from_env_value(Some(&text)),
            Err(std::env::VarError::NotPresent) => Self::from_env_value(None),
            Err(std::env::VarError::NotUnicode(_)) => Err(Error::refused("bad request id")),
        }
    }

    /// [`RequestId::from_env`] for the value of the variable (`None` = not set).
    fn from_env_value(value: Option<&str>) -> Result<Option<RequestId>> {
        match value {
            None | Some("") => Ok(None),
            Some(text) => RequestId::try_from(text.to_string()).map(Some),
        }
    }
}

impl TryFrom<String> for RequestId {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        // the length first: a long text is refused before its characters are looked at
        let allowed =
            |character: char| character.is_ascii_alphanumeric() || matches!(character, '-' | '_');
        if text.is_empty() || text.len() > REQUEST_ID_LENGTH || !text.chars().all(allowed) {
            return Err(Error::refused("bad request id"));
        }
        Ok(RequestId(text))
    }
}

impl From<RequestId> for String {
    fn from(id: RequestId) -> String {
        id.0
    }
}

/// What `claim_core_job` found.
#[derive(Debug, PartialEq, Eq)]
pub enum Claimed {
    /// A new job with this id; its details are written.
    New(String),
    /// The job this request id started already, with the same operation and input.
    Existing(String),
}

/// Same operation, same input: the same request sent again.
fn matches_request(earlier: &Details, details: &Details) -> bool {
    earlier.operation == details.operation && earlier.input == details.input
}

impl Store {
    /// Start a core job once per request id: the job that id started within [`REQUEST_ID_SECONDS`], else a new record with its
    /// details.
    ///
    /// A refused request id makes no record: the refusal comes before `new_record`, so there is no job that could end `failed` with
    /// the category `refused` (the owner's rule for a refused job applies to a job that has a record, which step 4 starts).
    ///
    /// # Errors
    /// `Refused` for a request id that started another request; `Failed` when the directory cannot be locked or read (fails closed:
    /// no second job for a request id that could not be checked), or the record or its details cannot be written (a record without
    /// details ends failed).
    pub fn claim_core_job(&self, job: &NewJob<'_>, details: &Details) -> Result<Claimed> {
        self.claim_core_job_at(job, details, now_epoch_seconds())
    }

    /// [`Store::claim_core_job`] at the time `now` (seconds since 1970), for tests with their own clock.
    pub(super) fn claim_core_job_at(
        &self,
        job: &NewJob<'_>,
        details: &Details,
        now: f64,
    ) -> Result<Claimed> {
        self.ensure_dir()?;
        // held until the end: no other claim looks between the search and the new record
        let _claim = self.lock_directory()?;
        if let Some(request) = &details.request_id
            && let Some(id) = self.find_request(request, details, floor_seconds(now))?
        {
            return Ok(Claimed::Existing(id));
        }
        let id = self.new_record(job)?;
        self.save_details_or_end(&id, details)?;
        Ok(Claimed::New(id))
    }

    /// The job the request id of `details` started within [`REQUEST_ID_SECONDS`], as [`Store::claim_core_job`] finds it, without a
    /// claim: a start looks for it before it checks the locks, so that a repeated request gets its job even while that job runs.
    /// None for details without a request id, and while the directory does not exist.
    ///
    /// # Errors
    /// As [`Store::claim_core_job`]: `Refused` for a request id that started another request; `Failed` when the directory cannot be
    /// locked or read.
    pub fn find_core_job(&self, details: &Details) -> Result<Option<String>> {
        let Some(request) = &details.request_id else {
            return Ok(None);
        };
        if !self.dir.is_dir() {
            return Ok(None);
        }
        let _claim = self.lock_directory()?;
        self.find_request(request, details, floor_seconds(now_epoch_seconds()))
    }

    /// An exclusive lock on the directory itself (flock): no file of its own appears in it.
    fn lock_directory(&self) -> Result<fs::File> {
        let cannot_lock = |error: std::io::Error| {
            failed(format!(
                "cannot lock the job directory: {}",
                strerror(&error)
            ))
            .because(error)
        };
        let directory = fs::File::open(&self.dir).map_err(cannot_lock)?;
        directory.lock().map_err(cannot_lock)?;
        Ok(directory)
    }

    /// The job that `request` started within [`REQUEST_ID_SECONDS`] before `now`. Fails closed: a directory, an entry or a details
    /// file that cannot be read is an error, because the job of this request id might be the one not seen. A record or details file
    /// that can be read but holds no record or no details of this version is no job of a request id and is passed over.
    fn find_request(
        &self,
        request: &RequestId,
        details: &Details,
        now: i64,
    ) -> Result<Option<String>> {
        for id in self.all_record_ids()? {
            if !self.queued_within(&id, now) {
                continue;
            }
            let Some(earlier) = self.load_valid_details(&id)? else {
                continue;
            };
            if earlier.request_id.as_ref() != Some(request) {
                continue;
            }
            if !matches_request(&earlier, details) {
                return Err(Error::refused(
                    "this request id was used for another request",
                ));
            }
            return Ok(Some(id));
        }
        Ok(None)
    }

    /// The ids of all records. Unlike `record_file_names`, an entry that cannot be read is an error, not a gap.
    fn all_record_ids(&self) -> Result<Vec<String>> {
        let cannot_list = |error: std::io::Error| {
            failed(format!(
                "cannot read the job directory: {}",
                strerror(&error)
            ))
            .because(error)
        };
        let mut ids = Vec::new();
        for entry in fs::read_dir(&self.dir).map_err(cannot_list)? {
            let name = entry.map_err(cannot_list)?.file_name();
            // a name that is not UTF-8 is no record: `record_file_names` passes it over too
            if let Some(id) = name.to_str().and_then(record_id) {
                ids.push(id.to_string());
            }
        }
        Ok(ids)
    }

    /// Whether the job `id` was queued less than [`REQUEST_ID_SECONDS`] before `now`.
    fn queued_within(&self, id: &str, now: i64) -> bool {
        let queued = self
            .load(id)
            .ok()
            .and_then(|record| record.queued.as_deref().and_then(parse_iso));
        queued
            .and_then(|queued| now.checked_sub(queued))
            .is_some_and(|age| age < REQUEST_ID_SECONDS)
    }

    /// Write the details of a new job; when that fails the job ends failed (JR20: a core job without its details never starts).
    pub(super) fn save_details_or_end(&self, id: &str, details: &Details) -> Result<()> {
        let Err(error) = self.save_details(id, details) else {
            return Ok(());
        };
        let ended = self.update(id, |record| {
            record.state = Some("failed".to_string());
            record.ended = Some(now_iso());
            record.error = Some(ErrorInfo {
                category: "details".to_string(),
                message: "cannot write job details".to_string(),
                ..ErrorInfo::default()
            });
            Ok(())
        });
        if ended.is_err() {
            // Nothing more to do: the details error is the one the caller reports, and the record stays queued with nothing to run it.
        }
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::test_support::{TemporaryDirectory, sample_details};
    use crate::jobs::timestamp::seconds_as_float;
    use serde_json::json;

    fn web_job() -> NewJob<'static> {
        NewJob {
            slug: "instance start",
            description: "start web",
            unit: "hs-job-instance-start-1",
            source: "web",
            ..NewJob::default()
        }
    }

    fn refusal(result: Result<Claimed>) -> String {
        let error = result.unwrap_err();
        assert!(matches!(error, Error::Refused(_)), "{error:?}");
        error.to_string()
    }

    #[test]
    fn the_request_id_from_the_web_is_read_from_its_variable() {
        assert_eq!(RequestId::from_env_value(None).unwrap(), None);
        assert_eq!(RequestId::from_env_value(Some("")).unwrap(), None);
        let id = RequestId::from_env_value(Some("0b6f-Click_1"))
            .unwrap()
            .unwrap();
        assert_eq!(id.as_str(), "0b6f-Click_1");
        let too_long = "x".repeat(65);
        for bad in ["a b", too_long.as_str()] {
            let error = RequestId::from_env_value(Some(bad)).unwrap_err();
            assert!(matches!(error, Error::Refused(_)), "{error:?}");
        }
    }

    /// The `queued` time of a job, in seconds.
    fn queued(store: &Store, id: &str) -> f64 {
        let text = store.load(id).unwrap().queued.unwrap();
        seconds_as_float(parse_iso(&text).unwrap())
    }

    #[cfg(unix)]
    #[test]
    fn a_request_id_names_one_job_for_a_day() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let first = sample_details(Some("click-1"), json!({"name": "web"}));
        let Claimed::New(id) = store.claim_core_job(&web_job(), &first).unwrap() else {
            panic!("the first claim makes a job");
        };
        assert_eq!(store.load_details(&id).unwrap(), Some(first.clone()));
        let at = queued(&store, &id);
        let within = at + 86_399.0;
        let again = store.claim_core_job_at(&web_job(), &first, within);
        assert_eq!(again.unwrap(), Claimed::Existing(id.clone()));
        assert_eq!(store.record_file_names().unwrap().len(), 1);
        let other_input = sample_details(Some("click-1"), json!({"name": "db"}));
        assert_eq!(
            refusal(store.claim_core_job_at(&web_job(), &other_input, within)),
            "this request id was used for another request"
        );
        let mut other_operation = first.clone();
        other_operation.operation = "instance stop".to_string();
        assert_eq!(
            refusal(store.claim_core_job_at(&web_job(), &other_operation, within)),
            "this request id was used for another request"
        );
        assert_eq!(store.record_file_names().unwrap().len(), 1);
        let a_day_later = store.claim_core_job_at(&web_job(), &first, at + 86_400.0);
        assert!(matches!(a_day_later.unwrap(), Claimed::New(later) if later != id));
    }

    #[cfg(unix)]
    #[test]
    fn without_a_request_id_every_claim_is_new() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let details = sample_details(None, json!({}));
        for _ in 0..2 {
            assert!(matches!(
                store.claim_core_job(&web_job(), &details).unwrap(),
                Claimed::New(_)
            ));
        }
        assert_eq!(store.record_file_names().unwrap().len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn records_without_readable_details_are_skipped() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let without = store.new_record(&web_job()).unwrap();
        let broken = store.new_record(&web_job()).unwrap();
        fs::write(store.details_path(&broken).unwrap(), "{oops").unwrap();
        let details = sample_details(Some("click-1"), json!({}));
        let claimed = store.claim_core_job(&web_job(), &details).unwrap();
        assert!(matches!(claimed, Claimed::New(id) if id != without && id != broken));
    }

    #[cfg(unix)]
    #[test]
    fn details_that_cannot_be_read_stop_the_claim() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let unreadable = store.new_record(&web_job()).unwrap();
        fs::create_dir(store.details_path(&unreadable).unwrap()).unwrap();
        let details = sample_details(Some("click-1"), json!({}));
        let error = store.claim_core_job(&web_job(), &details).unwrap_err();
        assert!(matches!(error, Error::Failed(_)), "{error:?}");
        assert!(
            error
                .to_string()
                .starts_with(&format!("cannot read job details {unreadable}: ")),
            "{error}"
        );
        assert_eq!(store.record_file_names().unwrap().len(), 1, "no second job");
        let without_request = sample_details(None, json!({}));
        assert!(matches!(
            store.claim_core_job(&web_job(), &without_request).unwrap(),
            Claimed::New(_)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_that_cannot_be_read_stops_the_claim() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        store.ensure_dir().unwrap();
        let details = sample_details(Some("click-1"), json!({}));
        let request = details.request_id.as_ref().unwrap();
        assert_eq!(store.find_request(request, &details, 0).unwrap(), None);
        fs::remove_dir(&store.dir).unwrap();
        let error = store.find_request(request, &details, 0).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("cannot read the job directory: "),
            "{error}"
        );
    }

    #[test]
    fn request_ids_are_checked() {
        let long = "x".repeat(1024 * 1024);
        for bad in ["", &"a".repeat(65), "a b", "a/b", "é", &long] {
            let error = RequestId::try_from(bad.to_string()).unwrap_err();
            assert!(matches!(error, Error::Refused(_)));
            assert_eq!(error.to_string(), "bad request id");
        }
        let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut good = alphabet.to_string();
        good.truncate(64);
        assert_eq!(good.len(), 64);
        let id = RequestId::try_from(good.clone()).unwrap();
        assert_eq!(id.as_str(), good);
        assert_eq!(String::from(id.clone()), good);
        assert_eq!(serde_json::to_string(&id).unwrap(), format!("\"{good}\""));
        assert!(serde_json::from_str::<RequestId>("\"a b\"").is_err());
        assert_eq!(
            serde_json::from_str::<RequestId>("\"click-1\"")
                .unwrap()
                .as_str(),
            "click-1"
        );
    }

    #[cfg(unix)]
    #[test]
    fn two_claims_with_one_request_id_make_one_job() {
        let temporary = TemporaryDirectory::new();
        let store = temporary.store();
        let details = sample_details(Some("click-1"), json!({"name": "web"}));
        let claims: Vec<Claimed> = std::thread::scope(|scope| {
            let running: Vec<_> = (0..4)
                .map(|_| {
                    let (store, details) = (&store, &details);
                    scope.spawn(move || store.claim_core_job(&web_job(), details).unwrap())
                })
                .collect();
            running
                .into_iter()
                .map(|claim| claim.join().unwrap())
                .collect()
        });
        let made: Vec<&String> = claims
            .iter()
            .filter_map(|claim| match claim {
                Claimed::New(id) => Some(id),
                Claimed::Existing(_) => None,
            })
            .collect();
        assert_eq!(made.len(), 1);
        let Some(made) = made.first() else {
            panic!("one new job");
        };
        for claim in &claims {
            if let Claimed::Existing(id) = claim {
                assert_eq!(&id, made);
            }
        }
        assert_eq!(store.record_file_names().unwrap().len(), 1);
    }
}
