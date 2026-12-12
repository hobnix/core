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

/// A stand-in for `hs` that prints what it got and what the collector sets.
fn stand_in_hs(scripted: &Scripted, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = scripted.folder.0.join("hs-stand-in");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
    path.to_str().expect("UTF-8").to_string()
}

#[test]
fn a_live_read_keeps_the_output_the_error_text_and_the_code() {
    let scripted = Scripted::new("live-read");
    let hs = stand_in_hs(
        &scripted,
        "echo \"$1 $2 $3 caller=$HS_CALLER\"; echo oops >&2; exit 3",
    );
    let adapter = scripted.adapter(&[("HS_WEB_HS", &hs)]);
    let read = adapter.live_read(&["pool".to_string(), "info".to_string()]);
    assert_eq!(
        read,
        LiveRead {
            code: 3,
            out: "sys pool info caller=ui\n".to_string(),
            err: "oops\n".to_string()
        }
    );
}

#[test]
fn a_live_read_that_cannot_run_is_127_with_a_reason() {
    let scripted = Scripted::new("live-read-none");
    let adapter = scripted.adapter(&[("HS_WEB_HS", "/no/such/hs")]);
    let read = adapter.live_read(&["status".to_string()]);
    assert_eq!((read.code, read.out.as_str()), (127, ""));
    assert!(!read.err.is_empty());
}

#[test]
fn a_secret_of_the_environment_does_not_reach_a_live_read() {
    let scripted = Scripted::new("live-read-secret");
    let hs = stand_in_hs(
        &scripted,
        "echo \"[${HS_VAULT_PASSPHRASE:-}][${HS_PLAIN:-}]\"",
    );
    let adapter = scripted.adapter(&[("HS_WEB_HS", &hs), ("HS_VAULT_PASSPHRASE", "hunter2")]);
    let read = adapter.live_read(&["status".to_string()]);
    assert!(read.out.starts_with("[]["), "{}", read.out);
}

#[test]
fn a_capability_is_on_when_the_function_says_so() {
    let scripted = Scripted::new("capability");
    scripted.write(
        "lib/capability.sh",
        "capability_on() { [ \"$1\" = storage ]; }\n",
    );
    let adapter = scripted.adapter(&[]);
    assert!(adapter.capability_on("storage"));
    assert!(!adapter.capability_on("gateway"));
    // no library: off
    let bare = Scripted::new("capability-none").adapter(&[]);
    assert!(!bare.capability_on("storage"));
}
