//! The runner against `sh`, found through `PATH`.

use super::*;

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
            stdin: Stdin::Closed,
            stderr: Stderr::Dropped,
            time_limit: Some(Duration::from_secs(20)),
            output_limit: 1 << 20,
        }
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
        ..shell.call(&["-c", "echo 0123456789"])
    };
    let finished = run_it(&call).expect("ran");
    assert_eq!(text(&finished), "01234");
    assert!(finished.is_stdout_cut);
    let exact = Call {
        output_limit: 11,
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
        stdin: Stdin::Secret(&secret),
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
        stdin: Stdin::Secret(&secret),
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
