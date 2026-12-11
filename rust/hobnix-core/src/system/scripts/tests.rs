//! The adapter against stand-in scripts. That the real lib/job.sh gets what it needs through [`Scripts::start_job`] is tested in
//! tests/vault-change-rust.sh: the build of the program has the sources of `rust/` only.

use super::*;
use crate::db::tests::TempDir;
use std::error::Error as _;
use std::fs;
use std::time::Instant;

/// A folder of stand-in scripts, with a `name with ü` in its path.
struct Scripted {
    folder: TempDir,
}

impl Scripted {
    fn new(tag: &str) -> Scripted {
        let folder = TempDir::new(&format!("scripts-ü-{tag}"));
        fs::create_dir_all(folder.0.join("lib")).expect("lib");
        Scripted { folder }
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.folder.0.join(file), text).expect("script");
    }

    /// The adapter for this folder, with `more` in the environment of the program.
    fn adapter(&self, more: &[(&str, &str)]) -> BashScripts {
        let path = std::env::var("PATH").expect("PATH");
        let folder = self.folder.0.to_str().expect("UTF-8").to_string();
        let mut variables = vec![
            ("PATH".to_string(), path),
            ("HS_SCRIPTS".to_string(), folder),
        ];
        variables.extend(
            more.iter()
                .map(|(name, value)| ((*name).to_string(), (*value).to_string())),
        );
        BashScripts::new(&Config::from_variables(variables))
    }
}

fn job() -> JobSpec {
    JobSpec {
        slug: "vault-close".to_string(),
        description: "hs vault close".to_string(),
        argv: vec!["bash".to_string(), "/Tür/vault.sh".to_string()],
    }
}

#[test]
fn the_vault_usage_is_what_the_script_prints_whatever_its_exit_status() {
    let scripted = Scripted::new("usage");
    scripted.write(
        "vault.sh",
        "echo \"$1 $LC_ALL $HS_PLAIN $HS_LANG $HS_CALLER ${HS_GUIDED_TTY:-no-tty} Zürich\"; echo noise >&2; exit 3\n",
    );
    let adapter = scripted.adapter(&[("HS_GUIDED_TTY", "1")]);
    assert_eq!(adapter.vault_usage(), "usage C 1 en ui no-tty Zürich\n");
}

#[test]
fn another_vault_script_can_be_named() {
    let scripted = Scripted::new("other-vault");
    scripted.write("other.sh", "echo other\n");
    let other = scripted.folder.0.join("other.sh");
    let adapter = scripted.adapter(&[("HS_VAULT", other.to_str().expect("UTF-8"))]);
    assert_eq!(adapter.vault_usage(), "other\n");
}

#[test]
fn a_job_goes_to_hs_job_word_for_word() {
    let scripted = Scripted::new("job");
    // lib/job-start.sh as it is installed does these two lines
    scripted.write(
        "lib/job-start.sh",
        ". \"$(dirname \"$0\")/job.sh\" || exit 1\nhs_job \"$@\"\n",
    );
    scripted.write(
        "lib/job.sh",
        "hs_job() { printf '%s|' \"$@\" \"$SUDO_USER\" \"$HS_CALLER\"; echo; }\n",
    );
    let adapter = scripted.adapter(&[("SUDO_USER", "jürgen"), ("HS_CALLER", "web")]);
    let unit = adapter.start_job(&job()).expect("started");
    assert_eq!(
        unit,
        "vault-close|hs vault close|--|bash|/Tür/vault.sh|jürgen|web|"
    );
}

#[test]
fn a_sys_run_of_the_web_interface_names_web_as_its_caller() {
    let scripted = Scripted::new("sys-caller");
    for more in [&[][..], &[("HS_CALLER", "timer")][..]] {
        let adapter = scripted.adapter(more);
        let callers: Vec<_> = adapter
            .sys
            .variables
            .iter()
            .filter(|(name, _)| name == "HS_CALLER")
            .map(|(_, value)| value.to_str())
            .collect();
        assert_eq!(callers, [Some("web")]);
    }
}

#[test]
fn a_job_that_cannot_start_is_failed_with_the_reason_as_cause() {
    let scripted = Scripted::new("job-fails");
    scripted.write("lib/job-start.sh", "exit 4\n");
    let error = scripted.adapter(&[]).start_job(&job()).expect_err("fails");
    assert!(matches!(error, Error::Failed(_)), "{error:?}");
    assert_eq!(error.message(), "the job could not be started");
    let cause = error
        .source()
        .and_then(|source| source.downcast_ref::<SystemError>())
        .expect("the system error");
    assert_eq!(*cause.kind(), SystemErrorKind::Exited(Some(4)));
}

#[test]
fn a_job_start_that_does_not_end_is_stopped_at_its_time_limit() {
    let scripted = Scripted::new("job-hangs");
    scripted.write("lib/job-start.sh", "exec sleep 30\n");
    let mut adapter = scripted.adapter(&[]);
    assert_eq!(adapter.start_job_time_limit, START_JOB_TIME_LIMIT);
    adapter.start_job_time_limit = Duration::from_millis(100);
    let began = Instant::now();
    let error = adapter.start_job(&job()).expect_err("too long");
    assert!(began.elapsed() < Duration::from_secs(5));
    let cause = error
        .source()
        .and_then(|source| source.downcast_ref::<SystemError>())
        .expect("the system error");
    assert_eq!(*cause.kind(), SystemErrorKind::TimedOut);
}

