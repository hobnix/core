use super::*;
use hobnix_core::jobs::NewJob;
use hobnix_core::system::fake::{Changes, FakeKernel, FakeScripts, FakeSystemd, FakeUnitStates};
use hobnix_core::system::{ActiveState, SystemErrorKind, UnitState};
use std::path::PathBuf;

const UNIT: &str = "hs-job-sync-120000";
const SHORT: Timing = Timing {
    tick: Duration::from_hours(1),
    second_look: Duration::from_millis(50),
    least_gap: Duration::from_millis(100),
    lock_wait: Duration::from_millis(50),
    ends_until: Duration::from_secs(30),
};

/// A folder of records under the temporary folder, removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("hobnixd-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&path).unwrap_or_default();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap_or_default();
    }
}

/// A monitor of `folder` on fakes: what systemd answers, the events and counters the scripts got.
struct Bench {
    store: Arc<Store>,
    states: FakeUnitStates,
    scripts: Changes,
    monitor: Monitor,
}

fn bench(folder: &Folder, read_failure: Option<SystemErrorKind>, timing: Timing) -> Bench {
    let store = Arc::new(Store::new(&folder.0));
    let systemd = FakeSystemd {
        read_failure,
        ..FakeSystemd::default()
    };
    let states = systemd.states.clone();
    let scripts = FakeScripts::default();
    let changes = scripts.changes.clone();
    let host = Host::with(
        Box::new(systemd),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    );
    let monitor = Monitor::new(
        Arc::clone(&store),
        Arc::new(host),
        Journal::new(Level::Error),
        timing,
    );
    Bench {
        store,
        states,
        scripts: changes,
        monitor,
    }
}

/// A running shell job of [`UNIT`], described "shape interrupted" as the fixture's row.
fn running_job(store: &Store) -> String {
    let id = store
        .new_record(&NewJob {
            slug: "sync",
            description: "shape interrupted",
            unit: UNIT,
            source: "cli",
            ..NewJob::default()
        })
        .unwrap();
    store.run(&id).unwrap();
    id
}

fn state(active: ActiveState) -> UnitState {
    UnitState {
        name: UNIT.to_string(),
        active,
        result: Some("signal".to_string()),
        main_status: Some(9),
    }
}

/// After the start grace of a record made now.
fn later() -> i64 {
    now_whole_seconds() + START_GRACE_SECONDS + 1
}

fn job_state(store: &Store, id: &str) -> String {
    store.load(id).unwrap().state.unwrap_or_default()
}

#[test]
fn a_unit_gone_at_two_looks_ten_seconds_apart_ends_its_job_interrupted_once() {
    let folder = Folder::new("gone");
    let mut bench = bench(&folder, None, Timing::STANDARD);
    let id = running_job(&bench.store);
    bench.states.set(vec![state(ActiveState::Failed)]);
    let start = Instant::now();
    let first = bench.monitor.look(later(), start);
    assert_eq!((first.ended.len(), first.first_sightings), (0, 1));
    // the second look is due 10 s after the first
    assert_eq!(
        bench.monitor.next_look(start),
        start + Duration::from_secs(10)
    );
    let early = bench.monitor.look(later(), start + Duration::from_secs(9));
    assert!(early.ended.is_empty());
    let second = bench.monitor.look(later(), start + Duration::from_secs(10));
    assert_eq!(second.ended.len(), 1);
    let record = bench.store.load(&id).unwrap();
    assert_eq!(record.state.as_deref(), Some("interrupted"));
    assert_eq!(record.exit, Some(9));
    let third = bench.monitor.look(later(), start + Duration::from_secs(40));
    assert_eq!(third, Look::default());
    assert_eq!(
        bench.scripts.calls(),
        [
            format!("emit_event job.interrupted {id} shape interrupted did not finish - -"),
            "bump_job_records".to_string(),
        ]
    );
}

#[test]
fn a_unit_gone_once_then_back_is_left_alone() {
    let folder = Folder::new("back");
    let mut bench = bench(&folder, None, Timing::STANDARD);
    let id = running_job(&bench.store);
    let start = Instant::now();
    bench.states.set(vec![state(ActiveState::Inactive)]);
    bench.monitor.look(later(), start);
    // a switch reloads it: alive again, and the sighting is forgotten
    bench.states.set(vec![state(ActiveState::Reloading)]);
    bench.monitor.look(later(), start + Duration::from_secs(10));
    bench.states.set(vec![state(ActiveState::Inactive)]);
    let look = bench.monitor.look(later(), start + Duration::from_secs(20));
    assert_eq!((look.ended.len(), look.first_sightings), (0, 1));
    assert_eq!(job_state(&bench.store, &id), "running");
    assert!(bench.scripts.calls().is_empty());
}

