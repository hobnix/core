//! The adapter against stand-in programs that play `incus`.

use super::super::follow::Followed;
use super::*;
use crate::db::tests::remove_directory;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

/// A folder with a program in it.
struct StandIn {
    folder: PathBuf,
}

impl StandIn {
    /// The program `file` runs `script` with `sh`.
    fn new(tag: &str, file: &str, script: &str) -> StandIn {
        let folder =
            std::env::temp_dir().join(format!("hobnix-incus-{tag}-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("folder");
        let stand_in = StandIn { folder };
        // Another process writes the program. Were it written here, a test that starts a program at that moment would hold it
        // open for writing, and starting it would fail with "text file busy".
        let written = std::process::Command::new("sh")
            .args([
                "-c",
                r#"printf '#!/bin/sh\n%s\n' "$1" > "$2" && chmod 700 "$2""#,
            ])
            .args(["sh", script, &stand_in.path(file)])
            .status()
            .expect("sh");
        assert!(written.success());
        stand_in
    }

    fn path(&self, file: &str) -> String {
        let path = self.folder.join(file);
        path.to_str().expect("UTF-8").to_string()
    }

    /// A `PATH` with the folder first.
    fn search_path(&self) -> String {
        let rest = std::env::var("PATH").expect("PATH");
        format!("{}:{rest}", self.folder.display())
    }

    fn adapter(&self, more: &[(&str, &str)]) -> IncusTool {
        let search_path = self.search_path();
        let mut variables = vec![("PATH", search_path.as_str())];
        variables.extend_from_slice(more);
        IncusTool::new(&Config::from_variables(variables))
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        remove_directory(&self.folder);
    }
}

/// Answers with one instance whose CPU limit tells how it was called and what it got from its environment.
const TELL_THE_CALL: &str = r#"printf '[{"name":"a","expanded_devices":{},"config":{"limits.cpu":"%s"}}]' "$* $LC_ALL ${INCUS_PROJECT-unset} ${HOME-unset} ${OTHER-unset}""#;

fn told(tool: &IncusTool) -> String {
    let mut instances = tool.instances().expect("a list");
    instances.remove(0).cpu_limit.expect("what was told")
}

#[test]
fn incus_in_the_search_path_is_asked_for_the_list_as_json() {
    let stand_in = StandIn::new("path", "incus", TELL_THE_CALL);
    let tool = stand_in.adapter(&[
        ("INCUS_PROJECT", "games"),
        ("HOME", "/root"),
        ("OTHER", "x"),
    ]);
    assert_eq!(told(&tool), "list -f json C games /root unset");
    assert_eq!(
        told(&stand_in.adapter(&[])),
        "list -f json C unset unset unset"
    );
}

#[test]
fn another_client_can_be_named() {
    let stand_in = StandIn::new("named", "other-client", TELL_THE_CALL);
    let by_path = stand_in.path("other-client");
    for named in [by_path.as_str(), "other-client"] {
        let tool = stand_in.adapter(&[("HS_INCUS", named)]);
        assert_eq!(told(&tool), "list -f json C unset unset unset", "{named}");
    }
}

#[test]
fn a_refusal_of_incus_carries_its_first_line() {
    let script = "echo 'Error: not authorized' >&2; echo more >&2; echo '[]'; exit 1";
    let stand_in = StandIn::new("refusal", "incus", script);
    let error = stand_in.adapter(&[]).instances().expect_err("refused");
    assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(1)));
    assert_eq!(
        error.to_string(),
        "incus list instances: exited with 1: Error: not authorized"
    );
}

#[test]
fn what_incus_says_on_the_side_of_a_success_is_no_error() {
    let stand_in = StandIn::new("warning", "incus", "echo warning >&2; echo '[]'");
    assert_eq!(stand_in.adapter(&[]).instances().expect("a list"), []);
}

