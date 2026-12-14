//! The waves, the counters, the leases and the delay of the collector.

use super::*;

const CHAIN: &str = "status\tmonitor status\t5\n\
                     dep\tdep x\t5\trun\t-\t-\tstatus\n\
                     dep2\tdep2 x\t5\trun\t-\t-\tdep\n\
                     other\tother x\t5\n\
                     demand\tdemand x\t60\trun\t-\t-\t-\t-\tidle:600\n";

fn chain_reads() -> FakeScripts {
    scripts(vec![
        ("monitor status", 0, "s\n", ""),
        ("dep x", 0, "d\n", ""),
        ("dep2 x", 0, "d2\n", ""),
        ("other x", 0, "o\n", ""),
        ("demand x", 0, "m\n", ""),
    ])
}

fn reads_of(bench: &Bench, words: &str) -> usize {
    let call = format!("live_read {words}");
    bench
        .changes
        .calls()
        .iter()
        .filter(|recorded| **recorded == call)
        .count()
}

#[tokio::test]
async fn a_new_generation_wakes_a_wave_that_reads_the_dependents_in_order() {
    let bench = Bench::with_table("wave", chain_reads(), CHAIN);
    assert!(bench.collect("status").await);
    bench.shared.changed("status");
    bench.shared.changed("other");
    let roots = bench.shared.take_pending();
    assert_eq!(
        roots.iter().map(String::as_str).collect::<Vec<_>>(),
        ["status"]
    );
    let (_stop, mut token) = watch::channel(false);
    assert!(wave::wave(&bench.shared, roots.clone(), &mut token).await);
    assert!(bench.document("dep").is_some() && bench.document("dep2").is_some());
    assert!(bench.document("other").is_none());
    // the dependent read the same again is no new generation, so it does not spread further
    assert!(wave::wave(&bench.shared, roots, &mut token).await);
    assert_eq!(
        (reads_of(&bench, "dep x"), reads_of(&bench, "dep2 x")),
        (2, 1)
    );
}

#[tokio::test]
async fn the_counters_wake_a_known_topic_after_the_baseline() {
    let bench = Bench::with_table("counters", chain_reads(), CHAIN);
    let connection = Connection::open(bench.dir.join("state.db")).expect("open");
    connection
        .execute("INSERT INTO topics VALUES ('status', 1, 100)", [])
        .expect("insert");
    assert!(counters::look(&bench.shared).await.is_empty());
    connection.execute_batch(
        "UPDATE topics SET gen = 2, time = 200 WHERE topic = 'status';
         INSERT INTO topics VALUES ('live:status', 1, 200), ('ghost', 1, 200), ('reads:x', 1, 200);",
    )
    .expect("count up");
    assert_eq!(counters::look(&bench.shared).await, ["status"]);
    assert_eq!(bench.shared.books().triggers.get("status"), Some(&200_000));
    assert!(counters::look(&bench.shared).await.is_empty());
}

#[tokio::test]
async fn a_lease_wakes_a_demand_topic_once_and_idle_topics_are_passed_by_a_group() {
    let bench = Bench::with_table("lease", chain_reads(), CHAIN);
    counters::lease_round(&bench.shared).await;
    let wake = bench
        .shared
        .wake_of("demand")
        .map(Arc::clone)
        .expect("wake");
    assert!(
        tokio::time::timeout(Duration::from_millis(100), wake.notified())
            .await
            .is_err()
    );
    let until = hobnix_core::jobs::now_whole_seconds() + 30;
    let connection = Connection::open(bench.dir.join("state.db")).expect("open");
    connection
        .execute("INSERT INTO demand VALUES ('demand', ?1)", [until])
        .expect("lease");
    counters::lease_round(&bench.shared).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(100), wake.notified())
            .await
            .is_ok()
    );
    counters::lease_round(&bench.shared).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(100), wake.notified())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_delay_from_the_trigger_to_the_new_generation_is_recorded() {
    let bench = Bench::with_table("delay", chain_reads(), CHAIN);
    let since = shared::now_millis() - 250;
    bench
        .shared
        .refresh(&Request::Topic("status".to_string()), Some(since));
    assert!(bench.collect("status").await);
    let connection = Connection::open(bench.dir.join("state.db")).expect("open");
    let (count, last): (i64, i64) = connection
        .query_row(
            "SELECT ms_n, ms_last FROM live_delay WHERE topic = 'status'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("delay");
    assert_eq!(count, 1);
    assert!(last >= 250);
    // an unchanged read has no delay to show, and the trigger is used up
    bench
        .shared
        .refresh(&Request::Topic("status".to_string()), None);
    assert!(!bench.collect("status").await);
    assert!(bench.shared.books().triggers.is_empty());
}
