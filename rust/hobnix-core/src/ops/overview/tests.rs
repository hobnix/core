use super::*;
use crate::system::fake::{FakeGit, FakeHealthState, FakeIncus, FakeStatusReads};
use std::collections::BTreeMap;

fn lines(reads: FakeStatusReads, git: FakeGit, now: u64) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_status_reads(Box::new(reads))
    .with_git(Box::new(git))
    .with_incus(Box::new(FakeIncus::default()))
    .with_health_state(Box::new(FakeHealthState {
        now,
        ..FakeHealthState::default()
    }));
    OverviewStatus::read(&NoInput, &host)
        .expect("read")
        .sys_lines()
}

fn printed(rows: &[(StatusRead, &str)]) -> BTreeMap<StatusRead, String> {
    rows.iter()
        .map(|(read, text)| (*read, (*text).to_string()))
        .collect()
}

#[test]
fn nothing_known_gives_only_the_version() {
    assert_eq!(
        lines(FakeStatusReads::default(), FakeGit::default(), 100),
        "version\t-\n"
    );
}

#[test]
fn every_source_has_its_line_in_the_order_of_the_script() {
    let reads = FakeStatusReads {
        backup_state: Some("status=ok\nlast_ok=900\n".to_string()),
        printed: printed(&[
            (StatusRead::Encryption, "Pool x: open\n"),
            (
                StatusRead::Jobs,
                "hs-bulk-scrub.service\tx\t2026-01-01\t2026-01-08\tok\nhs-bulk-sync.service\tx\tlast\tnext\tfailed\n",
            ),
            (
                StatusRead::Cache,
                "Upload cache\n  On the SSD pool:  12 GB of 100 GB (12.0%)\n",
            ),
            (
                StatusRead::DiskVerdicts,
                "sda\t-\t-\tm\tOK\nsdb\t-\t-\tm\tBAD\nsdc\t-\t-\tm\tWATCH\n",
            ),
            (
                StatusRead::Disks,
                "sda\t1\tssd\tdata\t41\nsdb\t1\thdd\tdata\t47\nsdc\t1\thdd\tdata\t-\n",
            ),
            (
                StatusRead::LastDiskEvent,
                "1700000000\tdisk sdb\tplugged in\n",
            ),
        ]),
        ..FakeStatusReads::default()
    };
    let git = FakeGit {
        describe: Some("v0.1.0-3-gabc1234".to_string()),
        ..FakeGit::default()
    };
    assert_eq!(
        lines(reads, git, 1000),
        "backup\tok\t100\n\
         encryption\topen\n\
         job\ths-bulk-sync.service\tfailed\tnext\tlast\n\
         job\ths-bulk-scrub.service\tok\t2026-01-08\t2026-01-01\n\
         cache\t12 GB of 100 GB (12.0%)\t12.0\n\
         smart\t3\tsdb BAD,sdc WATCH\n\
         hottest\tsdb\t47\n\
         event\t1700000000\tdisk sdb plugged in\n\
         version\tv0.1.0-3-gabc1234\n"
    );
}

#[test]
fn a_locked_boot_wins_and_a_version_is_kept_for_an_install_without_network() {
    let reads = FakeStatusReads {
        locked_marker: true,
        printed: printed(&[(StatusRead::Encryption, "Nothing encrypted\n")]),
        kept_version: Some("v1.2.3".to_string()),
        ..FakeStatusReads::default()
    };
    assert_eq!(
        lines(reads, FakeGit::default(), 0),
        "encryption\tlocked\nversion\tv1.2.3\n"
    );
}

#[test]
fn a_version_with_odd_characters_is_a_dash() {
    let reads = FakeStatusReads {
        kept_version: Some("not a version".to_string()),
        ..FakeStatusReads::default()
    };
    assert_eq!(lines(reads, FakeGit::default(), 0), "version\t-\n");
}
