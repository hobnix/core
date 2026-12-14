use super::*;
use crate::db::tests::TempDir;
use crate::system::SystemErrorKind;
use crate::system::fake::FakeScripts;
use std::os::unix::fs::OpenOptionsExt;

fn paths(dir: &TempDir) -> NotifyPaths {
    let scripts = dir.0.join("scripts");
    std::fs::create_dir_all(scripts.join("lib").join("pkg-events")).expect("scripts");
    std::fs::write(
        scripts.join("lib").join("notify-rules.tsv"),
        "# core\njob.failed\tproblem\thigh\t{subject} failed\t{text}\\n{name}\n",
    )
    .expect("rules");
    std::fs::write(
        scripts.join("lib").join("pkg-events").join("media.tsv"),
        "pkg.media.done\tinfo\t-\tDone\tcheck\tdone\tok\t-\t{label}\t{body}\n",
    )
    .expect("declaration");
    let connection = Connection::open(dir.0.join("state.db")).expect("database");
    connection
        .execute_batch(
            "CREATE TABLE events (id INTEGER PRIMARY KEY AUTOINCREMENT, time INTEGER NOT NULL, kind TEXT NOT NULL, subject TEXT,
             text TEXT, source TEXT NOT NULL, level TEXT NOT NULL, payload TEXT);",
        )
        .expect("table");
    NotifyPaths {
        state_dir: dir.0.join("state"),
        database: dir.0.join("state.db"),
        setting_warning: None,
        rules_dir: dir.0.join("rules.d"),
        core_rules: scripts.join("lib").join("notify-rules.tsv"),
        kinds: KindFiles {
            scripts,
            installed: dir.0.join("installed"),
        },
    }
}

fn emit(paths: &NotifyPaths, name: &str, subject: &str, text: &str, payload: Option<&str>) {
    let (source, kind) = name.split_once('.').expect("name");
    Connection::open(&paths.database)
        .expect("database")
        .execute(
            "INSERT INTO events (time, kind, subject, text, source, level, payload) VALUES (1, ?1, ?2, ?3, ?4, 'info', ?5)",
            rusqlite::params![kind, subject, text, source, payload],
        )
        .expect("insert");
}

fn cursor(paths: &NotifyPaths) -> Option<i64> {
    read_cursor(&paths.state_dir.join("event-notify.cursor"))
}

