//! The running core jobs an update must not cut off (JR19).

use super::fake::ScriptedChange;
use super::*;
use crate::ops::Change;
use crate::system::Host;
use crate::system::fake::{FakeKernel, FakeScripts, FakeSystemd};

const FIRST: &str = "20261203-120000-test-aaaa";
const SECOND: &str = "20261203-120000-test-bbbb";

/// A job of the fake book: its id, the class word of its running step (None: no step yet), and whether its record is unreadable.
struct Entry {
    job: &'static str,
    word: Option<&'static str>,
    unreadable: bool,
}

/// A stop book that holds `jobs`, all of the scripted change.
struct FakeUnsafeBook {
    jobs: Vec<Entry>,
}

impl FakeUnsafeBook {
    fn one(job: &'static str, word: Option<&'static str>) -> FakeUnsafeBook {
        FakeUnsafeBook {
            jobs: vec![Entry {
                job,
                word,
                unreadable: false,
            }],
        }
    }
}

impl StopBook for FakeUnsafeBook {
    fn class(&self, job: &str) -> Result<Option<(String, Option<String>, UnitName)>> {
        let Some(entry) = self.jobs.iter().find(|entry| entry.job == job) else {
            return Ok(None);
        };
        if entry.unreadable {
            return Err(Error::failed(format!("cannot read record {job}")));
        }
        Ok(Some((
            ScriptedChange::DECLARATION.name.to_string(),
            entry.word.map(str::to_string),
            UnitName::for_job(job)?,
        )))
    }

    fn core_jobs(&self) -> Result<Vec<String>> {
        Ok(self
            .jobs
            .iter()
            .map(|entry| entry.job.to_string())
            .collect())
    }

    fn request(&self, _job: &str, _by: &str, _safe: bool) -> Result<()> {
        Ok(())
    }

    fn withdraw(&self, _job: &str) -> Result<()> {
        Ok(())
    }

    fn stopped(&self, _job: &str) -> Result<bool> {
        Ok(true)
    }
}

/// A host whose systemd says the units `active` run.
fn host_with(active: Vec<&'static str>) -> Host {
    let systemd = FakeSystemd {
        active,
        ..FakeSystemd::default()
    };
    Host::with(
        Box::new(systemd),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
}

#[test]
fn a_never_step_is_unsafe() {
    let host = host_with(vec!["hs-job-20261203-120000-test-aaaa"]);
    let found = unsafe_jobs(&host, &FakeUnsafeBook::one(FIRST, Some("never"))).expect("read");
    assert_eq!(
        found,
        [UnsafeJob {
            job: FIRST.to_string(),
            operation: ScriptedChange::DECLARATION.name.to_string(),
            class: "never",
        }]
    );
}

#[test]
fn an_at_safe_point_step_is_unsafe() {
    let host = host_with(vec!["hs-job-20261203-120000-test-aaaa"]);
    let found =
        unsafe_jobs(&host, &FakeUnsafeBook::one(FIRST, Some("at-safe-point"))).expect("read");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].class, "at-safe-point");
}

#[test]
fn a_now_step_is_not() {
    let host = host_with(vec!["hs-job-20261203-120000-test-aaaa"]);
    let found = unsafe_jobs(&host, &FakeUnsafeBook::one(FIRST, Some("now"))).expect("read");
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_dead_unit_is_not() {
    let host = host_with(Vec::new());
    let book = FakeUnsafeBook {
        jobs: vec![Entry {
            job: FIRST,
            word: Some("never"),
            unreadable: true,
        }],
    };
    let found = unsafe_jobs(&host, &book).expect("a dead unit is not read");
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn before_the_first_step_the_declared_class_counts() {
    let host = host_with(vec![
        "hs-job-20261203-120000-test-aaaa",
        "hs-job-20261203-120000-test-bbbb",
    ]);
    let book = FakeUnsafeBook {
        jobs: vec![
            Entry {
                job: SECOND,
                word: None,
                unreadable: false,
            },
            Entry {
                job: FIRST,
                word: Some("never"),
                unreadable: false,
            },
        ],
    };
    let found = unsafe_jobs(&host, &book).expect("read");
    let ids: Vec<&str> = found.iter().map(|job| job.job.as_str()).collect();
    assert_eq!(ids, [FIRST, SECOND]);
    assert_eq!(found[1].class, ScriptedChange::CHANGE.cancel.word());
}

#[test]
fn an_unreadable_record_with_a_live_unit_fails() {
    let host = host_with(vec!["hs-job-20261203-120000-test-aaaa"]);
    let book = FakeUnsafeBook {
        jobs: vec![Entry {
            job: FIRST,
            word: Some("now"),
            unreadable: true,
        }],
    };
    let error = unsafe_jobs(&host, &book).expect_err("fails closed");
    assert_eq!(error.message(), format!("cannot read record {FIRST}"));
}

#[test]
fn an_unknown_class_word_fails() {
    let host = host_with(vec!["hs-job-20261203-120000-test-aaaa"]);
    let error =
        unsafe_jobs(&host, &FakeUnsafeBook::one(FIRST, Some("later"))).expect_err("unknown");
    assert_eq!(
        error.message(),
        format!("job {FIRST}: unknown stop class later")
    );
}