#[test]
fn an_alive_unknown_or_young_unit_and_a_silent_systemd_end_nothing() {
    let folder = Folder::new("alive");
    let mut bench = bench(&folder, None, Timing::STANDARD);
    let id = running_job(&bench.store);
    let start = Instant::now();
    for (at, active) in [(0, ActiveState::Active), (20, ActiveState::Deactivating)] {
        bench.states.set(vec![state(active)]);
        let look = bench.monitor.look(later(), start + Duration::from_secs(at));
        assert_eq!(look, Look::default());
    }
    // no block for the unit: unknown counts as alive
    bench.states.set(Vec::new());
    for at in [40, 60] {
        assert_eq!(
            bench.monitor.look(later(), start + Duration::from_secs(at)),
            Look::default()
        );
    }
    // within the start grace the unit is not asked for
    bench.states.set(vec![state(ActiveState::Failed)]);
    for at in [80, 100] {
        let look = bench
            .monitor
            .look(now_whole_seconds(), start + Duration::from_secs(at));
        assert_eq!(look, Look::default());
    }
    let mut silent = self::bench(&folder, Some(SystemErrorKind::TimedOut), Timing::STANDARD);
    for at in [0, 20] {
        let look = silent
            .monitor
            .look(later(), start + Duration::from_secs(at));
        assert!(look.failed && look.ended.is_empty());
    }
    assert_eq!(job_state(&bench.store, &id), "running");
}

#[test]
fn a_record_that_ended_between_the_looks_is_left_alone() {
    let folder = Folder::new("ended");
    let mut bench = bench(&folder, None, Timing::STANDARD);
    let id = running_job(&bench.store);
    bench.states.set(vec![state(ActiveState::Failed)]);
    let start = Instant::now();
    bench.monitor.look(later(), start);
    bench.store.finish(&id, 0).unwrap();
    let look = bench.monitor.look(later(), start + Duration::from_secs(10));
    assert!(look.ended.is_empty());
    assert_eq!(job_state(&bench.store, &id), "ok");
    assert!(bench.scripts.calls().is_empty());
}

#[test]
fn a_record_still_locked_or_due_late_in_a_look_is_ended_by_a_later_look() {
    let folder = Folder::new("later");
    let late = Timing {
        ends_until: Duration::ZERO,
        ..SHORT
    };
    let mut bench = bench(&folder, None, late);
    let id = running_job(&bench.store);
    bench.states.set(vec![state(ActiveState::Failed)]);
    let start = Instant::now();
    bench.monitor.look(later(), start);
    // the look began too long ago to start an end: the sighting stays, nothing is written
    let too_late = bench.monitor.look(later(), start + Duration::from_secs(1));
    assert_eq!((too_late.ended.len(), too_late.locked), (0, 0));
    assert_eq!(bench.monitor.next_look(start), start + SHORT.second_look);
    bench.monitor.timing = SHORT;
    // the job holds its record's lock: the look waits a little, then leaves it for the next one
    let holder = std::fs::File::create(folder.0.join(format!("{id}.lock"))).unwrap();
    holder.lock().unwrap();
    let begun = std::time::Instant::now();
    let locked = bench.monitor.look(later(), start + Duration::from_secs(2));
    assert!(begun.elapsed() < Duration::from_secs(2));
    assert_eq!((locked.ended.len(), locked.locked), (0, 1));
    assert_eq!(job_state(&bench.store, &id), "running");
    // a taken lock backs off: the record brings no look before the next tick, a look that comes anyway still tries it
    let locked_at = start + Duration::from_secs(2);
    assert_eq!(bench.monitor.next_look(locked_at), locked_at + SHORT.tick);
    drop(holder);
    let freed = bench.monitor.look(later(), start + Duration::from_secs(3));
    assert_eq!(freed.ended.len(), 1);
    assert_eq!(job_state(&bench.store, &id), "interrupted");
}

