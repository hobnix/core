//! The adapter against a stand-in for a `journalctl` that hangs.

use super::*;

#[test]
fn a_journalctl_that_hangs_is_stopped_and_the_error_says_after_how_long() {
    // `sh -c` stands in for journalctl, so no program file has to be written
    // the PATH of the test run: the Nix build has no `sleep` in /bin or /usr/bin
    let search_path = std::env::var("PATH").expect("PATH");
    let config = Config::from_variables([("PATH", search_path.as_str()), ("HS_JOURNALCTL", "sh")]);
    let mut journal = JournalTool::new(&config);
    assert_eq!(journal.time_limit, TIME_LIMIT);
    journal.time_limit = Duration::from_secs(1);

    let error = journal
        .printed(&["-c".to_string(), "sleep 60".to_string()])
        .expect_err("stopped");

    assert_eq!(*error.kind(), SystemErrorKind::TimedOut);
    assert_eq!(
        error.to_string(),
        "journal run journalctl: timed out: stopped after 1 s"
    );
}