#[test]
fn an_incus_that_does_not_answer_is_stopped_at_the_time_limit() {
    let stand_in = StandIn::new("late", "incus", "exec sleep 30");
    let tool = IncusTool {
        time_limit: Duration::from_millis(100),
        ..stand_in.adapter(&[])
    };
    let start = Instant::now();
    let error = tool.instances().expect_err("late");
    assert_eq!(*error.kind(), SystemErrorKind::TimedOut);
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn an_answer_past_the_limit_is_unreadable_even_when_its_start_could_be_read() {
    let stand_in = StandIn::new("long", "incus", "echo '[]     '");
    let tool = IncusTool {
        output_limit: 2,
        ..stand_in.adapter(&[])
    };
    let error = tool.instances().expect_err("cut");
    assert_eq!(*error.kind(), SystemErrorKind::Unparsable);
    assert_eq!(
        error.to_string(),
        "incus list instances: the answer cannot be read: the answer is too long or was not read to its end"
    );
}

#[test]
fn a_machine_without_incus_has_a_host_and_the_list_is_not_found() {
    let config = Config::from_variables([("PATH", "/nonexistent")]);
    let error = crate::system::Host::from_config(&config)
        .incus()
        .instances()
        .expect_err("no client");
    assert_eq!(*error.kind(), SystemErrorKind::NotFound);
    assert_eq!(error.to_string(), "incus list incus: not found");
    let named = Config::from_variables([("HS_INCUS", "/nonexistent/incus")]);
    let not_there = IncusTool::new(&named).instances().expect_err("not there");
    assert_eq!(
        not_there.to_string(),
        "incus list /nonexistent/incus: not found"
    );
}

fn web() -> InstanceName {
    InstanceName::try_from("web".to_string()).expect("a name")
}

#[test]
fn start_stop_and_unset_give_incus_their_words() {
    let script = r#"echo "$*" >> "$(dirname "$0")/calls""#;
    let stand_in = StandIn::new("change", "incus", script);
    let tool = stand_in.adapter(&[]);
    tool.start(&web()).expect("started");
    tool.stop(&web()).expect("stopped");
    tool.unset_boot_autostart(&web()).expect("unset");
    let calls = fs::read_to_string(stand_in.folder.join("calls")).expect("calls");
    assert_eq!(
        calls,
        "start web\nstop web\nconfig unset web boot.autostart\n"
    );
}

#[test]
fn a_refused_change_carries_what_incus_said() {
    let script = "echo 'Error: The instance is already running' >&2; exit 1";
    let stand_in = StandIn::new("change-refused", "incus", script);
    let tool = stand_in.adapter(&[]);
    let error = tool.start(&web()).expect_err("refused");
    assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(1)));
    assert_eq!(
        error.to_string(),
        "incus start web: exited with 1: Error: The instance is already running"
    );
    let stopped = tool.stop(&web()).expect_err("refused");
    assert_eq!(
        stopped.to_string(),
        "incus stop web: exited with 1: Error: The instance is already running"
    );
    let unset = tool.unset_boot_autostart(&web()).expect_err("refused");
    assert_eq!(*unset.kind(), SystemErrorKind::Exited(Some(1)));
}

#[test]
fn a_machine_without_incus_starts_nothing() {
    let named = Config::from_variables([("HS_INCUS", "/nonexistent/incus")]);
    let error = IncusTool::new(&named).start(&web()).expect_err("not there");
    assert_eq!(*error.kind(), SystemErrorKind::NotFound);
}

/// The lines a follower gives until it ends.
fn lines_of(mut follower: Box<dyn LineFollower>) -> Vec<String> {
    let mut lines = Vec::new();
    loop {
        match follower.next_line(Duration::from_secs(5)) {
            Followed::Line(line) => lines.push(line),
            Followed::Nothing | Followed::Ended => return lines,
        }
    }
}

#[test]
fn the_lifecycle_is_followed_with_its_arguments() {
    let stand_in = StandIn::new("follow-lifecycle", "incus", r#"echo "$*"; echo second"#);
    let lines = lines_of(stand_in.adapter(&[]).follow_lifecycle().expect("follows"));
    assert_eq!(lines, ["monitor --type=lifecycle --format=json", "second"]);
}

#[test]
fn the_docker_events_are_followed_in_the_instance_with_every_filter() {
    let stand_in = StandIn::new("follow-docker", "incus", r#"echo "$*""#);
    let lines = lines_of(stand_in.adapter(&[]).follow_docker().expect("follows"));
    let [line] = lines.as_slice() else {
        panic!("one line, got {lines:?}");
    };
    assert!(
        line.starts_with(
            "exec docker -- docker events --format {{json .}} --filter type=container "
        )
    );
    assert!(line.contains("--filter type=network --filter type=volume --filter event=create "));
    assert!(line.ends_with("--filter event=mount --filter event=unmount"));
    assert!(!line.contains("exec_") && !line.contains("health_status"));
}

#[test]
fn without_a_client_nothing_is_followed() {
    let adapter = IncusTool::new(&Config::from_variables([("PATH", "/nonexistent")]));
    let error = adapter.follow_lifecycle().expect_err("no client");
    assert_eq!(*error.kind(), SystemErrorKind::NotFound);
}