#[test]
fn remote_gets_the_secret_on_stdin_and_gives_code_and_output() {
    let scripted = Scripted::new("remote");
    scripted.write(
        "remote.sh",
        "read -r pw; echo \"$* got $pw caller=${HS_CALLER-none}\"; exit 1\n",
    );
    let secret = Secret::new("Paßwort\n");
    let answer = scripted
        .adapter(&[])
        .remote(&["accept-mount", "alpha"], Some(&secret));
    assert_eq!(
        answer,
        Some((
            1,
            "accept-mount alpha got Paßwort caller=none\n".to_string()
        ))
    );
}

#[test]
fn scripts_errors_carry_nothing_a_script_wrote() {
    let scripted = Scripted::new("no-detail");
    scripted.write(
        "lib/event-emit.sh",
        "echo hunter2; echo hunter2 >&2; exit 1\n",
    );
    let error = scripted
        .adapter(&[])
        .emit_event("remote.x", "-", "-", Some("info"), Some("{}"))
        .expect_err("fails");
    assert_eq!(
        error.to_string(),
        "scripts write the event remote.x: exited with 1"
    );
    assert!(!format!("{error:?}").contains("hunter2"));
}

#[test]
fn an_event_goes_to_the_script_with_its_words() {
    let scripted = Scripted::new("event");
    let log = scripted.folder.0.join("event.log");
    scripted.write(
        "lib/event-emit.sh",
        "printf '%s|' \"$@\" > \"$(dirname \"$0\")/../event.log\"\n",
    );
    let adapter = scripted.adapter(&[]);
    adapter
        .emit_event("remote.x", "media", "-", Some("warn"), Some("{\"a\":1}"))
        .expect("written");
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "remote.x|media|-|--level|warn|--payload|{\"a\":1}|"
    );
    // no level and no payload: neither option is passed, so the kind's level is taken and no payload is written
    adapter
        .emit_event("job.queued", "j-1", "job queued", None, None)
        .expect("written");
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "job.queued|j-1|job queued|"
    );
}

#[test]
fn the_live_state_is_refreshed_for_the_resources_it_names() {
    let scripted = Scripted::new("live");
    let log = scripted.folder.0.join("live.log");
    scripted.write(
        "live.sh",
        "printf '%s|' \"$@\" > \"$(dirname \"$0\")/live.log\"\n",
    );
    let adapter = scripted.adapter(&[]);
    adapter
        .refresh_live(&["instance:web".to_string(), "instance:db".to_string()])
        .expect("refreshed");
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "refresh|instance:web|instance:db|"
    );
    // no resource: every topic, as hs_job asks
    adapter.refresh_live(&[]).expect("refreshed");
    assert_eq!(fs::read_to_string(&log).expect("log"), "refresh|--all|");
    // a kind without a row, or a name that is no instance name: every topic, then one error that names only the kinds
    let words = [
        "instance:web",
        "dataset:tank/secret",
        "instance:../x y",
        "Bad Kind:z",
        "dataset:other",
    ];
    let words: Vec<String> = words.iter().map(ToString::to_string).collect();
    let unnamed = adapter.refresh_live(&words).expect_err("refused");
    assert_eq!(fs::read_to_string(&log).expect("log"), "refresh|--all|");
    assert_eq!(*unnamed.kind(), SystemErrorKind::Refused);
    let text = unnamed.to_string();
    assert!(text.contains("dataset,instance,?"), "{text}");
    assert!(!text.contains("tank") && !text.contains("../x"), "{text}");
    scripted.write("live.sh", "exit 2\n");
    let error = adapter.refresh_live(&[]).expect_err("failed");
    assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(2)));
}

#[test]
fn topics_are_counted_up_as_named_and_odd_words_are_left_out() {
    let scripted = Scripted::new("topics");
    let log = scripted.folder.0.join("live.log");
    scripted.write(
        "live.sh",
        "printf '%s|' \"$@\" > \"$(dirname \"$0\")/live.log\"\n",
    );
    let adapter = scripted.adapter(&[]);
    let topics = ["jobs-running", "event:service.failed", "@ext-confinefx"];
    let topics: Vec<String> = topics.iter().map(ToString::to_string).collect();
    adapter.refresh_topics(&topics).expect("refreshed");
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "refresh|jobs-running|event:service.failed|@ext-confinefx|"
    );
    let overlong = "x".repeat(129);
    let odd = ["--all", "@ext-a b", "", overlong.as_str(), "jobs-running"];
    let odd: Vec<String> = odd.iter().map(ToString::to_string).collect();
    let error = adapter.refresh_topics(&odd).expect_err("left out");
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "refresh|jobs-running|"
    );
    assert_eq!(*error.kind(), SystemErrorKind::Refused);
    assert!(!error.to_string().contains("a b"), "{error}");
    // nothing left: no call
    fs::remove_file(&log).expect("removed");
    adapter
        .refresh_topics(&["-x".to_string()])
        .expect_err("left out");
    assert!(!log.exists());
}

