//! The writes of the live state through state-db.py: the delay sample and the leases of the open streams.

use super::*;

#[test]
fn a_delay_sample_goes_to_state_db_with_its_words() {
    let scripted = Scripted::new("sample");
    let log = scripted.folder.0.join("sample.log");
    // HS_PYTHON is bash here: the build sandbox has no python3, and a script that only logs its words needs none
    scripted.write(
        "state-db.py",
        "printf '%s|' \"$@\" >> \"$(dirname \"$0\")/sample.log\"\n",
    );
    let adapter = scripted.adapter(&[("HS_PYTHON", "bash")]);
    adapter.live_sample("disks", 1500).expect("written");
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "live-sample|disks|1500|"
    );
    for (topic, ms) in [("", 1), ("a b", 1), ("a/b", 1), ("disks", 600_001)] {
        adapter.live_sample(topic, ms).expect_err("refused");
    }
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "live-sample|disks|1500|"
    );
}

#[test]
fn the_leases_go_to_state_db_with_their_words() {
    let scripted = Scripted::new("demand");
    let log = scripted.folder.0.join("demand.log");
    scripted.write(
        "state-db.py",
        "printf '%s|' \"$@\" >> \"$(dirname \"$0\")/demand.log\"\n",
    );
    let adapter = scripted.adapter(&[("HS_PYTHON", "bash")]);
    adapter
        .demand_put(&["disks".to_string(), "*".to_string()])
        .expect("leased");
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "demand-put|disks|*|"
    );
    // no topic is no call; a word that is no topic is refused before anything runs
    adapter.demand_put(&[]).expect("nothing");
    for bad in [
        vec!["-x".to_string()],
        vec!["a b".to_string()],
        vec!["a".to_string(); 257],
    ] {
        adapter.demand_put(&bad).expect_err("refused");
    }
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "demand-put|disks|*|"
    );
}
