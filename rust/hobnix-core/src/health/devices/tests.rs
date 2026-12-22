use super::*;
use crate::system::MarkerFile;
use crate::system::fake::{FakeExpiry, FakeHealthState, FakeUps};

const NOW: i64 = 1_800_000_000;

fn host() -> Host {
    Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
}

fn pairs(found: Vec<Problem>) -> Vec<(String, String)> {
    found
        .into_iter()
        .map(|problem| (problem.key, problem.text))
        .collect()
}

#[test]
fn a_temp_disk_is_reported_from_two_days_and_only_when_hs_mounted_it() {
    let disk = |name: &str, since: &str| MarkerFile {
        name: name.to_string(),
        text: since.to_string(),
        changed: None,
    };
    let host = host().with_health_state(Box::new(FakeHealthState {
        temp: vec![
            disk("old", &(NOW - 3 * DAY).to_string()),
            disk("edge", &(NOW - 2 * DAY).to_string()),
            disk("fresh", &(NOW - DAY - 86_399).to_string()),
            disk("byhand", ""),
        ],
        ..FakeHealthState::default()
    }));
    let found = pairs(temp_disks(&host, NOW).expect("problems"));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].0, "temp:old");
    assert_eq!(
        found[0].1,
        "temp disk old has been mounted for 3 days (and is shared as temp-old). Done with it? hs disk temp eject old"
    );
    assert_eq!(found[1].0, "temp:edge");
}

fn ups_host(settings: Option<&str>, variables: Option<&str>) -> Host {
    host().with_ups(Box::new(FakeUps {
        settings: settings.map(str::to_string),
        variables: variables.map(str::to_string),
    }))
}

#[test]
fn the_ups_is_checked_only_when_it_is_set_up_and_says_what_is_wrong() {
    assert!(ups(&ups_host(None, None), NOW).expect("p").is_empty());
    let down = pairs(ups(&ups_host(Some(""), None), NOW).expect("p"));
    assert_eq!(
        down,
        [(
            "ups:unreachable".to_string(),
            "the UPS cannot be read. Look: hs ups".to_string()
        )]
    );
    let battery = "ups.status: OB DISCHRG RB\nbattery.charge: 80\n";
    let found = pairs(ups(&ups_host(Some(""), Some(battery)), NOW).expect("p"));
    assert_eq!(
        found
            .iter()
            .map(|(key, _)| key.as_str())
            .collect::<Vec<_>>(),
        ["ups:onbattery", "ups:replace"]
    );
    assert!(found[0].1.contains("(charge 80%)"));
    let low = pairs(ups(&ups_host(Some(""), Some("ups.status: OB LB\n")), NOW).expect("p"));
    assert_eq!(low[0].0, "ups:lowbattery");
    assert!(
        ups(&ups_host(Some(""), Some("ups.status: OL\n")), NOW)
            .expect("p")
            .is_empty()
    );
}

fn expiry_host(list: Option<&str>) -> Host {
    host().with_expiry(Box::new(FakeExpiry {
        text: list.map(str::to_string),
        today: Some("2026-10-11".to_string()),
        ..FakeExpiry::default()
    }))
}

#[test]
fn an_expiry_entry_has_a_key_for_each_stage_and_a_renew_hint_when_it_has_one() {
    let list = "far\t2028-01-01\t\nsoon\t2026-10-25\thow to\ndue\t2026-10-15\t\nold\t2026-10-01\tpay\nbad\t2026-13-45\t\n";
    let found = pairs(expiry(&expiry_host(Some(list)), NOW).expect("p"));
    assert_eq!(
        found,
        [
            ("expiry:soon:soon".to_string(), "soon runs out on 2026-10-25 (in 14 days). Renew: how to".to_string()),
            ("expiry:due:due".to_string(), "due runs out on 2026-10-15 (in 4 day(s)): renew it now.".to_string()),
            ("expiry:old:expired".to_string(), "old ran out on 2026-10-01 (10 day(s) ago). Renew: pay".to_string()),
            (
                "expiry:bad:invalid".to_string(),
                "the date of the entry bad ('2026-13-45') is not YYYY-MM-DD. Fix: hs expiry add bad <YYYY-MM-DD>".to_string()
            ),
        ]
    );
    assert!(expiry(&expiry_host(None), NOW).expect("p").is_empty());
}

#[test]
fn an_entry_without_a_date_shifts_its_columns_and_is_no_problem() {
    // the list prints `nodate<TAB><TAB>-<TAB>invalid<TAB>`; read splits it as name, "-", "invalid", and no state
    assert!(
        expiry(&expiry_host(Some("nodate\n")), NOW)
            .expect("p")
            .is_empty()
    );
}

#[test]
fn a_failed_service_is_one_problem_named_by_its_unit() {
    let host = host().with_health_state(Box::new(FakeHealthState {
        failed: vec![
            "hs-backup.service".to_string(),
            "samba-smbd.service".to_string(),
        ],
        ..FakeHealthState::default()
    }));
    let found = pairs(services(&host, NOW).expect("problems"));
    assert_eq!(
        found,
        [
            (
                "unit:hs-backup.service".to_string(),
                "hs-backup.service failed. Details: journalctl -u hs-backup.service".to_string()
            ),
            (
                "unit:samba-smbd.service".to_string(),
                "samba-smbd.service failed. Details: journalctl -u samba-smbd.service".to_string()
            ),
        ]
    );
    assert!(services(&self::host(), NOW).expect("problems").is_empty());
}
