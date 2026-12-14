//! The start of the collector by the daemon (`live::start`).

use super::*;

fn host(scripts: FakeScripts) -> Arc<Host> {
    Arc::new(Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(scripts),
    ))
}

#[tokio::test]
async fn without_tables_or_a_database_the_collector_waits_and_stops_at_the_shutdown() {
    let dir = std::env::temp_dir().join(format!("hobnixd-live-start-none-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).unwrap_or_default();
    std::fs::create_dir_all(&dir).expect("dir");
    // no topic table, no state database
    let (stop, token) = watch::channel(false);
    let task = tokio::spawn(start(
        settings_in(&dir),
        host(scripts(vec![])),
        Journal::new(Level::Error),
        token,
    ));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!task.is_finished());
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("ended")
        .expect("joined");
    std::fs::remove_dir_all(&dir).unwrap_or_default();
}

#[tokio::test]
async fn with_the_tables_the_collector_reads_and_beats_until_the_shutdown() {
    let dir = std::env::temp_dir().join(format!("hobnixd-live-start-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).unwrap_or_default();
    std::fs::create_dir_all(&dir).expect("dir");
    database(&dir.join("state.db"));
    std::fs::write(dir.join("topics.tsv"), "status\tmonitor status\t5\n").expect("topics");
    let (stop, token) = watch::channel(false);
    let fake = scripts(vec![("monitor status", 0, "ok\n", "")]);
    let task = tokio::spawn(start(
        settings_in(&dir),
        host(fake),
        Journal::new(Level::Error),
        token,
    ));
    until(|| dir.join("live-load.json").exists()).await;
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("ended")
        .expect("joined");
    let connection = Connection::open(dir.join("state.db")).expect("open");
    let payload: String = connection
        .query_row(
            "SELECT payload FROM live WHERE topic = 'status'",
            [],
            |row| row.get(0),
        )
        .expect("document");
    assert_eq!(payload, "ok\n");
    std::fs::remove_dir_all(&dir).unwrap_or_default();
}
