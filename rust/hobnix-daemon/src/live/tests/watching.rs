//! The watchers of Docker and Incus.

use super::*;

const WATCHED: &str = "ctl\tct x\t5\trun\t-\tinstances\n\
                       started\tst x\t5\n\
                       dk\tdk x\t5\n";

fn lifecycle(action: &str, name: &str) -> String {
    format!(
        r#"{{"type":"lifecycle","metadata":{{"action":"{action}","source":"/1.0/instances/{name}","context":{{}}}}}}"#
    )
}

fn watch_bench(name: &str, fake: FakeScripts, incus: FakeIncus) -> Bench {
    let events = BTreeMap::from([
        ("ct.started".to_string(), vec!["started".to_string()]),
        ("docker.changed".to_string(), vec!["dk".to_string()]),
    ]);
    Bench::build(name, fake, WATCHED, incus, events)
}

async fn until(mut done: impl FnMut() -> bool) {
    for _ in 0..100 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the condition did not come true");
}

#[tokio::test]
async fn the_incus_watcher_refreshes_what_an_event_names_and_writes_four_facts_once() {
    let incus = FakeIncus::following(vec![
            lifecycle("instance-started", "web"),
            lifecycle("instance-started", "web"),
            lifecycle("instance-renamed", "web"),
            r#"{"type":"lifecycle","metadata":{"action":"image-created","source":"/1.0/images/x"}}"#.to_string(),
            "incus: a message that is no event".to_string(),
        ], vec![]);
    let bench = watch_bench("incus-watch", scripts(vec![]), incus);
    let (stop, token) = watch::channel(false);
    let task = tokio::spawn(watchers::run(
        Arc::clone(&bench.shared),
        watchers::Source::Incus,
        token,
    ));
    until(|| {
        let books = bench.shared.books();
        books.triggers.contains_key("started") && books.triggers.contains_key("ctl")
    })
    .await;
    until(|| {
        bench
            .changes
            .calls()
            .iter()
            .any(|call| call.starts_with("emit_event ct.started"))
    })
    .await;
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("ended")
        .expect("joined");
    let written: Vec<String> = bench
        .changes
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("emit_event"))
        .collect();
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(
        written[0].starts_with("emit_event ct.started web web started - {"),
        "{}",
        written[0]
    );
    assert!(
        written[0].contains(r#""action":"instance-started""#)
            && written[0].contains(r#""project":"default""#)
    );
}

#[tokio::test]
async fn the_docker_watcher_refreshes_the_topics_of_its_named_event() {
    let incus = FakeIncus::following(
        vec![],
        vec![r#"{"Type":"container","Action":"start"}"#.to_string()],
    );
    let bench = watch_bench("docker-watch", scripts(vec![]), incus);
    let (stop, token) = watch::channel(false);
    let task = tokio::spawn(watchers::run(
        Arc::clone(&bench.shared),
        watchers::Source::Docker,
        token,
    ));
    until(|| bench.shared.books().triggers.contains_key("dk")).await;
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("ended")
        .expect("joined");
    assert!(!bench.shared.books().triggers.contains_key("ctl"));
}

#[tokio::test]
async fn a_watcher_whose_capability_is_off_follows_nothing_and_stops_at_once() {
    let mut fake = scripts(vec![]);
    fake.capabilities_off = vec!["docker"];
    let incus = FakeIncus::following(vec![], vec![r#"{"a":1}"#.to_string()]);
    let bench = watch_bench("docker-off", fake, incus);
    let (stop, token) = watch::channel(false);
    let task = tokio::spawn(watchers::run(
        Arc::clone(&bench.shared),
        watchers::Source::Docker,
        token,
    ));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(bench.shared.books().triggers.is_empty());
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("ended")
        .expect("joined");
}
