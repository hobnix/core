use super::*;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

fn tool() -> ShellTool {
    ShellTool {
        search_path: std::env::var_os("PATH").expect("PATH"),
        programs: None,
        systemctl: None,
    }
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

/// A program that echoes what it reads, on one end of a socket; the other end is ours.
fn echo() -> (Box<dyn Shell>, UnixStream) {
    let (ours, theirs) = UnixStream::pair().expect("pair");
    let shell = tool()
        .start_shell(
            &words(&["/bin/sh", "-c", "exec cat"]),
            OwnedFd::from(theirs),
        )
        .expect("start");
    (shell, ours)
}

#[test]
fn a_shell_reads_and_writes_the_terminal_it_was_given() {
    let (shell, mut ours) = echo();
    ours.write_all(b"hello\n").unwrap();
    let mut seen = [0_u8; 6];
    ours.read_exact(&mut seen).unwrap();
    assert_eq!(&seen, b"hello\n");
    shell.close(Duration::from_secs(2));
}

#[test]
fn closing_hangs_the_shell_up_and_collects_it() {
    let (mut shell, ours) = echo();
    assert!(!shell.has_ended());
    shell.signal(ShellSignal::WindowChange).expect("winch");
    assert!(
        !shell.has_ended(),
        "a window change does not end a program that ignores it"
    );
    shell.close(Duration::from_secs(5));
    let mut rest = Vec::new();
    // the other end of the socket is closed: nothing of the shell is left
    (&ours).read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty());
}

#[test]
fn a_shell_that_ignores_the_hang_up_is_killed_with_what_it_started() {
    let (ours, theirs) = UnixStream::pair().expect("pair");
    let shell = tool()
        .start_shell(
            &words(&["/bin/sh", "-c", "trap '' HUP; sleep 30 & wait"]),
            OwnedFd::from(theirs),
        )
        .expect("start");
    let started = Instant::now();
    shell.close(Duration::from_millis(300));
    let mut rest = Vec::new();
    (&ours).read_to_end(&mut rest).unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the sleep of the shell went with it: the socket closed"
    );
}

#[test]
fn a_program_that_is_not_there_is_not_started() {
    let (_ours, theirs) = UnixStream::pair().expect("pair");
    let error = tool()
        .start_shell(&words(&["/no/such/program"]), OwnedFd::from(theirs))
        .expect_err("not started");
    assert!(error.to_string().contains("/no/such/program"), "{error}");
    let (_empty_ours, empty_theirs) = UnixStream::pair().expect("pair");
    assert!(
        tool()
            .start_shell(&[], OwnedFd::from(empty_theirs))
            .is_err()
    );
}
#[test]
fn a_quiet_command_runs_to_its_end_or_to_its_limit() {
    let marker = std::env::temp_dir().join(format!("hobnix-shells-{}", std::process::id()));
    let _gone = std::fs::remove_file(&marker);
    tool().run_quietly(
        &words(&["/bin/sh", "-c", &format!("touch {}", marker.display())]),
        Duration::from_secs(5),
    );
    assert!(marker.exists());
    std::fs::remove_file(&marker).unwrap();
    let started = Instant::now();
    tool().run_quietly(
        &words(&["/bin/sh", "-c", "sleep 30"]),
        Duration::from_millis(200),
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    tool().run_quietly(&[], Duration::from_millis(10));
    tool().run_quietly(&words(&["/no/such/program"]), Duration::from_millis(10));
}

#[test]
fn stopping_a_unit_without_systemctl_does_nothing() {
    tool().stop_unit("hs-web-term-ab12cd34");
}

#[test]
fn the_programs_are_found_once_and_tmux_may_be_missing() {
    let config = Config::from_variables([("PATH", "/nonexistent")]);
    assert_eq!(ShellTool::new(&config).programs(), None);
    let tool = ShellTool::new(&Config::from_env());
    if let Some(programs) = tool.programs() {
        assert!(programs.systemd_run.ends_with("systemd-run"));
        assert!(!programs.incus.is_empty());
    }
}
