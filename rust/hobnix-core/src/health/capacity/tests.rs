use super::*;
use crate::system::fake::{FakeCapacityProbe, FakeMachine, FakeStorageProbe};
use crate::system::{ProbeAnswer, Tool};

const NOW: i64 = 1_800_000_000;

fn answer(text: &str) -> ProbeAnswer {
    ProbeAnswer {
        text: text.to_string(),
        is_good: true,
    }
}

fn host(capacity: FakeCapacityProbe, storage: FakeStorageProbe, machine: Option<&str>) -> Host {
    Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_capacity_probe(Box::new(capacity))
    .with_storage_probe(Box::new(storage))
    .with_machine(Box::new(FakeMachine {
        current: machine.map(str::to_string),
        ..FakeMachine::default()
    }))
}

fn storage(calls: &[(Tool, &[&str], &str)]) -> FakeStorageProbe {
    FakeStorageProbe {
        installed: [Tool::Zpool, Tool::Df, Tool::Mountpoint]
            .into_iter()
            .collect(),
        answers: calls
            .iter()
            .map(|(tool, args, text)| (FakeStorageProbe::key(*tool, args), answer(text)))
            .collect(),
        ..FakeStorageProbe::default()
    }
}

fn forecasts(days: &str, growth: &str) -> FakeCapacityProbe {
    FakeCapacityProbe {
        forecasts: [
            ("days-to-full".to_string(), days.to_string()),
            ("growth-pct-per-day".to_string(), growth.to_string()),
        ]
        .into(),
        ..FakeCapacityProbe::default()
    }
}

fn found(host: &Host) -> Vec<(String, String)> {
    capacity(host, NOW)
        .expect("problems")
        .into_iter()
        .map(|problem| (problem.key, problem.text))
        .collect()
}

const DF_ROOT: (Tool, &[&str]) = (Tool::Df, &["-B1", "--output=used,size", "/"]);

#[test]
fn a_volume_that_fills_up_in_a_month_is_a_forecast_with_its_label_and_the_growth() {
    let storage = storage(&[
        (DF_ROOT.0, DF_ROOT.1, "Used 1Byte-blocks\n 700 1000\n"),
        (
            Tool::Zpool,
            &["list", "-Hp", "-o", "name,alloc,size"],
            "tank\t900\t1000\nodd\t-\t5\n",
        ),
    ]);
    let host = host(forecasts("12", "1.5"), storage, None);
    assert_eq!(
        found(&host),
        [
            (
                "forecast:zfs:tank".to_string(),
                "ZFS pool tank will be full in about 12 days at the growth of the last weeks (1.5 % of its size per day, now 90 % full). Look at: hs pool".to_string()
            ),
            (
                "forecast:root".to_string(),
                "the system disk will be full in about 12 days at the growth of the last weeks (1.5 % of its size per day, now 70 % full). Look at: hs pool".to_string()
            ),
        ]
    );
}

#[test]
fn under_seven_days_the_key_is_urgent_and_from_ninety_days_the_time_is_in_months() {
    let storage = storage(&[(DF_ROOT.0, DF_ROOT.1, "Used\n 700 1000\n")]);
    let urgent = found(&host(forecasts("6", "9.9"), storage.clone(), None));
    assert_eq!(urgent[0].0, "forecast:root:urgent");
    let months_storage = storage;
    let mut probe = forecasts("95", "0.1");
    probe.knobs.warn_days = 365;
    let months = found(&host(probe, months_storage, None));
    assert!(months[0].1.contains("in about 3 months at the growth"));
}

#[test]
fn nothing_is_reported_below_the_fill_limit_above_the_warning_days_or_without_a_forecast() {
    let storage = storage(&[(DF_ROOT.0, DF_ROOT.1, "Used\n 599 1000\n")]);
    assert!(found(&host(forecasts("5", "1.0"), storage, None)).is_empty());
    let full = storage_of_full();
    assert!(found(&host(forecasts("31", "1.0"), full.clone(), None)).is_empty());
    assert!(found(&host(forecasts("-", "-"), full.clone(), None)).is_empty());
    assert!(found(&host(FakeCapacityProbe::default(), full, None)).is_empty());
}

fn storage_of_full() -> FakeStorageProbe {
    storage(&[(DF_ROOT.0, DF_ROOT.1, "Used\n 900 1000\n")])
}

