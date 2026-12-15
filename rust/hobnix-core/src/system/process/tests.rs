//! The runner against `sh`, found through `PATH`.

mod error_output;

use super::*;
use crate::db::tests::remove_directory;
use std::error::Error as _;
use std::fs;
use std::path::PathBuf;

/// One run of `sh -c <script>` with nothing named in its environment.
struct Shell {
    program: Program,
    search_path: std::ffi::OsString,
}

impl Shell {
    fn find() -> Shell {
        let search_path = std::env::var_os("PATH").expect("PATH");
        let program = Program::find("sh", &search_path).expect("sh");
        Shell {
            program,
            search_path,
        }
    }

    fn call<'a>(&'a self, args: &'a [&'a str]) -> Call<'a> {
        Call {
            program: &self.program,
            args,
            search_path: &self.search_path,
            env: &[],
            streams: reading(Stdin::Closed),
            time_limit: Some(Duration::from_secs(20)),
            output_limit: 1 << 20,
            run_as: None,
        }
    }
}

/// This input, with the error output dropped.
fn reading(stdin: Stdin<'_>) -> Streams<'_> {
    Streams::Unkept {
        stdin,
        stderr: Stderr::Dropped,
    }
}

fn run_it(call: &Call<'_>) -> Result<Finished, SystemError> {
    run(call, SystemName::Scripts, "run", "a test script")
}

fn text(finished: &Finished) -> String {
    String::from_utf8_lossy(&finished.stdout).into_owned()
}

#[test]
fn a_program_over_its_time_limit_is_killed_and_reaped() {
    let shell = Shell::find();
    // `exec`: the process that is killed is the one that sleeps; it prints its id first
    let call = Call {
        time_limit: Some(Duration::from_millis(50)),
        ..shell.call(&["-c", "exec sleep 30"])
    };
    let start = Instant::now();
    let error = run_it(&call).expect_err("timed out");
    assert_eq!(*error.kind(), SystemErrorKind::TimedOut);
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_process_left_behind_with_the_output_open_does_not_hold_the_caller() {
    let shell = Shell::find();
    let call = Call {
        time_limit: Some(Duration::from_millis(300)),
        ..shell.call(&["-c", "sleep 10 & echo started"])
    };
    let start = Instant::now();
    let error = run_it(&call).expect_err("timed out");
    assert_eq!(*error.kind(), SystemErrorKind::TimedOut);
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn output_past_the_limit_is_cut_and_marked() {
    let shell = Shell::find();
    let call = Call {
        output_limit: 5,
        run_as: None,
        ..shell.call(&["-c", "echo 0123456789"])
    };
    let finished = run_it(&call).expect("ran");
    assert_eq!(text(&finished), "01234");
    assert!(finished.is_stdout_cut);
    let exact = Call {
        output_limit: 11,
        run_as: None,
        ..shell.call(&["-c", "echo 0123456789"])
    };
    assert!(!run_it(&exact).expect("ran").is_stdout_cut);
}

#[test]
fn the_environment_holds_only_named_variables() {
    // cargo sets this for every test, so the parent has something that must not arrive
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let shell = Shell::find();
    let env = [("HS_NAMED", OsStr::new("yes"))];
    let call = Call {
        env: &env,
        ..shell.call(&["-c", "env"])
    };
    let finished = run_it(&call).expect("ran");
    let output = text(&finished);
    let mut names: Vec<&str> = output
        .lines()
        .filter_map(|line| line.split_once('=').map(|(name, _)| name))
        // what a shell adds on its own
        .filter(|name| !["PWD", "OLDPWD", "SHLVL", "_"].contains(name))
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["HS_NAMED", "LC_ALL", "PATH"]);
    assert!(output.lines().any(|line| line == "LC_ALL=C"));
}

#[test]
fn a_secret_reaches_the_program_only_on_stdin() {
    let shell = Shell::find();
    let secret = Secret::new("hunter2-Grün\n");
    let script = r#"read -r line; echo "stdin:$line"; tr '\0' ' ' < /proc/$$/cmdline; echo; env"#;
    let args = ["-c", script];
    let call = Call {
        streams: reading(Stdin::Secret(&secret)),
        ..shell.call(&args)
    };
    assert!(!format!("{call:?}").contains("hunter2"));
    let finished = run_it(&call).expect("ran");
    let output = text(&finished);
    let (first, rest) = output.split_once('\n').expect("two parts");
    assert_eq!(first, "stdin:hunter2-Grün");
    assert!(!rest.contains("hunter2"), "arguments or environment");
}

#[test]
fn a_program_that_does_not_take_its_input_is_an_error() {
    let shell = Shell::find();
    // more than a pipe holds, to a program that ends without reading
    let secret = Secret::new("x".repeat(1 << 20));
    let call = Call {
        streams: reading(Stdin::Secret(&secret)),
        ..shell.call(&["-c", "exit 0"])
    };
    let error = run_it(&call).expect_err("not taken");
    assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(0)));
    assert!(!format!("{error} {error:?}").contains("xxxx"));
}