#[test]
fn a_new_monitor_finds_a_job_that_died_while_it_was_stopped() {
    let folder = Folder::new("restart");
    let first = bench(&folder, None, Timing::STANDARD);
    let id = running_job(&first.store);
    drop(first);
    let mut again = bench(&folder, None, Timing::STANDARD);
    again.states.set(vec![state(ActiveState::Inactive)]);
    let start = Instant::now();
    again.monitor.look(later(), start);
    let look = again.monitor.look(later(), start + Duration::from_secs(10));
    assert_eq!(look.ended.len(), 1);
    assert_eq!(job_state(&again.store, &id), "interrupted");
}

#[test]
fn the_events_are_the_rows_of_reconcile() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/job-events.tsv");
    let table = std::fs::read_to_string(path).unwrap();
    let row = table
        .lines()
        .find(|line| line.starts_with("interrupted\t"))
        .unwrap();
    let interrupted = event_of(&Ended {
        id: "20261205-120000-sync-abcd".to_string(),
        description: "shape interrupted".to_string(),
        cut_off: false,
    });
    let payload = interrupted.payload.as_deref().unwrap_or("-");
    let built = format!(
        "interrupted\t{}\t{}\t{payload}",
        interrupted.kind, interrupted.text
    );
    assert_eq!(built, row);
    // a cut-off start: job.failed without an exit, as lib/job.sh's reconcile sends it
    let cut_off = event_of(&Ended {
        id: "20261205-120000-sync-abcd".to_string(),
        description: "-".to_string(),
        cut_off: true,
    });
    assert_eq!(
        (cut_off.kind, cut_off.text.as_str(), cut_off.payload),
        ("job.failed", "job could not be started", None)
    );
}

#[tokio::test]
async fn a_poke_brings_a_look_and_the_second_look_comes_without_the_tick() {
    let folder = Folder::new("poke");
    let bench = bench(&folder, None, SHORT);
    // a record whose start grace is over, as an older run of the job wrote it
    let id = "20261205-120000-sync-abcd";
    let began = hobnix_core::jobs::format_iso(now_whole_seconds() - START_GRACE_SECONDS - 1);
    std::fs::create_dir_all(&folder.0).unwrap();
    std::fs::write(
        folder.0.join(format!("{id}.json")),
        format!(
            "{{\"id\": \"{id}\", \"slug\": \"sync\", \"description\": \"shape interrupted\", \"unit\": \"{UNIT}\", \
             \"queued\": \"{began}\", \"started\": \"{began}\", \"state\": \"running\"}}\n"
        ),
    )
    .unwrap();
    // the first look, at once, finds the unit alive; the next tick is an hour away
    bench.states.set(vec![state(ActiveState::Active)]);
    let (sender, receiver) = mpsc::channel(4);
    let (stop, shutdown) = watch::channel(false);
    let store = Arc::clone(&bench.store);
    let states = bench.states.clone();
    let started = Instant::now();
    let (looked, progress) = watch::channel(started);
    let task = tokio::spawn(run(bench.monitor, receiver, shutdown, looked));
    tokio::time::sleep(Duration::from_millis(200)).await;
    // the first look completed and said so, for the watchdog
    assert!(*progress.borrow() > started);
    states.set(vec![state(ActiveState::Failed)]);
    sender.send(PokeWord::Jobs).await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while job_state(&store, id) != "interrupted" && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(job_state(&store, id), "interrupted");
    stop.send_replace(true);
    task.await.unwrap();
}

#[tokio::test]
async fn a_burst_of_pokes_gives_at_most_two_looks() {
    let folder = Folder::new("burst");
    let bench = bench(&folder, None, SHORT);
    let (sender, receiver) = mpsc::channel(64);
    let (stop, shutdown) = watch::channel(false);
    let (looked, mut progress) = watch::channel(Instant::now());
    let task = tokio::spawn(run(bench.monitor, receiver, shutdown, looked));
    // the first look, at once
    tokio::time::timeout(Duration::from_secs(5), progress.changed())
        .await
        .unwrap()
        .unwrap();
    for _ in 0..64 {
        sender.try_send(PokeWord::Jobs).unwrap();
    }
    // the looks come at least 100 ms apart, so each one is seen here
    let mut looks = 0;
    while let Ok(changed) =
        tokio::time::timeout(Duration::from_millis(500), progress.changed()).await
    {
        changed.unwrap();
        looks += 1;
    }
    assert!((1..=2).contains(&looks), "{looks} looks");
    stop.send_replace(true);
    task.await.unwrap();
}
