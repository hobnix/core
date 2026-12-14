use super::*;

const STAYS: &str = "# a comment\nupdate\n\ndisk * recover\nsystem rollback\n";

fn rows() -> Vec<Row> {
    registry::parse(
        "user\tplain\tplain.sh\t-\t-\t-\treads\n\
user\tshare <share> show\tshare.sh\tshow {1}\t-\t-\n\
user\tcache\tcache.sh\t-\t-\t-\tlong\n\
user\tbulk\tbulk.sh\t--hs-words\t-\t-\tlong\n\
user\tdisk <disk> wipe\tdisk.sh\twipe {1}\t-\t-\tchanges,topic:disks\n\
user\tsave\tsave.sh\t-\t-\t-\tlong,changes\n\
user\told\told.sh\t-\t-\t-\tlegacy:ext x old\n\
user\tproto\tproto.sh\t-\t-\t-\tproto\n\
sys\tsys ct list\trust:ct\t--list\t-\t-\tfallback:manage-ct.sh\n\
sys\tsys thing\tthing.sh\t-\t-\t-\n\
user\text <package>\text.sh\tshow {1}\t-\t-\n\
user\tflag\tflag.sh\tgo {?--dry-run}\t-\t-\n",
    )
    .unwrap_or_default()
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

fn planned(text: &str) -> Plan {
    plan(&rows(), &words(text), false, STAYS)
}

fn at_terminal(text: &str) -> Plan {
    plan(&rows(), &words(text), true, STAYS)
}

fn run(script: &str, args: &str, plain: bool) -> Plan {
    Plan::Run {
        script: script.into(),
        args: words(args),
        plain,
        after: None,
    }
}

#[test]
fn a_plain_row_runs_its_script_with_the_built_arguments() {
    assert_eq!(
        planned("share media show"),
        run("share.sh", "show media", false)
    );
    assert_eq!(planned("plain a b"), run("plain.sh", "a b", false));
}

#[test]
fn a_system_row_runs_plain_when_nobody_is_at_a_terminal() {
    // the web interface and the timers name a caller: no question is asked
    assert_eq!(planned("sys thing x"), run("thing.sh", "x", true));
}

#[test]
fn a_system_row_at_a_terminal_goes_to_the_shell_dispatcher_which_asks() {
    assert_eq!(at_terminal("sys thing x"), Plan::Shell);
    // a user row is not asked about
    assert_eq!(at_terminal("plain"), run("plain.sh", "", false));
}

#[test]
fn what_needs_the_shell_dispatcher_goes_to_it() {
    for typed in [
        "old",
        "proto",
        "sys ct list",
        "ext games",
        "sys ext list",
        "help",
        "",
        "sys registry",
        "sys complete share",
        "unknown words",
        "flag --force",
        "share media show --x",
    ] {
        assert_eq!(planned(typed), Plan::Shell, "{typed}");
    }
}

#[test]
fn the_option_a_template_names_is_taken() {
    assert_eq!(
        planned("flag --dry-run"),
        run("flag.sh", "go --dry-run", false)
    );
}

#[test]
fn a_row_with_the_flag_changes_carries_what_the_launcher_does_after_it() {
    assert_eq!(
        planned("disk sda wipe"),
        Plan::Run {
            script: "disk.sh".into(),
            args: words("wipe sda"),
            plain: false,
            after: Some(After {
                typed: "disk sda wipe".into(),
                flags: "changes,topic:disks".into(),
                path: "disk <disk> wipe".into()
            })
        }
    );
}

#[test]
fn a_long_row_runs_plain_unless_a_person_at_a_terminal_would_be_offered_a_job() {
    // nobody at a terminal, or a caller named: no offer
    assert_eq!(planned("cache"), run("cache.sh", "", false));
    assert_eq!(
        planned("cache --foreground"),
        run("cache.sh", "--foreground", false)
    );
    // at a terminal: the shell dispatcher asks, unless the words say no
    assert_eq!(at_terminal("cache"), Plan::Shell);
    assert_eq!(
        at_terminal("cache --dry-run"),
        run("cache.sh", "--dry-run", false)
    );
    assert_eq!(
        at_terminal("cache --help"),
        run("cache.sh", "--help", false)
    );
    assert_eq!(
        at_terminal("cache --foreground"),
        run("cache.sh", "", false)
    );
    assert_eq!(
        at_terminal("cache --foreground --x"),
        run("cache.sh", "--x", false)
    );
}

#[test]
fn a_long_row_with_hs_words_takes_only_foreground() {
    assert_eq!(at_terminal("bulk"), Plan::Shell);
    assert_eq!(
        at_terminal("bulk --foreground"),
        run("bulk.sh", "--hs-words", false)
    );
    assert_eq!(
        at_terminal("bulk other"),
        run("bulk.sh", "--hs-words other", false)
    );
}

#[test]
fn a_row_that_is_long_and_changes_is_both() {
    assert_eq!(at_terminal("save"), Plan::Shell);
    let Plan::Run { after, .. } = planned("save") else {
        panic!("a plan to run");
    };
    assert_eq!(after.map(|plan| plan.typed), Some("save".to_string()));
}

#[test]
fn a_command_of_the_stays_bash_list_is_never_planned_for_rust() {
    let rows = registry::parse(
        "user\tupdate\tupdate.sh\t-\t-\t-\n\
user\tdisk <disk> recover\tdisk.sh\trecover {1}\t-\t-\n\
user\tdisk <disk> test\tdisk.sh\ttest {1}\t-\t-\n\
user\tsystem rollback\tsystem.sh\trollback\t-\t-\n\
user\tsystem gc\tsystem.sh\tgc\t-\t-\n",
    )
    .unwrap_or_default();
    let plan_of = |text: &str, stays: &str| plan(&rows, &words(text), false, stays);
    for typed in [
        "update",
        "update --preview",
        "disk sda recover",
        "system rollback",
    ] {
        assert_eq!(plan_of(typed, STAYS), Plan::Shell, "{typed}");
    }
    for typed in ["disk sda test", "system gc"] {
        assert!(matches!(plan_of(typed, STAYS), Plan::Run { .. }), "{typed}");
    }
    // a list that cannot be read stands for everything
    assert_eq!(plan_of("system gc", "*"), Plan::Shell);
}
