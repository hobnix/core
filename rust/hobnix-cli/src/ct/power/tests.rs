use super::*;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_string).collect()
}

fn refused(line: &str) -> String {
    refused_words(&parse(&words(line)).expect_err("refused"))
}

#[test]
fn the_words_are_checked_in_the_order_of_the_script() {
    let cases = [
        (
            "plan Bad_Name start",
            "invalid instance name",
            "name.invalid",
        ),
        ("plan web fly", "unknown action", "action.unknown"),
        (
            "plan all stop",
            "'all' is only for update-all",
            "ct.all-misuse",
        ),
        ("plan web stop now", "unknown option now", "option.unknown"),
        (
            "plan web stop --autostart maybe",
            "autostart is on or off",
            "ct.value-invalid",
        ),
        (
            "plan web start --autostart off",
            "--autostart belongs to set and stop",
            "ct.option-misplaced",
        ),
        (
            "plan web stop --autostart on",
            "a stop can only keep the instance off at boot: --autostart off",
            "ct.value-invalid",
        ),
    ];
    for (line, reason, code) in cases {
        assert_eq!(
            refused(line),
            format!("status\trefused\nreason\t{reason}\ncode\t{code}\n"),
            "{line}"
        );
    }
}

#[test]
fn a_stop_with_autostart_off_or_no_keeps_it_off() {
    for value in ["off", "no"] {
        let args = words(&format!("start web stop --autostart {value}"));
        let request = parse(&args).expect("a request");
        assert_eq!(
            request,
            Request {
                is_start: true,
                instance: "web",
                is_stop: true,
                keep_off: true
            }
        );
    }
}

#[test]
fn the_plan_lines_are_those_of_the_script() {
    let args = words("plan web stop --autostart off");
    let request = parse(&args).expect("a request");
    let plan = Plan {
        steps: vec!["stop the instance".into(), "keep it off at boot".into()],
        notes: vec!["Services that go down: a, b".into()],
        confirm: None,
        facts: Value::Null,
    };
    assert_eq!(
        plan_lines(&request, &plan),
        "status\tok\nheading\tstop web\nstep\tstop the instance\nstep\tkeep it off at boot\n\
         note\tServices that go down: a, b\ncommand\tincus stop web\n\
         command\tincus config unset web boot.autostart\nlong\tno\n"
    );
}

#[test]
fn a_refusal_has_a_reason_line_per_line_and_a_failed_start_a_code() {
    let missing = Error::refused("'x' does not exist.\nFix: hs ct list");
    assert_eq!(
        refused_lines(&missing, true),
        "status\trefused\nreason\t'x' does not exist.\nreason\tFix: hs ct list\n"
    );
    let failed = Error::failed("the job could not be started");
    assert_eq!(
        refused_lines(&failed, true),
        "status\trefused\nreason\tthe job could not be started\ncode\tjob.start-failed\n"
    );
    assert!(!refused_lines(&failed, false).contains("code"));
}

#[test]
fn the_record_names_the_caller_as_job_sh_does() {
    let ask = |pairs: &[(&str, &str)]| {
        asker(|name| {
            pairs
                .iter()
                .find(|(set, _)| *set == name)
                .map(|(_, value)| (*value).to_string())
        })
    };
    for (caller, source) in [
        ("ui", "web"),
        ("web", "web"),
        ("ext", "extension"),
        ("timer", "timer"),
        ("test", "cli"),
    ] {
        assert_eq!(ask(&[("HS_CALLER", caller)]).source, source, "{caller}");
    }
    let who = ask(&[("HS_JOB_INITIATOR", "bob"), ("SUDO_USER", "anna")]);
    assert_eq!(who.initiator, "bob");
    assert_eq!(
        ask(&[("SUDO_USER", "anna"), ("USER", "root")]).initiator,
        "anna"
    );
}