#[test]
fn a_missing_program_is_not_found() {
    let shell = Shell::find();
    let gone = Program::find("/nonexistent/program", &shell.search_path).expect("a path");
    let call = Call {
        program: &gone,
        ..shell.call(&[])
    };
    let error = run_it(&call).expect_err("not there");
    assert_eq!(*error.kind(), SystemErrorKind::NotFound);
    assert_eq!(
        error.to_string(),
        "scripts run /nonexistent/program: not found"
    );
}

#[test]
fn a_non_zero_exit_is_a_result_not_an_error() {
    let shell = Shell::find();
    let finished = run_it(&shell.call(&["-c", "echo inactive; exit 3"])).expect("ran");
    assert_eq!(finished.code, Some(3));
    assert_eq!(text(&finished), "inactive\n");
}

#[test]
fn a_program_ended_by_a_signal_has_no_exit_code() {
    let shell = Shell::find();
    let finished = run_it(&shell.call(&["-c", "kill -9 $$"])).expect("ran");
    assert_eq!(finished.code, None);
}

#[test]
fn a_call_without_a_time_limit_waits_for_the_end() {
    let shell = Shell::find();
    let call = Call {
        time_limit: None,
        ..shell.call(&["-c", "echo done"])
    };
    assert_eq!(text(&run_it(&call).expect("ran")), "done\n");
}

/// A folder for the files of one test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let folder =
            std::env::temp_dir().join(format!("hobnix-runner-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).expect("folder");
        Folder(folder)
    }

    fn file(&self, name: &str) -> String {
        let path = self.0.join(name);
        path.to_str().expect("UTF-8").to_string()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        remove_directory(&self.0);
    }
}

