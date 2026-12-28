use super::*;

const LISTING: &str = r#"{"topics":[
 {"name":"ext-demo-list","words":["ext","demo","list"],"interval":60,"locked":"skip","cap":"demo","idle":300,"needs":["pools"]},
 {"name":"pools","words":["ext","demo","x"],"interval":60,"locked":"run","cap":null,"idle":300,"needs":[]}],
 "snapshots":{"demo":"/nowhere"},"problems":["extension other: off"]}"#;

#[test]
fn a_live_read_of_a_package_is_a_demand_topic_of_its_area() {
    let found = parse(LISTING).expect("listing");
    assert_eq!(found.topics.len(), 1, "a name without ext- is not taken");
    let topic = found.topics.first().expect("topic");
    assert_eq!(topic.name, "ext-demo-list");
    assert_eq!(topic.words, ["ext", "demo", "list"]);
    assert_eq!(topic.lock, LockMode::Skip);
    assert_eq!(topic.capability.as_deref(), Some("demo"));
    assert_eq!(topic.groups, BTreeSet::from(["ext-demo".to_string()]));
    assert_eq!(topic.needs, ["pools"]);
    assert_eq!(topic.idle, Some(300));
    assert_eq!(found.problems, ["extension other: off"]);
}

#[test]
fn an_answer_that_is_no_listing_is_an_error() {
    assert!(parse("").is_err());
    assert!(parse("{}").is_err());
}

#[test]
fn only_well_named_json_files_are_snapshots() {
    let folder = crate::temp::unique_dir("hobnix-live-snapshots");
    std::fs::create_dir_all(&folder).expect("dir");
    for (file, text) in [
        ("state.json", "1"),
        ("a-b.json", "2"),
        ("Upper.json", "3"),
        ("-x.json", "4"),
        ("note.txt", "5"),
    ] {
        std::fs::write(folder.join(file), text).expect("write");
    }
    let folders = BTreeMap::from([
        ("demo".to_string(), folder.clone()),
        ("gone".to_string(), folder.join("not-there")),
    ]);
    assert_eq!(
        snapshots(&folders),
        [
            ("ext-demo-a-b".to_string(), "2".to_string()),
            ("ext-demo-state".to_string(), "1".to_string()),
        ]
    );
    std::fs::remove_dir_all(&folder).unwrap_or_default();
}
