//! The unlock: `hs sys unlock stdin` with the passphrase on its input, directly or in the transient unit of `systemd-run --pipe`.

use super::*;
use std::os::unix::fs::PermissionsExt;

fn script(scripted: &Scripted, name: &str, text: &str) -> String {
    let path = scripted.folder.0.join(name);
    fs::write(&path, text).expect("script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
    path.display().to_string()
}

/// An `hs` that tells its words and its input, and exits with the number its input names.
fn fake_hs(scripted: &Scripted) -> String {
    script(
        scripted,
        "fake-hs",
        "#!/bin/sh\nread line\nprintf 'words=%s caller=%s input=%s\\n' \"$*\" \"$HS_CALLER\" \"$line\"\nexit ${line%%:*}\n",
    )
}

#[test]
fn a_direct_unlock_runs_hs_sys_unlock_stdin_with_the_passphrase_on_its_input() {
    let scripted = Scripted::new("unlock-direct");
    let hs = fake_hs(&scripted);
    let adapter = scripted.adapter(&[("HS_WEB_HS", hs.as_str()), ("HS_WEB_UNLOCK_IN_UNIT", "0")]);
    let (code, output) = adapter.unlock(&Secret::new("0:pass phrase\n".to_owned()));
    assert_eq!(code, 0);
    assert_eq!(
        output,
        "words=sys unlock stdin caller=web input=0:pass phrase\n"
    );
    let (failed, _) = adapter.unlock(&Secret::new("3:x\n".to_owned()));
    assert_eq!(failed, 3, "the exit code of the script");
}

#[test]
fn in_a_unit_the_script_is_run_by_systemd_run_with_the_environment_it_needs() {
    let scripted = Scripted::new("unlock-unit");
    let hs = fake_hs(&scripted);
    // a systemd-run that tells its arguments up to `--` and runs the rest, with the input passed on
    let runner = script(
        &scripted,
        "fake-systemd-run",
        "#!/bin/sh\nopts=\nwhile [ \"$1\" != -- ]; do opts=\"$opts $1\"; shift; done\nshift\nprintf 'opts=%s\\n' \"$opts\"\nHS_CALLER=web exec \"$@\"\n",
    );
    let adapter = scripted.adapter(&[
        ("HS_WEB_HS", hs.as_str()),
        ("HS_SYSTEMD_RUN", runner.as_str()),
    ]);
    let (code, output) = adapter.unlock(&Secret::new("0:secret\n".to_owned()));
    assert_eq!(code, 0);
    let path = std::env::var("PATH").expect("PATH");
    let mut lines = output.lines();
    let expected = format!(
        "opts= --quiet --pipe --collect --wait --setenv=HS_CALLER=web --setenv=PATH={path}"
    );
    assert_eq!(lines.next(), Some(expected.as_str()));
    assert_eq!(
        lines.next(),
        Some("words=sys unlock stdin caller=web input=0:secret")
    );
}

#[test]
fn what_cannot_run_is_127() {
    let scripted = Scripted::new("unlock-missing");
    let none = scripted.adapter(&[("HS_WEB_HS", "/no/such/hs"), ("HS_WEB_UNLOCK_IN_UNIT", "0")]);
    assert_eq!(
        none.unlock(&Secret::new("x\n".to_owned())),
        (127, String::new())
    );
    let hs = fake_hs(&scripted);
    let no_runner = scripted.adapter(&[
        ("HS_WEB_HS", hs.as_str()),
        ("HS_SYSTEMD_RUN", "/no/such/runner"),
    ]);
    assert_eq!(
        no_runner.unlock(&Secret::new("0:x\n".to_owned())),
        (127, String::new())
    );
}