/// Waits until `is_so` holds. The limit is far past what is expected, for a loaded machine.
fn wait_for(what: &str, is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(
            start.elapsed() < Duration::from_mins(1),
            "waited for {what}"
        );
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// True when the process whose id is in `id_file` runs no more: it is gone, or only waits to be collected.
fn has_ended(id_file: &str) -> bool {
    let id = fs::read_to_string(id_file).expect("the grandchild was started");
    fs::read_to_string(format!("/proc/{}/stat", id.trim())).map_or(true, |stat| {
        stat.rsplit_once(") ")
            .is_some_and(|(_, state)| state.starts_with(['Z', 'X']))
    })
}

/// A grandchild that writes the marker `$1` after some seconds unless it is stopped; its id goes to the file `$0`.
/// `redirections` decide which pipes of the program it keeps open.
fn grandchild(redirections: &str) -> String {
    format!(r#"(sleep 4; : > "$1") {redirections} & echo $! > "$0""#)
}

/// Runs `script`, which must run past its time limit, and checks that its grandchild was stopped before it wrote its marker.
fn the_time_out_stops_the_grandchild(name: &str, script: &str, stdin: Stdin<'_>) {
    let shell = Shell::find();
    let folder = Folder::new(name);
    let (id_file, marker) = (folder.file("id"), folder.file("marker"));
    let args = ["-c", script, &id_file, &marker];
    let call = Call {
        streams: reading(stdin),
        // long enough for a loaded machine to start the grandchild, shorter than the grandchild takes
        time_limit: Some(Duration::from_secs(2)),
        ..shell.call(&args)
    };
    let error = run_it(&call).expect_err("timed out");
    assert_eq!(*error.kind(), SystemErrorKind::TimedOut);
    assert!(error.source().is_none(), "{:?}", error.source());
    wait_for("the end of the grandchild", || has_ended(&id_file));
    // a grandchild that was left alone ends only after it wrote the marker
    assert!(!fs::exists(&marker).expect("marker"), "it ran on");
}

#[test]
fn a_time_out_stops_what_a_running_program_started() {
    let script = format!("{}; sleep 30", grandchild(">/dev/null 2>&1"));
    the_time_out_stops_the_grandchild("running", &script, Stdin::Closed);
}

#[test]
fn a_time_out_stops_what_keeps_the_output_of_an_ended_program_open() {
    let script = format!("{}; echo started", grandchild("2>/dev/null"));
    the_time_out_stops_the_grandchild("output", &script, Stdin::Closed);
}

#[test]
fn a_time_out_stops_what_keeps_the_input_of_an_ended_program_open() {
    // more than a pipe holds, and nobody reads it
    let secret = Secret::new("x".repeat(1 << 20));
    // a shell gives a background command no input of its own accord: it gets the one of the program as file 3
    let script = format!("exec 3<&0; {}", grandchild("<&3 >/dev/null 2>&1"));
    the_time_out_stops_the_grandchild("input", &script, Stdin::Secret(&secret));
}

#[test]
fn a_call_that_ends_in_time_leaves_what_it_started_alone() {
    let shell = Shell::find();
    let folder = Folder::new("in-time");
    let marker = folder.file("marker");
    let script = r#"(sleep 1; : > "$0") >/dev/null 2>&1 & echo done"#;
    let args = ["-c", script, &marker];
    let finished = run_it(&shell.call(&args)).expect("ran");
    assert_eq!(text(&finished), "done\n");
    wait_for("the marker", || fs::exists(&marker).expect("marker"));
}

/// Set in the copy of this test program that runs with SIGCHLD ignored.
const IGNORING_CHILDREN: &str = "HOBNIX_TEST_IGNORING_CHILDREN";

/// Runs the test `name` of this program again, alone, with SIGCHLD ignored: then the kernel collects every child itself. A
/// process can only get this from its parent without unsafe code.
fn run_again_ignoring_children(name: &str) {
    let again = Command::new("env")
        .arg("--ignore-signal=CHLD")
        .arg(std::env::current_exe().expect("this program"))
        .args(["--exact", &format!("system::process::tests::{name}")])
        .env(IGNORING_CHILDREN, "1")
        .output()
        .expect("env");
    let report = String::from_utf8_lossy(&again.stdout);
    assert!(report.contains("test result: ok. 1 passed"), "{report}");
}

/// Runs `script`, whose grandchild keeps the group alive and writes the marker `$0`. The program is collected by the kernel, so
/// the runner must kill nothing: the error of `kind` says so, and the grandchild writes its marker.
fn nothing_is_killed_by_id(name: &str, script: &str, limit: Duration, kind: SystemErrorKind) {
    let shell = Shell::find();
    let folder = Folder::new(name);
    let marker = folder.file("marker");
    let args = ["-c", script, &marker];
    let call = Call {
        time_limit: Some(limit),
        ..shell.call(&args)
    };
    let error = run_it(&call).expect_err("the end of the program cannot be seen");
    assert_eq!(*error.kind(), kind);
    let cause = error.source().expect("a cause").to_string();
    assert!(
        cause.starts_with("processes it started may still run, "),
        "{cause}"
    );
    wait_for("the marker", || fs::exists(&marker).expect("marker"));
}

#[test]
fn a_program_that_cannot_be_waited_for_leads_to_no_kill() {
    if std::env::var_os(IGNORING_CHILDREN).is_none() {
        return run_again_ignoring_children("a_program_that_cannot_be_waited_for_leads_to_no_kill");
    }
    nothing_is_killed_by_id(
        "no-wait",
        r#"(sleep 1; : > "$0") >/dev/null 2>&1 & echo done"#,
        Duration::from_secs(20),
        SystemErrorKind::Exited(None),
    );
}

#[test]
fn a_late_output_of_a_collected_program_leads_to_no_kill() {
    if std::env::var_os(IGNORING_CHILDREN).is_none() {
        return run_again_ignoring_children(
            "a_late_output_of_a_collected_program_leads_to_no_kill",
        );
    }
    nothing_is_killed_by_id(
        "collected",
        r#"(sleep 4; : > "$0") 2>/dev/null & echo started"#,
        Duration::from_secs(2),
        SystemErrorKind::TimedOut,
    );
}

#[test]
fn without_kill_the_program_is_stopped_and_the_error_says_what_may_run_on() {
    let shell = Shell::find();
    let folder = Folder::new("no-kill");
    let id_file = folder.file("id");
    let sleep = Program::find("sleep", &shell.search_path).expect("sleep");
    let sleep = sleep.path().to_str().expect("UTF-8");
    let args = ["-c", r#"echo $$ > "$0"; exec "$1" 30"#, &id_file, sleep];
    let call = Call {
        search_path: OsStr::new("/nonexistent"),
        time_limit: Some(Duration::from_secs(2)),
        ..shell.call(&args)
    };
    let start = Instant::now();
    let error = run_it(&call).expect_err("timed out");
    assert!(start.elapsed() < Duration::from_secs(20));
    assert_eq!(*error.kind(), SystemErrorKind::TimedOut);
    assert_eq!(
        error.source().map(ToString::to_string).as_deref(),
        Some(
            "processes it started may still run, its process group was not killed: no kill program in the PATH"
        )
    );
    // collected, so not even a zombie is left
    let id = fs::read_to_string(&id_file).expect("started");
    assert!(!fs::exists(format!("/proc/{}", id.trim())).expect("/proc"));
}
