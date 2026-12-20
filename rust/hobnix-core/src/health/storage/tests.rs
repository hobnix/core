use super::*;
use crate::system::fake::{FakeMachine, FakeStorageProbe};
use crate::system::{ProbeAnswer, SnapraidFiles};

const NOW: i64 = 1_800_000_000;

fn answer(text: &str) -> ProbeAnswer {
    ProbeAnswer {
        text: text.to_string(),
        is_good: true,
    }
}

fn probe(tools: &[Tool], calls: &[(Tool, &[&str], &str)]) -> FakeStorageProbe {
    FakeStorageProbe {
        installed: tools.iter().copied().collect(),
        answers: calls
            .iter()
            .map(|(tool, args, text)| (FakeStorageProbe::key(*tool, args), answer(text)))
            .collect(),
        ..FakeStorageProbe::default()
    }
}

fn host(probe: FakeStorageProbe, machine: Option<&str>) -> Host {
    Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_storage_probe(Box::new(probe))
    .with_machine(Box::new(FakeMachine {
        current: machine.map(str::to_string),
        ..FakeMachine::default()
    }))
}

fn keys(found: Vec<Problem>) -> Vec<String> {
    found.into_iter().map(|problem| problem.key).collect()
}

const LIST: (Tool, &[&str]) = (Tool::Zpool, &["list", "-H", "-o", "name"]);

#[test]
fn a_pool_that_is_not_healthy_is_reported_with_its_state() {
    let probe = probe(
        &[Tool::Zpool],
        &[
            (LIST.0, LIST.1, "tank\nfast\n"),
            (
                Tool::Zpool,
                &["status", "-x", "tank"],
                "pool 'tank' is healthy\n",
            ),
            (
                Tool::Zpool,
                &["status", "-x", "fast"],
                "pool 'fast' is degraded\n",
            ),
            (
                Tool::Zpool,
                &["list", "-H", "-o", "health", "fast"],
                "DEGRADED\n",
            ),
            (
                Tool::Zpool,
                &["status", "tank"],
                "  scan: scrub in progress since x\n",
            ),
            (
                Tool::Zpool,
                &["status", "fast"],
                "  scan: scrub in progress since x\n",
            ),
        ],
    );
    let found = zfs(&host(probe, None), NOW).expect("problems");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].key, "zfs:fast:DEGRADED");
    assert_eq!(
        found[0].text,
        "ZFS pool fast is not healthy (state DEGRADED). Details: zpool status fast"
    );
}

#[test]
fn a_pool_that_has_an_import_unit_and_is_not_listed_is_missing() {
    let probe = probe(
        &[Tool::Zpool, Tool::Systemctl],
        &[
            (LIST.0, LIST.1, "tank\n"),
            (
                Tool::Zpool,
                &["status", "-x", "tank"],
                "pool 'tank' is healthy\n",
            ),
            (
                Tool::Zpool,
                &["status", "tank"],
                "  scan: scrub in progress\n",
            ),
            (
                Tool::Systemctl,
                &[
                    "list-unit-files",
                    "--plain",
                    "--no-legend",
                    "zfs-import-*.service",
                ],
                "zfs-import-tank.service enabled\nzfs-import-gone.service enabled\nzfs-import-.service enabled\nplain.service enabled\n",
            ),
        ],
    );
    let found = zfs(&host(probe, None), NOW).expect("problems");
    // `plain.service` has no prefix to take off but has the suffix, so the shell sees a changed name: it is reported too (the real list is
    // filtered by `zfs-import-*.service`, so this does not happen on a server)
    assert_eq!(keys(found), ["zfs:gone:missing", "zfs:plain:missing"]);
}

