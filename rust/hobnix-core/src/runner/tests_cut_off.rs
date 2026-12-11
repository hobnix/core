//! A start that was cut off between its claim and its unit, and a job store that cannot be written (ADR 0038 JR20, step 8).

use super::fake::{Action, ScriptedChange};
use super::fake_desk::{FakeDesk, JOB, fake_host, fake_host_with};
use super::tests_start::{origin, step};
use super::*;
use super::{fake_events::FakeEvents, fake_locker::FakeLocker};
use crate::jobs::test_support::TemporaryDirectory;
use crate::jobs::{NewJob, Store, format_iso, now_whole_seconds};
use crate::system::fake::{FakeKernel, FakeScripts, FakeSystemd};
use crate::system::{Host, SystemErrorKind};

/// The unit of `JOB`.
const JOB_UNIT: &str = "hs-job-20261203-120000-test-abcd";
/// Two other jobs, claimed long ago: the unit of `OTHER` runs, that of `GONE` does not.
const OTHER: &str = "20261203-110000-test-efgh";
const OTHER_UNIT: &str = "hs-job-20261203-110000-test-efgh";
const GONE: &str = "20261203-100000-test-ijkl";

fn start(host: &Host, desk: &dyn JobDesk) -> Result<Started> {
    let free = FakeLocker::default();
    let input: Vec<Action> = vec![step("one")];
    start_change::<ScriptedChange>(
        &input,
        origin("cli", "alice"),
        &[],
        host,
        desk,
        &free,
        &FakeEvents::default(),
    )
}

#[test]
fn a_retry_of_a_cut_off_start_names_the_ended_job() {
    let (host, units, _) = fake_host(None);
    let desk = FakeDesk {
        existing: true,
        cut_off: true,
        ..FakeDesk::default()
    };
    let started = start(&host, &desk).expect("started");
    assert_eq!(
        started,
        Started::Existing {
            job: JOB.to_string()
        }
    );
    assert!(units.calls().is_empty(), "{:?}", units.calls());
    assert_eq!(
        desk.calls.borrow().last().map(String::as_str),
        Some(format!("end_if_cut_off {JOB} false").as_str())
    );
}

#[test]
fn a_retry_while_the_unit_runs_ends_nothing() {
    let (host, units, _) = fake_host_with(vec![JOB_UNIT], None);
    let desk = FakeDesk {
        existing: true,
        cut_off: true,
        ..FakeDesk::default()
    };
    let started = start(&host, &desk).expect("started");
    assert!(matches!(started, Started::Existing { .. }), "{started:?}");
    assert!(units.calls().is_empty());
    assert_eq!(
        desk.calls.borrow().last().map(String::as_str),
        Some(format!("end_if_cut_off {JOB} true").as_str())
    );
}

#[test]
fn a_unit_that_cannot_be_asked_for_counts_as_alive() {
    let host = Host::with(
        Box::new(FakeSystemd {
            read_failure: Some(SystemErrorKind::TimedOut),
            ..FakeSystemd::default()
        }),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    );
    let desk = FakeDesk {
        existing: true,
        cut_off: true,
        overdue: vec![OTHER.to_string()],
        ..FakeDesk::default()
    };
    start(&host, &desk).expect("started");
    let calls = desk.calls.borrow();
    assert!(
        calls.contains(&format!("end_if_cut_off {OTHER} true")),
        "{calls:?}"
    );
    assert!(
        calls.contains(&format!("end_if_cut_off {JOB} true")),
        "{calls:?}"
    );
}

#[test]
fn every_start_ends_the_cut_off_starts_whose_unit_does_not_run() {
    let (host, units, _) = fake_host_with(vec![OTHER_UNIT], None);
    let desk = FakeDesk {
        overdue: vec![GONE.to_string(), OTHER.to_string()],
        ..FakeDesk::default()
    };
    let started = start(&host, &desk).expect("started");
    assert!(matches!(started, Started::New { .. }), "{started:?}");
    assert_eq!(units.calls().len(), 1);
    let calls = desk.calls.borrow();
    assert_eq!(
        calls[..3],
        [
            "overdue_starts".to_string(),
            format!("end_if_cut_off {GONE} false"),
            format!("end_if_cut_off {OTHER} true"),
        ]
    );
}

#[test]
fn a_start_ends_a_claim_cut_off_before_its_details() {
    let temporary = TemporaryDirectory::new();
    let store = temporary.store();
    let claim = NewJob {
        slug: "test scripted change",
        description: "one",
        unit: "-",
        source: "web",
        ..NewJob::default()
    };
    let old = store.new_record(&claim).expect("a record");
    // queued five minutes ago, and no details: no retry finds it
    let mut record = store.load(&old).expect("the record");
    record.queued = Some(format_iso(now_whole_seconds() - 300));
    let path = store.dir.join(format!("{old}.json"));
    std::fs::write(&path, serde_json::to_vec(&record).expect("json")).expect("written");
    let (host, _, _) = fake_host(None);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    start(&host, &book).expect("started");
    let ended = store.load(&old).expect("the record");
    assert_eq!(ended.state.as_deref(), Some("failed"));
    assert_eq!(
        ended.error.map(|error| error.category).as_deref(),
        Some("start")
    );
}

#[test]
fn a_store_that_cannot_be_written_starts_no_unit() {
    let temporary = TemporaryDirectory::new();
    let base = temporary.store().dir;
    std::fs::create_dir_all(&base).expect("the directory");
    // a path under a regular file: no record can be made there, not even by root
    std::fs::write(base.join("file"), "").expect("a file");
    let store = Store::new(base.join("file").join("jobs"));
    let (host, units, scripts) = fake_host(None);
    let book = StoreBook {
        store: &store,
        host: &host,
    };
    let error = start(&host, &book).expect_err("not started");
    assert!(matches!(error, Error::Failed(_)), "{error:?}");
    assert!(units.calls().is_empty() && scripts.calls().is_empty());
}