#[test]
fn the_first_run_starts_at_the_newest_row_then_rows_after_it_are_sent() {
    let dir = TempDir::new("notify-first");
    let paths = paths(&dir);
    emit(&paths, "job.failed", "old", "history", None);
    let scripts = FakeScripts::default();
    assert_eq!(notify_pending(&paths, &[], &scripts).sent, 0);
    assert_eq!(cursor(&paths), Some(1));
    emit(
        &paths,
        "job.failed",
        "unit-1",
        "boom",
        Some(r#"{"name": "\u00c4"}"#),
    );
    emit(&paths, "notify.failed", "main", "x", None);
    emit(&paths, "job.ok", "u", "", None);
    let report = notify_pending(&paths, &[], &scripts);
    assert_eq!(report.sent, 1);
    assert_eq!(cursor(&paths), Some(4));
    assert_eq!(
        scripts.changes.calls(),
        vec![
            r#"push problem high unit-1 failed: boom
Ä {"name": "\u00c4"}"#
                .to_string()
        ]
    );
    assert_eq!(notify_pending(&paths, &[], &scripts).sent, 0);
}

#[test]
fn a_package_rule_fills_label_and_a_failed_push_still_moves_the_cursor() {
    let dir = TempDir::new("notify-package");
    let paths = paths(&dir);
    let scripts = FakeScripts {
        failure: Some(SystemErrorKind::Exited(Some(1))),
        ..FakeScripts::default()
    };
    notify_pending(&paths, &[], &scripts);
    emit(
        &paths,
        "pkg.media.done",
        "media",
        "t",
        Some(r#"{"body": "B"}"#),
    );
    let report = notify_pending(&paths, &[], &scripts);
    assert_eq!(report.sent, 0);
    assert_eq!(
        report.warnings,
        vec!["pkg.media.done (id 1): hs notify exited 1".to_string()]
    );
    assert_eq!(cursor(&paths), Some(1));
    assert_eq!(
        scripts.changes.calls(),
        vec![r#"push ok - Done: B {"body": "B", "label": "Done", "icon": "check"}"#.to_string()]
    );
}

#[test]
fn an_unreadable_log_moves_nothing() {
    let dir = TempDir::new("notify-unreadable");
    let mut paths = paths(&dir);
    paths.database = dir.0.join("no").join("state.db");
    let report = notify_pending(&paths, &[], &FakeScripts::default());
    assert_eq!(
        report.warnings,
        vec!["the event log cannot be read".to_string()]
    );
    assert_eq!(cursor(&paths), None);
}

#[test]
fn the_spool_takes_only_listed_package_kinds_and_skips_links() {
    let dir = TempDir::new("notify-spool");
    let paths = paths(&dir);
    let spool = dir.0.join("spool");
    std::fs::create_dir_all(&spool).expect("spool");
    let good = r#"{"kind": "pkg.media.done", "subject": "media", "payload": {"body": "x", "deep": {"a": 1}, "poster_url": "file:///x"}}"#;
    std::fs::write(spool.join("ev-1-1.json"), good).expect("good");
    std::fs::write(
        spool.join("ev-2-1.json"),
        r#"{"kind": "storage.new", "subject": "s"}"#,
    )
    .expect("forged");
    std::fs::write(spool.join("other.txt"), good).expect("other");
    std::os::unix::fs::symlink(spool.join("other.txt"), spool.join("ev-3-1.json")).expect("link");
    let scripts = FakeScripts::default();
    let report = notify_pending(&paths, std::slice::from_ref(&spool), &scripts);
    assert_eq!(report.taken, 1);
    assert_eq!(
        scripts.changes.calls(),
        vec![r#"write_event pkg.media.done media  {"body": "x"}"#.to_string()]
    );
    let mut left: Vec<String> = std::fs::read_dir(&spool)
        .expect("spool")
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    left.sort();
    assert_eq!(
        left,
        vec!["ev-3-1.json".to_string(), "other.txt".to_string()]
    );
}

#[test]
fn a_failed_write_keeps_the_spool_file() {
    let dir = TempDir::new("notify-spool-kept");
    let paths = paths(&dir);
    let spool = dir.0.join("spool");
    std::fs::create_dir_all(&spool).expect("spool");
    let file = spool.join("ev-1-1.json");
    std::fs::write(&file, r#"{"kind": "pkg.media.done", "subject": "media"}"#).expect("event");
    let scripts = FakeScripts {
        failure: Some(SystemErrorKind::Exited(Some(1))),
        ..FakeScripts::default()
    };
    let report = notify_pending(&paths, std::slice::from_ref(&spool), &scripts);
    assert_eq!(report.taken, 0);
    assert!(file.exists());
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.ends_with("could not be written to the event log, kept"))
    );
}

#[test]
fn the_open_flags_do_not_follow_a_link() {
    let dir = TempDir::new("notify-nofollow");
    std::fs::write(dir.0.join("file"), "{}").expect("file");
    std::os::unix::fs::symlink(dir.0.join("file"), dir.0.join("link")).expect("link");
    let error = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(spool::OPEN_FLAGS)
        .open(dir.0.join("link"))
        .expect_err("a link is refused");
    // ELOOP
    assert_eq!(error.raw_os_error(), Some(40));
}

fn paths_from(dir: &TempDir, setting: Option<&str>) -> NotifyPaths {
    let settings = dir.0.join("settings");
    std::fs::create_dir_all(&settings).expect("settings");
    if let Some(setting) = setting {
        std::fs::write(settings.join("historyStore"), setting).expect("setting");
    }
    NotifyPaths::from_config(&Config::from_variables([(
        "HS_STATE_DIR",
        dir.0.as_os_str().to_owned(),
    )]))
}

#[test]
fn the_notifier_reads_state_db_unless_the_setting_names_history_db() {
    let dir = TempDir::new("notify-store");
    let none = paths_from(&dir, None);
    assert_eq!(none.database, dir.0.join("state.db"));
    assert_eq!(none.setting_warning, None);
    let history = paths_from(&dir, Some("history\n"));
    assert_eq!(history.database, dir.0.join("history.db"));
    assert_eq!(history.setting_warning, None);
}

#[test]
fn a_setting_it_cannot_read_is_a_warning_of_the_run_and_state_db_stays() {
    let dir = TempDir::new("notify-store-bad");
    let paths = paths_from(&dir, Some("both\n"));
    assert_eq!(paths.database, dir.0.join("state.db"));
    let warning = paths.setting_warning.clone().expect("a warning");
    assert!(warning.contains("historyStore"), "{warning}");
    let report = notify_pending(&paths, &[], &FakeScripts::default());
    assert!(report.warnings.contains(&warning), "{:?}", report.warnings);
}
