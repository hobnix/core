//! What the runner does with the error output of a program.

use super::*;

#[test]
fn error_output_is_kept_only_when_captured() {
    let shell = Shell::find();
    let args = ["-c", "echo out; echo problem >&2; exit 1"];
    let captured = Call {
        streams: Streams::KeptErrors,
        ..shell.call(&args)
    };
    let finished = run_it(&captured).expect("ran");
    assert_eq!(text(&finished), "out\n");
    assert_eq!(finished.stderr, b"problem\n");
    assert!(run_it(&shell.call(&args)).expect("ran").stderr.is_empty());
}

#[test]
fn a_program_whose_error_output_is_kept_reads_nothing() {
    let shell = Shell::find();
    let call = Call {
        streams: Streams::KeptErrors,
        ..shell.call(&["-c", "readlink /proc/$$/fd/0 >&2"])
    };
    let finished = run_it(&call).expect("ran");
    assert_eq!(finished.stderr, b"/dev/null\n");
}

#[test]
fn captured_error_output_past_the_limit_is_cut_and_marked() {
    let shell = Shell::find();
    // more than a pipe holds, so the rest has to be read for the program to end
    let args = ["-c", r"head -c 1000000 /dev/zero | tr '\0' x >&2; echo ok"];
    let call = Call {
        streams: Streams::KeptErrors,
        output_limit: 5,
        run_as: None,
        ..shell.call(&args)
    };
    let finished = run_it(&call).expect("ran");
    let mut expected = vec![b'x'; KEPT_ERRORS_LIMIT];
    expected.extend_from_slice(b"[cut]");
    assert_eq!(finished.stderr, expected);
    assert_eq!(text(&finished), "ok\n");
    assert!(!finished.is_stdout_cut, "the outputs are counted apart");
}

#[test]
fn a_process_left_behind_with_the_captured_error_output_open_does_not_hold_the_caller() {
    let shell = Shell::find();
    let call = Call {
        streams: Streams::KeptErrors,
        time_limit: Some(Duration::from_millis(300)),
        ..shell.call(&["-c", "sleep 10 >/dev/null & echo started"])
    };
    let start = Instant::now();
    let error = run_it(&call).expect_err("timed out");
    assert_eq!(*error.kind(), SystemErrorKind::TimedOut);
    assert!(start.elapsed() < Duration::from_secs(5));
}
