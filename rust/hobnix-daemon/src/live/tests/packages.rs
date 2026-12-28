//! The extension packages in the collector: their topics come and go with the list, and their snapshot files become documents.

use super::*;
use crate::live::extensions::{State, look, rescan};

const LISTED: &str = r#"{"topics":[{"name":"ext-demo-list","words":["ext","demo","list"],"interval":60,"locked":"run","cap":null,"idle":300,"needs":[]}],
"snapshots":{"demo":"SNAPSHOTS"},"problems":[]}"#;

fn set_list(bench: &Bench, text: Option<&str>) {
    *bench.fake.lock().expect("list") = text.map(str::to_string);
}

#[tokio::test]
async fn a_package_that_is_switched_on_gets_a_topic_and_one_switched_off_loses_it() {
    let fake = scripts(vec![("ext demo list", 0, "rows\n", "")]);
    let bench = Bench::new("packages", fake);
    let mut state = State::default();
    set_list(&bench, Some(LISTED));
    rescan(&bench.shared, &mut state).await;
    assert!(bench.shared.topic("ext-demo-list").is_some());
    until(|| bench.document("ext-demo-list").is_some()).await;
    assert_eq!(
        bench.document("ext-demo-list").expect("document").payload,
        "rows\n"
    );

    // a list that cannot be had leaves the topic and its document
    set_list(&bench, None);
    rescan(&bench.shared, &mut state).await;
    assert!(bench.document("ext-demo-list").is_some());

    set_list(
        &bench,
        Some(r#"{"topics":[],"snapshots":{},"problems":[]}"#),
    );
    rescan(&bench.shared, &mut state).await;
    assert!(bench.shared.topic("ext-demo-list").is_none());
    assert!(bench.document("ext-demo-list").is_none());
    assert!(
        !bench
            .shared
            .store()
            .load()
            .expect("load")
            .contains_key("ext-demo-list")
    );
}

#[tokio::test]
async fn a_snapshot_file_is_stored_when_it_changes_and_deleted_when_it_is_gone() {
    let bench = Bench::new("snapshots", scripts(vec![]));
    let folder = bench.dir.join("snapshots");
    std::fs::create_dir_all(&folder).expect("dir");
    std::fs::write(folder.join("state.json"), "{}").expect("write");
    let mut state = State::default();
    set_list(
        &bench,
        Some(&LISTED.replace("SNAPSHOTS", &folder.display().to_string())),
    );
    rescan(&bench.shared, &mut state).await;
    look(&bench.shared, &mut state).await;
    look(&bench.shared, &mut state).await;
    let document = bench.document("ext-demo-state").expect("document");
    assert_eq!((document.payload.as_str(), document.generation), ("{}", 1));
    let connection = Connection::open(bench.dir.join("state.db")).expect("open");
    let empty: i64 = connection
        .query_row(
            "SELECT ms IS NULL AND src IS NULL AND ttl IS NULL AND rc = 0 FROM live WHERE topic = 'ext-demo-state'",
            [],
            |row| row.get(0),
        )
        .expect("row");
    assert_eq!(empty, 1);
    std::fs::remove_file(folder.join("state.json")).expect("remove");
    look(&bench.shared, &mut state).await;
    assert!(bench.document("ext-demo-state").is_none());
}