#[test]
fn a_scrub_with_errors_an_old_one_and_one_that_never_finished_each_have_a_key() {
    let scan = |line: &str| format!("  pool: tank\n scan: {line}\n");
    let run = |scan_text: &str, date: &str, created: &str| {
        let probe = probe(
            &[Tool::Zpool, Tool::Date],
            &[
                (LIST.0, LIST.1, "tank\n"),
                (
                    Tool::Zpool,
                    &["status", "-x", "tank"],
                    "pool 'tank' is healthy\n",
                ),
                (Tool::Zpool, &["status", "tank"], scan_text),
                (Tool::Date, &["-d", "Sun Oct  4 00:24:01 2026", "+%s"], date),
                (
                    Tool::Zpool,
                    &["get", "-Hp", "-o", "value", "creation", "tank"],
                    created,
                ),
            ],
        );
        keys(zfs(&host(probe, None), NOW).expect("problems"))
    };
    let old = (NOW - 22 * DAY).to_string();
    let recent = (NOW - 21 * DAY).to_string();
    let done = scan("scrub repaired 0B in 00:10:02 with 0 errors on Sun Oct  4 00:24:01 2026");
    assert_eq!(run(&done, &old, ""), ["zfs:tank:scrub-old"]);
    assert!(run(&done, &recent, "").is_empty());
    let errors = scan("scrub repaired 0B in 00:10:02 with 3 errors on Sun Oct  4 00:24:01 2026");
    assert_eq!(run(&errors, &recent, ""), ["zfs:tank:scrub-errors"]);
    let never = scan("none requested");
    assert_eq!(run(&never, "", &old), ["zfs:tank:scrub-never"]);
    assert!(run(&never, "", &recent).is_empty());
    assert!(run(&scan("scrub in progress since Sun Oct  4"), "", &old).is_empty());
}

#[test]
fn without_zpool_there_is_no_zfs_problem() {
    assert!(
        zfs(&host(FakeStorageProbe::default(), None), NOW)
            .expect("problems")
            .is_empty()
    );
}

fn snapraid_host(members: &str, files: SnapraidFiles) -> Host {
    host(
        FakeStorageProbe {
            members: members.to_string(),
            snapraid: files,
            ..FakeStorageProbe::default()
        },
        Some("bulkType = \"snapraid\"\n"),
    )
}

#[test]
fn a_member_that_is_not_online_and_a_missing_parity_disk_are_reported_only_on_the_snapraid_layout()
{
    let members = "data-01\t4T\tONLINE\tdata\ndata-02\t4T\tMISSING\tdata\n";
    let found = bulk(&snapraid_host(members, SnapraidFiles::default()), NOW).expect("problems");
    assert_eq!(keys(found), ["bulk:data-02:MISSING", "bulk:no-parity"]);
    let with_parity = "data-01\t4T\tONLINE\tdata\nparity-1\t4T\tONLINE\tparity\n";
    assert!(
        bulk(&snapraid_host(with_parity, SnapraidFiles::default()), NOW)
            .expect("p")
            .is_empty()
    );
    assert!(
        bulk(&snapraid_host("", SnapraidFiles::default()), NOW)
            .expect("p")
            .is_empty()
    );
    let zfs_layout = host(
        FakeStorageProbe {
            members: members.to_string(),
            ..FakeStorageProbe::default()
        },
        None,
    );
    assert!(bulk(&zfs_layout, NOW).expect("p").is_empty());
}

#[test]
fn the_snapraid_scrub_is_old_after_21_days_and_never_when_nothing_finished_in_60() {
    let files = |scrub: Option<&str>, changed: Option<i64>| SnapraidFiles {
        has_members: true,
        scrub_state: scrub.map(str::to_string),
        content_changed: changed,
    };
    let found = |state| keys(bulk(&snapraid_host("", state), NOW).expect("problems"));
    assert_eq!(
        found(files(Some(&(NOW - 22 * DAY).to_string()), None)),
        ["bulk:scrub-old"]
    );
    assert!(found(files(Some(&(NOW - 21 * DAY).to_string()), None)).is_empty());
    assert_eq!(
        found(files(None, Some(NOW - 61 * DAY))),
        ["bulk:scrub-never"]
    );
    assert!(found(files(None, Some(NOW - 60 * DAY))).is_empty());
    assert!(found(files(Some("not a time"), Some(NOW - 90 * DAY))).len() == 1);
    assert!(
        found(SnapraidFiles {
            has_members: false,
            ..files(Some("1"), None)
        })
        .is_empty()
    );
}
