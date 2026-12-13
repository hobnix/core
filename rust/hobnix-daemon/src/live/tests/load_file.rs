//! The load file of the collector.

use super::*;

#[tokio::test]
async fn the_numbers_count_the_reads_of_the_window_and_the_cpu_since_the_start() {
    let bench = Bench::new(
        "load-stats",
        scripts(vec![("monitor status", 0, "ok\n", "")]),
    );
    assert!(bench.collect("status").await);
    assert!(!bench.collect("status").await);
    let at_start = hobnix_core::system::fake::FAKE_CPU_SECONDS;
    let numbers = load::stats(&bench.shared, 1_000, at_start + 1.54);
    assert_eq!(numbers["time"], 1_000);
    assert_eq!(numbers["window"], 60.0);
    assert_eq!(numbers["cpu_s"], 1.5);
    assert_eq!(numbers["reads"], 2);
    assert_eq!(numbers["stretch"], 1.0);
    assert_eq!(numbers["topics"]["status"]["reads"], 2);
    assert!(numbers["topics"].get("pools").is_none());
    assert!(numbers["busy"].as_f64().is_some_and(|busy| busy >= 0.0));
    assert!(numbers["since"].as_i64().is_some_and(|since| since > 0));
}

#[tokio::test]
async fn the_file_is_written_whole_and_a_folder_that_is_gone_is_no_failure() {
    let bench = Bench::new(
        "load-file",
        scripts(vec![("monitor status", 0, "ok\n", "")]),
    );
    assert!(bench.collect("status").await);
    load::write(&bench.shared);
    let path = bench.dir.join("live-load.json");
    let text = std::fs::read_to_string(&path).expect("the load file");
    let numbers: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    for key in [
        "time", "window", "cpu_s", "since", "busy", "stretch", "reads", "topics",
    ] {
        assert!(numbers.get(key).is_some(), "{key}");
    }
    assert!(!bench.dir.join("live-load.json.new").exists());
    std::fs::remove_dir_all(&bench.dir).expect("gone");
    load::write(&bench.shared);
}

#[tokio::test]
async fn the_heartbeat_writes_the_file() {
    let bench = Bench::new("load-beat", scripts(vec![]));
    let (stop, token) = watch::channel(false);
    let task = tokio::spawn(beat::run(Arc::clone(&bench.shared), token));
    until(|| bench.dir.join("live-load.json").exists()).await;
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("ended")
        .expect("joined");
}