#[test]
fn the_job_records_are_counted_up_by_the_script_with_the_switch_of_the_job_library() {
    let scripted = Scripted::new("bump");
    scripted.write(
        "lib/job-bump.sh",
        "printf '%s|%s' \"$#\" \"${HS_JOB_NOBUMP:-}\" > \"$(dirname \"$0\")/../bump.log\"\n",
    );
    let adapter = scripted.adapter(&[("HS_JOB_NOBUMP", "1")]);
    adapter.bump_job_records().expect("counted");
    let log = scripted.folder.0.join("bump.log");
    assert_eq!(fs::read_to_string(log).expect("log"), "0|1");
    scripted.write("lib/job-bump.sh", "exit 3\n");
    let error = adapter.bump_job_records().expect_err("failed");
    assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(3)));
}

#[test]
fn every_kind_that_is_sent_has_its_row_in_event_topics() {
    let table = fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/lib/event-topics.tsv"),
    )
    .expect("event-topics.tsv");
    for kind in refresh::REFRESH_KINDS {
        let row = format!("resource.{kind}\t");
        assert!(table.lines().any(|line| line.starts_with(&row)), "{kind}");
    }
}

#[test]
fn a_push_goes_to_notify_with_its_category_title_and_message() {
    let scripted = Scripted::new("notify");
    let log = scripted.folder.0.join("notify.log");
    scripted.write(
        "notify.sh",
        "printf '%s|' \"$@\" > \"$(dirname \"$0\")/notify.log\"\n",
    );
    let adapter = scripted.adapter(&[]);
    adapter
        .notify("ok", "hs", "Start web finished")
        .expect("sent");
    assert_eq!(
        fs::read_to_string(log).expect("log"),
        "--category|ok|hs|Start web finished|"
    );
    scripted.write("notify.sh", "exit 3\n");
    let error = adapter
        .notify("ok", "hs", "Start web finished")
        .expect_err("failed");
    assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(3)));
    assert!(!error.to_string().contains("Start web"));
}

fn web() -> InstanceName {
    InstanceName::try_from("web".to_string()).expect("a name")
}

#[test]
fn the_users_of_an_instance_are_the_first_field_of_each_line() {
    let scripted = Scripted::new("users");
    scripted.write(
        "manage-ct.sh",
        "echo \"$*\" > \"$(dirname \"$0\")/users.log\"\nprintf 'immich\\t1000\\t1000\\tnode\\n\\npostgres\\t999\\t999\\tpostgres\\n'\n",
    );
    let users = scripted.adapter(&[]).instance_users(&web()).expect("users");
    assert_eq!(users, ["immich", "postgres"]);
    let log = scripted.folder.0.join("users.log");
    assert_eq!(fs::read_to_string(log).expect("log"), "web --users\n");
    scripted.write(
        "manage-ct.sh",
        "echo \"'web' does not exist.\" >&2; exit 1\n",
    );
    let error = scripted
        .adapter(&[])
        .instance_users(&web())
        .expect_err("fails");
    assert_eq!(*error.kind(), SystemErrorKind::Exited(Some(1)));
    assert_eq!(
        error.to_string(),
        "scripts list the services of web: exited with 1"
    );
}

#[test]
fn without_a_scripts_folder_nothing_runs() {
    let adapter = BashScripts::new(&Config::from_variables([("HS_SCRIPTS", "")]));
    assert_eq!(adapter.vault_usage(), "");
    assert_eq!(adapter.remote(&["grant"], None), None);
    assert!(adapter.start_job(&job()).is_err());
    let error = adapter
        .emit_event("remote.x", "-", "-", Some("info"), Some("{}"))
        .expect_err("no folder");
    assert_eq!(*error.kind(), SystemErrorKind::NotFound);
    let users = adapter.instance_users(&web()).expect_err("no folder");
    assert_eq!(*users.kind(), SystemErrorKind::NotFound);
    let push = adapter
        .notify("ok", "hs", "x finished")
        .expect_err("no folder");
    assert_eq!(*push.kind(), SystemErrorKind::NotFound);
}

#[test]
fn a_delay_sample_goes_to_state_db_with_its_words() {
    let scripted = Scripted::new("sample");
    let log = scripted.folder.0.join("sample.log");
    // HS_PYTHON is bash here: the build sandbox has no python3, and a script that only logs its words needs none
    scripted.write(
        "state-db.py",
        "printf '%s|' \"$@\" >> \"$(dirname \"$0\")/sample.log\"\n",
    );
    let adapter = scripted.adapter(&[("HS_PYTHON", "bash")]);
    adapter.live_sample("disks", 1500).expect("written");
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "live-sample|disks|1500|"
    );
    for (topic, ms) in [("", 1), ("a b", 1), ("a/b", 1), ("disks", 600_001)] {
        adapter.live_sample(topic, ms).expect_err("refused");
    }
    assert_eq!(
        fs::read_to_string(&log).expect("log"),
        "live-sample|disks|1500|"
    );
}