#[test]
fn the_backup_disk_and_the_snapraid_view_have_their_own_labels() {
    let storage = storage(&[
        (Tool::Mountpoint, &["-q", "/store"], ""),
        (
            Tool::Df,
            &["-B1", "--output=used,size", "/store"],
            "Used\n 800 1000\n",
        ),
    ]);
    let mut capacity_probe = forecasts("10", "2.0");
    capacity_probe
        .history
        .insert("bulk".to_string(), "1 2 3\n".to_string());
    let host = host(
        capacity_probe,
        storage,
        Some("[pools.store]\nrole = \"data\"\nkind = \"snapraid\"\n"),
    );
    let problems = found(&host);
    assert_eq!(problems[0].0, "forecast:bulk");
    assert!(
        problems[0]
            .1
            .starts_with("/bulk will be full in about 10 days")
    );
}

#[test]
fn an_ssd_that_has_used_much_of_its_life_is_reported_and_a_smartctl_that_fails_says_nothing() {
    let mut probe = FakeCapacityProbe {
        ssds: vec![
            "sda".to_string(),
            "sdb".to_string(),
            "sdc".to_string(),
            "sdd".to_string(),
        ],
        smart: [
            ("sda".to_string(), "wear sda".to_string()),
            ("sdb".to_string(), "wear sdb".to_string()),
            ("sdc".to_string(), "wear sdc".to_string()),
        ]
        .into(),
        ..FakeCapacityProbe::default()
    };
    probe.forecasts.insert("wear".to_string(), "80".to_string());
    let probes = found(&host(probe, FakeStorageProbe::default(), None));
    // every SSD gets the one answer of the fake: 80 is a plan for a replacement; sdd has no smartctl answer
    let keys: Vec<_> = probes.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, ["ssd:sda:wear", "ssd:sdb:wear", "ssd:sdc:wear"]);
    assert_eq!(
        probes[0].1,
        "SSD sda has used 80 % of its rated life: plan a replacement. Details: hs disk sda health"
    );
}

#[test]
fn a_reading_that_is_kept_is_used_until_it_is_old_and_new_readings_are_kept() {
    let mut probe = FakeCapacityProbe {
        ssds: vec!["sda".to_string(), "sdb".to_string()],
        smart: [("sdb".to_string(), "x".to_string())].into(),
        cached: vec![WearEntry {
            device: "sda".to_string(),
            read_at: NOW - 3599,
            value: "97".to_string(),
        }],
        ..FakeCapacityProbe::default()
    };
    probe.knobs.wear_ttl = 3600;
    probe.forecasts.insert("wear".to_string(), "10".to_string());
    let kept = std::sync::Arc::clone(&probe.kept);
    let problems = found(&host(probe, FakeStorageProbe::default(), None));
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].0, "ssd:sda:wear-high");
    let kept = kept.lock().expect("lock");
    assert_eq!(
        kept.iter()
            .map(|entry| (entry.device.as_str(), entry.read_at, entry.value.as_str()))
            .collect::<Vec<_>>(),
        [("sda", NOW - 3599, "97"), ("sdb", NOW, "10")]
    );
}

#[test]
fn an_upload_that_waited_two_days_is_a_backlog() {
    let mut probe = FakeCapacityProbe {
        folders: vec!["/mnt/bulk/cache".to_string()],
        oldest: Some(NOW - 50 * 3600),
        ..FakeCapacityProbe::default()
    };
    probe
        .forecasts
        .insert("cache-age-hours".to_string(), "50.0".to_string());
    let mounted = storage(&[(Tool::Mountpoint, &["-q", "/mnt/bulk/cache"], "")]);
    let problems = found(&host(probe.clone(), mounted.clone(), None));
    assert_eq!(
        problems,
        [(
            "space:cache-backlog".to_string(),
            "uploads have been waiting in the SSD cache for 50 hours: the mover is not draining it. Details: hs cache-mover".to_string()
        )]
    );
    probe
        .forecasts
        .insert("cache-age-hours".to_string(), "47.9".to_string());
    assert!(found(&host(probe.clone(), mounted, None)).is_empty());
    // a folder that is not mounted counts only when the knob names it
    probe
        .forecasts
        .insert("cache-age-hours".to_string(), "60.0".to_string());
    assert!(found(&host(probe, FakeStorageProbe::default(), None)).is_empty());
}
