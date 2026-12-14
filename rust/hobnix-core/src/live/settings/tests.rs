use super::*;

fn settings(variables: &[(&str, &str)]) -> Settings {
    let list: Vec<(String, String)> = variables
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect();
    Settings::from_config(&Config::from_variables(list))
}

#[test]
fn nothing_set_gives_the_defaults_of_the_collector() {
    let found = settings(&[]);
    assert_eq!(found.database, PathBuf::from("/var/lib/hs/state.db"));
    assert_eq!(found.locked_marker, PathBuf::from("/run/hs/storage-locked"));
    assert_eq!(found.web_socket, PathBuf::from("/run/hs/live.sock"));
    assert_eq!(found.load_file, PathBuf::from("/run/hs/live-load.json"));
    assert_eq!(found.parallel, 4);
    assert_eq!(found.beat_every, Duration::from_secs(5));
    assert_eq!(found.watch_every, Duration::from_secs(1));
    assert_eq!(found.window, Duration::from_mins(1));
    assert_eq!(found.pacing, Pacing::default());
}

#[test]
fn the_scripts_folder_names_the_tables() {
    let found = settings(&[("HS_SCRIPTS", "/s"), ("HS_STATE_DIR", "/state")]);
    assert_eq!(found.topics_file, PathBuf::from("/s/lib/live-topics.tsv"));
    assert_eq!(
        found.collected_file,
        PathBuf::from("/s/lib/collected-reads.tsv")
    );
    assert_eq!(
        found.event_topics_file,
        PathBuf::from("/s/lib/event-topics.tsv")
    );
    assert_eq!(found.database, PathBuf::from("/state/state.db"));
    let named = settings(&[("HS_LIVE_TOPICS", "/t.tsv"), ("HS_RUN_DIR", "/run/x")]);
    assert_eq!(named.topics_file, PathBuf::from("/t.tsv"));
    assert_eq!(named.web_socket, PathBuf::from("/run/x/live.sock"));
    assert_eq!(named.load_file, PathBuf::from("/run/x/live-load.json"));
    let own = settings(&[("HS_LIVE_LOAD_FILE", "/l.json")]);
    assert_eq!(own.load_file, PathBuf::from("/l.json"));
}

#[test]
fn numbers_out_of_range_are_the_defaults() {
    let found = settings(&[
        ("HS_LIVE_PARALLEL", "0"),
        ("HS_LIVE_BEAT", "0"),
        ("HS_LIVE_WATCH", "nan"),
        ("HS_LIVE_WINDOW", "0.5"),
        ("HS_LIVE_DUTY", "-1"),
        ("HS_LIVE_BUDGET", "0"),
        ("HS_LIVE_MIN_GAP", "inf"),
        ("HS_LIVE_ANY_GAP", "x"),
    ]);
    assert_eq!(found.parallel, 4);
    assert_eq!(found.beat_every, Duration::from_secs(1));
    assert_eq!(found.watch_every, Duration::from_secs(1));
    assert_eq!(found.window, Duration::from_mins(1));
    assert_eq!(found.pacing, Pacing::default());
    let good = settings(&[
        ("HS_LIVE_PARALLEL", "8"),
        ("HS_LIVE_WATCH", "0.25"),
        ("HS_LIVE_DUTY", "2"),
    ]);
    assert_eq!(good.parallel, 8);
    assert_eq!(good.watch_every, Duration::from_millis(250));
    assert!((good.pacing.duty - 2.0).abs() < f64::EPSILON);
}
