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

/// A program that reads its input and repeats it on its error output in the shape `how` says.
fn echoing(how: &str) -> String {
    format!("read -r v; {how}; exit 1")
}

fn scrubbed_run(script: &str, secret: &Secret) -> Finished {
    let shell = Shell::find();
    let masks = [Secret::new(secret.expose().trim_end())];
    let args = ["-c", script];
    let call = Call {
        streams: Streams::SecretScrubbed {
            stdin: secret,
            masks: &masks,
        },
        ..shell.call(&args)
    };
    run_it(&call).expect("ran")
}

#[test]
fn a_secret_a_program_repeats_never_leaves_the_runner() {
    let secret = Secret::new("https://ntfy.example.org/topic-Zq8RvK2mXw?x=tok3nValue99\n");
    let shapes = [
        // whole
        "echo \"failed: $v\" >&2",
        // a part of an address
        "echo \"no route to ntfy.example.org\" >&2",
        "echo \"404 /topic-Zq8RvK2mXw\" >&2",
        // percent-encoded
        "echo \"url=https%3A%2F%2Fntfy.example.org%2Ftopic-Zq8RvK2mXw\" >&2",
        // base64 of the whole value
        "printf '%s' \"$v\" | base64 -w0 >&2; echo >&2",
        // split over lines
        "echo \"${v%%topic-*}\" >&2; echo \"topic-${v#*topic-}\" >&2",
        // on the second line
        "echo ok >&2; echo \"$v\" >&2",
    ];
    for shape in shapes {
        let finished = scrubbed_run(&echoing(shape), &secret);
        let shown = String::from_utf8_lossy(&finished.stderr).into_owned();
        for forbidden in [
            "topic-Zq8RvK2mXw",
            "tok3nValue99",
            "ntfy.example.org",
            "dG9waWM",
        ] {
            assert!(
                !shown.contains(forbidden),
                "{shape}: {forbidden} in {shown:?}"
            );
        }
        assert!(!format!("{finished:?}").contains("Zq8RvK2mXw"), "{shape}");
        assert_eq!(finished.code, Some(1));
    }
}

#[test]
fn a_program_that_is_given_a_secret_gets_it_and_its_message_is_one_line() {
    let secret = Secret::new("some-secret-value\n");
    let finished = scrubbed_run(
        "read -r v; test \"$v\" = some-secret-value || exit 3; echo 'it did not work' >&2; echo more >&2; exit 1",
        &secret,
    );
    assert_eq!(finished.code, Some(1));
    assert_eq!(finished.stderr, b"it did not work");
}
