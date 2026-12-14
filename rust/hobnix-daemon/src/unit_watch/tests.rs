use super::*;
use hobnix_core::system::SystemErrorKind;
use hobnix_core::system::fake::{Changes, FakeFollower, FakeKernel, FakeScripts, FakeSystemd};
use std::path::Path;

/// A file beside the repository's source, as the Nix build puts it there too (pkgs/hobnix.nix, preCheck).
fn repository_file(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path);
    std::fs::read_to_string(path).unwrap()
}

/// A watcher on fakes with the rules of scripts/lib/unit-topics.tsv: the refreshes the scripts got, the pokes for the monitor.
struct Bench {
    watch: UnitWatch,
    scripts: Changes,
    pokes: mpsc::Receiver<PokeWord>,
}

fn bench(
    systemd: FakeSystemd,
    script_failure: Option<SystemErrorKind>,
    coalesce: Duration,
) -> Bench {
    let scripts = FakeScripts {
        failure: script_failure,
        ..FakeScripts::default()
    };
    let changes = scripts.changes.clone();
    let host = Host::with(
        Box::new(systemd),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    );
    let rules = Rules::parse(&repository_file("scripts/lib/unit-topics.tsv"));
    let (jobs, pokes) = mpsc::channel(8);
    let watch = UnitWatch::new(
        Arc::new(host),
        rules,
        jobs,
        Journal::new(Level::Error),
        coalesce,
    );
    Bench {
        watch,
        scripts: changes,
        pokes,
    }
}

fn running() -> watch::Receiver<bool> {
    let (sender, receiver) = watch::channel(false);
    // the sender may go: the receiver keeps the last value
    drop(sender);
    receiver
}

fn follower(lines: &[&str]) -> FakeFollower {
    FakeFollower {
        lines: lines.iter().map(ToString::to_string).collect(),
    }
}

/// The topics of each refresh, comma separated.
fn refreshes(changes: &Changes) -> Vec<String> {
    changes
        .calls()
        .iter()
        .filter_map(|call| call.strip_prefix("refresh_topics "))
        .map(|topics| topics.replace(' ', ","))
        .collect()
}

#[test]
fn the_cases_of_the_old_watcher_mark_the_same_topics() {
    let table = repository_file("tests/fixtures/unit-watch.tsv");
    let rows = table
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty());
    let mut count = 0;
    for row in rows {
        let fields: Vec<&str> = row.split('\t').collect();
        let [name, expected, lines @ ..] = fields.as_slice() else {
            panic!("a short row: {row}");
        };
        let mut bench = bench(FakeSystemd::default(), None, Duration::from_secs(30));
        let end = bench.watch.follow(&mut follower(lines), &running());
        assert_eq!(end, FollowEnd::Ended { any_line: true }, "{name}");
        let calls = refreshes(&bench.scripts);
        let marked = if calls.is_empty() {
            "-".to_string()
        } else {
            calls.join("|")
        };
        assert_eq!(marked, *expected, "{name}");
        count += 1;
    }
    assert!(count >= 15, "{count} cases");
}

fn signal(unit: &str, state: &str) -> String {
    let escaped: String = unit
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_string()
            } else {
                format!("_{:02x}", u32::from(character))
            }
        })
        .collect();
    format!(
        "{{\"type\":\"signal\",\"path\":\"/org/freedesktop/systemd1/unit/{escaped}\",\"member\":\"PropertiesChanged\",\
         \"payload\":{{\"type\":\"sa{{sv}}as\",\"data\":[\"org.freedesktop.systemd1.Unit\",{{\"ActiveState\":{{\"type\":\"s\",\"data\":\"{state}\"}}}},[]]}}}}"
    )
}

#[test]
fn a_changed_job_unit_wakes_the_job_monitor() {
    let mut bench = bench(FakeSystemd::default(), None, Duration::from_secs(30));
    let lines = [
        signal("hs-job-pool-1.service", "active"),
        signal("docker.service", "active"),
        signal("hs-job-pool-1.service", "active"),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    bench.watch.follow(&mut follower(&lines), &running());
    assert_eq!(bench.pokes.try_recv(), Ok(PokeWord::Jobs));
    // the same state again is no change, and docker is no job
    assert!(bench.pokes.try_recv().is_err());
}

#[test]
fn changes_further_apart_than_the_window_are_two_refreshes() {
    /// One line, a pause longer than the window, another line.
    #[derive(Debug)]
    struct Slow(Vec<Followed>);
    impl LineFollower for Slow {
        fn next_line(&mut self, wait: Duration) -> Followed {
            match self.0.pop() {
                Some(Followed::Nothing) => {
                    std::thread::sleep(wait);
                    Followed::Nothing
                }
                Some(next) => next,
                None => Followed::Ended,
            }
        }
    }
    let mut bench = bench(FakeSystemd::default(), None, Duration::from_millis(20));
    let mut slow = Slow(vec![
        Followed::Line(signal("traefik.service", "active")),
        Followed::Nothing,
        Followed::Nothing,
        Followed::Line(signal("docker.service", "active")),
    ]);
    bench.watch.follow(&mut slow, &running());
    assert_eq!(
        refreshes(&bench.scripts),
        ["event:docker-service.changed", "event:gateway.changed"]
    );
}

#[test]
fn a_stop_ends_the_follow_without_a_refresh() {
    let mut bench = bench(FakeSystemd::default(), None, Duration::from_secs(30));
    let (_sender, stopped) = watch::channel(true);
    let line = signal("docker.service", "active");
    let end = bench.watch.follow(&mut follower(&[&line]), &stopped);
    assert_eq!(end, FollowEnd::Stopped);
    assert!(refreshes(&bench.scripts).is_empty());
}

#[test]
fn a_failed_refresh_is_no_failure_of_the_watcher() {
    let mut bench = bench(
        FakeSystemd::default(),
        Some(SystemErrorKind::TimedOut),
        Duration::from_secs(30),
    );
    let line = signal("docker.service", "failed");
    let end = bench.watch.follow(&mut follower(&[&line]), &running());
    assert_eq!(end, FollowEnd::Ended { any_line: true });
    assert_eq!(refreshes(&bench.scripts), ["event:docker-service.changed"]);
}

#[test]
fn watch_returns_at_a_stop_also_when_busctl_cannot_start() {
    let systemd = FakeSystemd {
        read_failure: Some(SystemErrorKind::NotFound),
        ..FakeSystemd::default()
    };
    let mut bench = bench(systemd, None, Duration::from_secs(30));
    let (sender, stop) = watch::channel(false);
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        sender.send_replace(true);
    });
    let started = Instant::now();
    bench.watch.watch(&stop);
    stopper.join().unwrap();
    assert!(started.elapsed() < RESTART_DELAY);
}

#[test]
fn watch_starts_busctl_again_after_it_ended() {
    let systemd = FakeSystemd {
        followed: vec![
            signal("docker.service", "active"),
            signal("docker.service", "inactive"),
        ],
        ..FakeSystemd::default()
    };
    let mut bench = bench(systemd, None, Duration::from_secs(30));
    let (sender, stop) = watch::channel(false);
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(RESTART_DELAY + Duration::from_millis(500));
        sender.send_replace(true);
    });
    bench.watch.watch(&stop);
    stopper.join().unwrap();
    // each run marks once: an inactive unit is forgotten, so its start is new again in the second run
    assert_eq!(
        refreshes(&bench.scripts),
        [
            "event:docker-service.changed",
            "event:docker-service.changed"
        ]
    );
}
