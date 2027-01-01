use super::*;
use crate::system::fake::{FakeKernel, FakeNetCards, FakeNetReads, FakeScripts, FakeSystemd};

fn host(reads: FakeNetReads, cards: &[&str]) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_net_reads(Box::new(reads))
    .with_net_cards(Box::new(FakeNetCards::with(cards, &[])))
}

#[test]
fn a_check_without_a_cable_fails_every_item_after_the_link() {
    let reads = FakeNetReads {
        cards: vec!["eth0".to_string()],
        time: Some(0),
        ..FakeNetReads::default()
    };
    let lines = check::lines(&host(reads, &[])).expect("rows");
    let states: Vec<_> = lines
        .lines()
        .filter_map(|line| line.split('\t').nth(1))
        .collect();
    assert_eq!(states, ["fail", "ok", "fail", "fail", "fail", "fail"]);
    assert!(lines.contains("address\tfail\t-\tFix the link first.\n"));
}

#[test]
fn counters_add_the_cards_of_an_instance_without_the_loopback() {
    let instance = serde_json::json!({"name": "web", "state": {"network": {
        "lo": {"counters": {"bytes_received": 9, "bytes_sent": 9}},
        "eth0": {"counters": {"bytes_received": u64::MAX, "bytes_sent": 2}},
        "eth1": {"counters": {"bytes_received": 1, "bytes_sent": 3}}}}});
    let reads = FakeNetReads {
        instances: vec![instance, serde_json::json!({"name": "off", "state": {}})],
        ..FakeNetReads::default()
    };
    let lines = counters::lines(&host(reads, &[]));
    let expected = format!(
        "wan\t-\t-\nhost\t-\t-\ninstance:web\t{}\t5\ninstance:off\t-\t-\n",
        u64::MAX
    );
    assert_eq!(lines, expected);
}
