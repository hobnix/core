use super::*;

fn rows(text: &str) -> Vec<Topic> {
    parse(text).expect("parse")
}

#[test]
fn a_row_has_its_columns() {
    let topics = rows(
        "# comment\n\nstatus\tmonitor status\t5\n\
         pools\tpool list\t15\tskip\tstorage\tdisks,any\ta,b\t99\tidle:30\n\
         short\tx\n",
    );
    assert_eq!(topics.len(), 2);
    assert_eq!(topics[0].words, ["monitor", "status"]);
    assert_eq!(
        (
            topics[0].interval,
            topics[0].lock,
            topics[0].capability.clone()
        ),
        (5, LockMode::Run, None)
    );
    let pools = &topics[1];
    assert_eq!(pools.lock, LockMode::Skip);
    assert_eq!(pools.capability.as_deref(), Some("storage"));
    assert_eq!(
        pools.groups.iter().cloned().collect::<Vec<_>>(),
        ["any", "disks"]
    );
    assert_eq!(pools.needs, ["a", "b"]);
    assert_eq!((pools.ttl, pools.idle), (Some(99), Some(30)));
}

#[test]
fn dashes_and_bad_numbers_mean_none() {
    let topics = rows(
        "a\tx\t5\trun\t-\t-\t-\t-\t-\nb\tx\t5\trun\t\t\t\t0\tidle:0\nc\tx\t5\trun\t\t\t\tnope\tidle:x\n",
    );
    for topic in &topics {
        assert_eq!(
            (topic.capability.clone(), topic.ttl, topic.idle),
            (None, None, None)
        );
        assert!(topic.groups.is_empty() && topic.needs.is_empty());
    }
    assert!(parse("a\tx\tfast\n").is_err());
}

#[test]
fn the_slow_reads_only_shorten_an_interval() {
    let mut topics = rows("disks\tmonitor disks\t60\nstatus\tmonitor status\t5\nother\tzfs x\t9\n");
    apply_collected_reads(
        &mut topics,
        "# c\nmonitor disks\t15\nmonitor status\t30\nbad\tzero\n\tx\nzfs x\t0\n",
    );
    assert_eq!(
        topics
            .iter()
            .map(|topic| topic.interval)
            .collect::<Vec<_>>(),
        [15, 5, 9]
    );
}

#[test]
fn the_order_puts_a_topic_after_its_needs() {
    let topics = rows("c\tx\t5\trun\t-\t-\tb\nb\tx\t5\trun\t-\t-\ta\na\tx\t5\nd\tx\t5\n");
    let result = graph(&topics);
    assert_eq!(result.order, ["a", "b", "c", "d"]);
    assert!(result.problems.is_empty());
}

#[test]
fn bad_needs_are_dropped_and_told() {
    let topics = rows("a\tx\t5\trun\t-\t-\ta,ghost,b\nb\tx\t5\n");
    let result = graph(&topics);
    assert_eq!(result.needs["a"], ["b"]);
    assert_eq!(
        result.problems,
        ["topic a needs itself", "topic a needs unknown topic ghost"]
    );
    assert_eq!(result.order, ["b", "a"]);
}

#[test]
fn a_cycle_comes_last_without_needs() {
    let topics = rows("x\tx\t5\nm\tx\t5\trun\t-\t-\tn\nn\tx\t5\trun\t-\t-\tm\n");
    let result = graph(&topics);
    assert_eq!(result.order, ["x", "m", "n"]);
    assert_eq!(result.problems, ["dependency cycle among: m, n"]);
    assert!(result.needs["m"].is_empty() && result.needs["n"].is_empty());
}

#[test]
fn the_real_table_parses_and_has_no_problem() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/lib/live-topics.tsv"
    );
    let topics = rows(&std::fs::read_to_string(path).expect("live-topics.tsv"));
    assert!(topics.len() > 60);
    assert!(graph(&topics).problems.is_empty());
}

#[test]
fn the_files_are_read_and_a_missing_slow_list_is_no_error() {
    let dir = std::env::temp_dir().join(format!("hobnix-live-load-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let (topics, reads) = (dir.join("topics.tsv"), dir.join("reads.tsv"));
    std::fs::write(&topics, "disks\tmonitor disks\t60\n").expect("topics");
    assert_eq!(load(&topics, &reads).expect("load")[0].interval, 60);
    std::fs::write(&reads, "monitor disks\t15\n").expect("reads");
    assert_eq!(load(&topics, &reads).expect("load")[0].interval, 15);
    assert!(load(&dir.join("none.tsv"), &reads).is_err());
    std::fs::remove_dir_all(&dir).unwrap_or_default();
}

#[test]
fn the_named_events_list_their_topics_and_groups() {
    let events = parse_event_topics(
        "# c\ndisk.added\tdisks,@system\nbare\nnone\t-\n\ncolon:kind\t ct-list , -\n",
    );
    assert_eq!(events["disk.added"], ["disks", "@system"]);
    assert!(events["none"].is_empty());
    assert_eq!(events["colon:kind"], ["ct-list"]);
    assert!(!events.contains_key("bare") && !events.contains_key("# c"));
    assert!(load_event_topics(Path::new("/no/such/events.tsv")).is_empty());
}
