use super::*;
use crate::system::fake::FakeDiskReads;

fn found(
    printed: &[(DiskRead, &str)],
    is_root: bool,
    capabilities: &[&str],
) -> Vec<(String, String)> {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_disk_reads(Box::new(FakeDiskReads {
        printed: printed
            .iter()
            .map(|(read, text)| (*read, (*text).to_string()))
            .collect(),
        is_root,
        capabilities: capabilities
            .iter()
            .map(|name| (*name).to_string())
            .collect(),
    }));
    disks(&host, 0)
        .expect("problems")
        .into_iter()
        .map(|problem| (problem.key, problem.text))
        .collect()
}

#[test]
fn the_facts_of_a_disk_give_a_problem_for_a_failing_verdict_pending_sectors_and_heat() {
    let monitor = "sda\tx\tx\tWD Red\t55\tFAIL\tx\tx\t3\nsdb\tx\tx\tT7\t54\tPASS\tx\tx\t-\nsdc\tx\tx\tNVMe\t-\tPASS\tx\tx\t0\nsdd\tx\tx\tOdd\t60.9\tFAIL\tx\tx\t2.7";
    let keys: Vec<String> = found(&[(DiskRead::Monitor, monitor)], false, &[])
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(
        keys,
        [
            "disk:sda:smart",
            "disk:sda:pending",
            "disk:sda:temp",
            "disk:sdd:smart",
            "disk:sdd:pending",
            "disk:sdd:temp"
        ]
    );
    let texts = found(&[(DiskRead::Monitor, monitor)], false, &[]);
    assert_eq!(texts[1].1, "disk sda (WD Red) has 3 pending sector(s)");
    assert_eq!(texts[5].1, "disk sdd (Odd) is at 60 °C");
    assert_eq!(texts[4].1, "disk sdd (Odd) has 2 pending sector(s)");
}

#[test]
fn awk_reads_the_number_a_text_starts_with() {
    for (text, value) in [
        ("41", 41.0),
        (" 7x", 7.0),
        ("-", 0.0),
        ("", 0.0),
        ("1e2", 100.0),
        ("1e", 1.0),
        (".5", 0.5),
        ("+3", 3.0),
        ("abc", 0.0),
        ("0x10", 0.0),
    ] {
        assert!((awk_number(text) - value).abs() < f64::EPSILON, "{text}");
    }
}

#[test]
fn a_disk_rated_bad_is_read_with_the_columns_of_read_and_only_as_root() {
    let verdicts = "sda\t-\t-\tWD Red\tBAD\t-\t3 reallocated sectors\nsdb\t-\t-\tT7\tOK\t-\tfine\nlast\t-\t-\tx\tBAD\t-\tno newline";
    assert!(found(&[(DiskRead::Verdicts, verdicts)], false, &[]).is_empty());
    let as_root = found(&[(DiskRead::Verdicts, verdicts)], true, &[]);
    assert_eq!(
        as_root,
        [(
            "disk:sda:bad".to_string(),
            "disk sda (WD Red) is rated BAD: 3 reallocated sectors. Details: hs disk sda health"
                .to_string()
        )]
    );
}

#[test]
fn the_rows_of_the_state_the_live_state_and_the_packages_are_taken_as_they_are() {
    let state = "disk:abc:missing\tdisk abc is missing\n\tno key\nlonely\t\n";
    let live =
        "live:collector\tthe collector is not running\nlive:slow\t2 topic(s) had a slow change\n";
    let packages = "pkg:x:check\tthe check says no\n";
    let printed = [
        (DiskRead::StateProblems, state),
        (DiskRead::LiveState, live),
        (DiskRead::Packages, packages),
    ];
    let without_live = found(&printed, false, &[]);
    let keys: Vec<&str> = without_live.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        keys,
        ["disk:abc:missing", "no key", "lonely", "pkg:x:check"]
    );
    // the live state counts only where its capability is on
    let with_live = found(&printed, false, &["live-state"]);
    assert_eq!(
        with_live
            .iter()
            .filter(|(key, _)| key == "live:collector")
            .count(),
        1
    );
    // slow changes are a note, not a problem
    assert!(!with_live.iter().any(|(key, _)| key == "live:slow"));
}
