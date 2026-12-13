use super::*;

const STAYS: &str = "# a comment\nupdate\n\ndisk * recover\nsystem rollback\n";

fn rows() -> Vec<Row> {
    registry::parse(
        "user\tplain\tplain.sh\t-\t-\t-\treads\n\
user\tshare <share> show\tshare.sh\tshow {1}\t-\t-\n\
user\tcache\tcache.sh\t-\t-\t-\tlong\n\
user\tdisk <disk> wipe\tdisk.sh\twipe {1}\t-\t-\tchanges,topic:disks\n\
user\told\told.sh\t-\t-\t-\tlegacy:ext x old\n\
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

#[test]
fn a_plain_row_runs_its_script_with_the_built_arguments() {
    assert_eq!(
        planned("share media show"),
        Plan::Run {
            script: "share.sh".into(),
            args: words("show media"),
            plain: false
        }
    );
    assert_eq!(
        planned("plain a b"),
        Plan::Run {
            script: "plain.sh".into(),
            args: words("a b"),
            plain: false
        }
    );
}

#[test]
fn a_system_row_runs_plain_when_a_caller_is_named() {
    // nobody is at a terminal (the web interface and the timers name a caller): no question is asked
    assert_eq!(
        planned("sys thing x"),
        Plan::Run {
            script: "thing.sh".into(),
            args: words("x"),
            plain: true
        }
    );
}

#[test]
fn a_system_row_at_a_terminal_goes_to_the_shell_dispatcher_which_asks() {
    assert_eq!(
        plan(&rows(), &words("sys thing x"), true, STAYS),
        Plan::Shell
    );
    // a user row is not asked about
    assert_eq!(
        plan(&rows(), &words("plain"), true, STAYS),
        Plan::Run {
            script: "plain.sh".into(),
            args: Vec::new(),
            plain: false
        }
    );
}

#[test]
fn what_needs_the_shell_dispatcher_goes_to_it() {
    for typed in [
        "cache",
        "disk sda wipe",
        "old",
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
        Plan::Run {
            script: "flag.sh".into(),
            args: words("go --dry-run"),
            plain: false
        }
    );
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
