use super::*;
use crate::backup_read::listing::FILE_LIMIT;
use crate::system::ProbeAnswer;
use crate::system::fake::{FakeKernel, FakeScripts, FakeStorageProbe, FakeSystemd};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        let number = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("hobnix-bs-test-{}-{number}", std::process::id()));
        let _removed = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }

    fn settings(&self, pass_state: PassState) -> StateSettings {
        StateSettings {
            state_dir: self.0.clone(),
            pass_state,
            device: PathBuf::from("/dev/backup"),
            mount: PathBuf::from("/mnt/backup"),
            browse: PathBuf::from("/mnt/browse"),
            no_mount: false,
        }
    }

    fn write(&self, file: &str, bytes: &[u8]) {
        fs::write(self.0.join(file), bytes).unwrap();
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _removed = fs::remove_dir_all(&self.0);
    }
}

fn good(text: &str) -> ProbeAnswer {
    ProbeAnswer {
        text: text.to_string(),
        is_good: true,
    }
}

fn host(devices: &[&str], probe: FakeStorageProbe) -> Host {
    let kernel = FakeKernel {
        block_devices: devices.iter().map(PathBuf::from).collect(),
        ..FakeKernel::default()
    };
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(kernel),
        Box::new(FakeScripts::default()),
    )
    .with_storage_probe(Box::new(probe))
}

fn probe_with(answers: &[(Tool, &[&str], &str)]) -> FakeStorageProbe {
    let mut probe = FakeStorageProbe::default();
    for (tool, args, text) in answers {
        probe.installed.insert(*tool);
        probe
            .answers
            .insert(FakeStorageProbe::key(*tool, args), good(text));
    }
    probe
}

#[test]
fn the_last_value_wins() {
    let content = "status=a\nstatus_x=1\nstatus=b\nlast=1\nlast=";
    assert_eq!(last_value(content, "status"), "b");
    assert_eq!(last_value(content, "last"), "");
    assert_eq!(last_value("status_x=1\nk=v", "status"), "");
    assert_eq!(last_value("k=v", "k"), "v");
    assert_eq!(last_value("k=v", "missing"), "");
}

#[test]
fn the_password_is_masked_as_sed_does() {
    let cases = [
        (
            "rest:https://bob:hunter2@nas.example:8000/repo",
            "rest:https://bob:***@nas.example:8000/repo",
        ),
        ("s3:https://a:b:c@h/", "s3:https://a:b:***@h/"),
        ("rest:https://u:@h/x", "rest:https://u:***@h/x"),
        ("rest:http://host/a:b@c", "rest:http://host/a:b@c"),
        ("x://a:b@c://d:e@f", "x://a:***@c://d:e@f"),
        ("rest:https://u:p@w@h/", "rest:https://u:***@w@h/"),
        ("sftp:me@nas:/backup", "sftp:me@nas:/backup"),
        (
            "rest:https://u:p@h/\nrest:https://v:q@h/",
            "rest:https://u:***@h/\nrest:https://v:***@h/",
        ),
        ("rest:https://u:p@h/\n\n", "rest:https://u:***@h/"),
    ];
    for (input, expected) in cases {
        assert_eq!(masked(input).unwrap(), expected, "{input}");
    }
}

#[test]
fn nothing_configured_gives_the_known_lines() {
    let tmp = Tmp::new();
    let lines = state_lines(
        &host(&[], FakeStorageProbe::default()),
        &tmp.settings(PassState::Missing),
    )
    .unwrap();
    let expected = "configured\tno|last_ok\t|last_try\t|status\tempty|used_pct\t|snapshots\t|repo_size\t|disk\tabsent|browse\toff|offsite\t|offsite_ok\t|last_drill\t|drill_ok\t|drill_ct_ok\t|drill_ct_name\t|next\t|used_bytes\t|size_bytes\t|drill_ct_partial\t";
    assert_eq!(lines.join("|"), expected);
}

#[test]
fn the_vault_line_is_only_there_when_locked() {
    let tmp = Tmp::new();
    let plain = host(&[], FakeStorageProbe::default());
    let locked = state_lines(&plain, &tmp.settings(PassState::Locked)).unwrap();
    assert_eq!(locked.len(), 20);
    assert_eq!(locked.first().map(String::as_str), Some("configured\tyes"));
    assert_eq!(locked.get(1).map(String::as_str), Some("vault\tclosed"));
    let open = state_lines(&plain, &tmp.settings(PassState::Ok)).unwrap();
    assert_eq!(open.len(), 19);
    assert!(open.iter().all(|line| !line.starts_with("vault")));
}

#[test]
fn the_disk_is_present_by_flag_device_or_mount() {
    let tmp = Tmp::new();
    let mut settings = tmp.settings(PassState::Ok);
    let none = host(&[], FakeStorageProbe::default());
    assert!(!disk_present(&none, &settings).unwrap());
    assert!(
        disk_present(
            &host(&["/dev/backup"], FakeStorageProbe::default()),
            &settings
        )
        .unwrap()
    );
    let mounted = host(
        &[],
        probe_with(&[(Tool::Mountpoint, &["-q", "/mnt/backup"], "")]),
    );
    assert!(disk_present(&mounted, &settings).unwrap());
    settings.no_mount = true;
    assert!(disk_present(&none, &settings).unwrap());
}

#[test]
fn browse_is_on_when_it_is_a_mount_point() {
    let tmp = Tmp::new();
    let probe = probe_with(&[(Tool::Mountpoint, &["-q", "/mnt/browse"], "")]);
    let lines = state_lines(&host(&[], probe), &tmp.settings(PassState::Ok)).unwrap();
    assert!(lines.contains(&"browse\ton".to_string()));
}

#[test]
fn the_next_run_is_the_epoch_of_the_timer_value() {
    let show = ["show", TIMER, "-p", "NextElapseUSecRealtime", "--value"];
    let date = ["-d", "Mon 2026-12-21 04:00:00 UTC", "+%s"];
    let full = probe_with(&[
        (Tool::Systemctl, &show, "Mon 2026-12-21 04:00:00 UTC\n"),
        (Tool::Date, &date, "1797825600\n"),
    ]);
    assert_eq!(next_run(&host(&[], full)).unwrap(), "1797825600");
    let empty = probe_with(&[(Tool::Systemctl, &show, "\n")]);
    assert_eq!(next_run(&host(&[], empty)).unwrap(), "");
    assert_eq!(
        next_run(&host(&[], FakeStorageProbe::default())).unwrap(),
        ""
    );
}

#[test]
fn a_file_that_is_not_plain_text_is_an_error() {
    let tmp = Tmp::new();
    let plain = host(&[], FakeStorageProbe::default());
    let settings = tmp.settings(PassState::Ok);
    tmp.write(RESULT_FILE, b"a\0b");
    assert!(state_lines(&plain, &settings).is_err());
    tmp.write(RESULT_FILE, &[0xff]);
    assert!(state_lines(&plain, &settings).is_err());
    tmp.write(
        RESULT_FILE,
        &vec![b'a'; usize::try_from(FILE_LIMIT).unwrap() + 1],
    );
    assert!(state_lines(&plain, &settings).is_err());
    tmp.write(RESULT_FILE, b"status=ok\n");
    tmp.write(OFFSITE_FILE, &[0xff]);
    assert!(state_lines(&plain, &settings).is_err());
}

#[test]
fn a_pass_state_word_is_parsed() {
    assert_eq!(PassState::parse("locked").unwrap(), PassState::Locked);
    assert!(PassState::parse("maybe").is_err());
}
