use super::*;

fn account() -> Account {
    Account {
        user: "anna".to_owned(),
        home: "/home/anna".to_owned(),
        shell: "/bin/bash".to_owned(),
    }
}

fn programs() -> Programs {
    Programs {
        systemd_run: "/x/sr".to_owned(),
        tmux: Some("/x/tmux".to_owned()),
        incus: "/x/incus".to_owned(),
    }
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

// The expected texts below are what scripts/web_terminal.py prints for the same arguments.

#[test]
fn quoting_is_the_quoting_of_shlex() {
    assert_eq!(quote(""), "''");
    assert_eq!(quote("plain-1.2/x"), "plain-1.2/x");
    assert_eq!(quote("a b"), "'a b'");
    assert_eq!(quote("it's"), "'it'\"'\"'s'");
    assert_eq!(quote("\u{e9}"), "'\u{e9}'");
    assert_eq!(quote("$x;y"), "'$x;y'");
    assert_eq!(join(&words(&["/bin/bash", "-l"])), "/bin/bash -l");
    assert_eq!(join(&words(&["a b", "c"])), "'a b' c");
}

#[test]
fn a_session_name_holds_no_dot_and_no_colon() {
    assert_eq!(session_name("anna.b:c", "web-ct"), "w-anna_b_c-web-ct");
    assert_eq!(
        session_name(&"x".repeat(60), "host"),
        format!("w-{}-host", "x".repeat(40))
    );
}

#[test]
fn the_shell_is_the_login_shell_or_an_incus_exec() {
    assert_eq!(
        shell_argv("host", "/bin/zsh", "/x/incus"),
        words(&["/bin/zsh", "-l"])
    );
    assert_eq!(
        shell_argv("web-ct", "/bin/zsh", "/x/incus"),
        words(&[
            "/x/incus",
            "exec",
            "web-ct",
            "--",
            "sh",
            "-c",
            "if command -v bash >/dev/null 2>&1; then exec bash -l; else exec sh -l; fi"
        ])
    );
}

#[test]
fn the_tmux_script_is_the_script_of_python() {
    let inner = words(&["/bin/bash", "-l"]);
    assert_eq!(
        tmux_attach_script("w-anna-host", &inner, "/x/tmux"),
        "for i in $(seq 30); do /x/tmux -L hs-web show -gv status >/dev/null 2>&1 && break; sleep 0.1; done; exec /x/tmux -L hs-web new-session -A -s w-anna-host '/bin/bash -l' \\; set -g status off \\; set -g mouse on \\; set -g window-size latest \\; set -g set-clipboard on \\; unbind -n MouseDown3Pane \\; unbind -n M-MouseDown3Pane \\; unbind -n MouseDown3Status \\; unbind -n MouseDown3StatusLeft \\; unbind -n MouseDown3StatusRight"
    );
}

#[test]
fn the_command_of_the_host_in_tmux() {
    let name = session_name("anna", "host");
    assert_eq!(name, "w-anna-host");
    assert_eq!(
        build_command(
            "host",
            &account(),
            "hs-web-term-ab12cd34",
            &programs(),
            Some(&name)
        ),
        words(&[
            "/x/sr",
            "--quiet",
            "--pty",
            "--collect",
            "--wait",
            "--send-sighup",
            "--unit",
            "hs-web-term-ab12cd34",
            "-p",
            "User=anna",
            "-p",
            "WorkingDirectory=/home/anna",
            "-E",
            "TERM=xterm-256color",
            "--",
            "sh",
            "-c",
            "for i in $(seq 30); do /x/tmux -L hs-web show -gv status >/dev/null 2>&1 && break; sleep 0.1; done; exec /x/tmux -L hs-web new-session -A -s w-anna-host '/bin/bash -l' \\; set -g status off \\; set -g mouse on \\; set -g window-size latest \\; set -g set-clipboard on \\; unbind -n MouseDown3Pane \\; unbind -n M-MouseDown3Pane \\; unbind -n MouseDown3Status \\; unbind -n MouseDown3StatusLeft \\; unbind -n MouseDown3StatusRight"
        ])
    );
}

#[test]
fn the_command_of_an_instance_without_tmux() {
    assert_eq!(
        build_command(
            "web-ct",
            &account(),
            "hs-web-term-ab12cd34",
            &programs(),
            None
        ),
        words(&[
            "/x/sr",
            "--quiet",
            "--pty",
            "--collect",
            "--wait",
            "--send-sighup",
            "--unit",
            "hs-web-term-ab12cd34",
            "-p",
            "User=anna",
            "-p",
            "WorkingDirectory=/home/anna",
            "-E",
            "TERM=xterm-256color",
            "--",
            "/x/incus",
            "exec",
            "web-ct",
            "--",
            "sh",
            "-c",
            "if command -v bash >/dev/null 2>&1; then exec bash -l; else exec sh -l; fi"
        ])
    );
}

#[test]
fn without_a_tmux_the_name_is_ignored() {
    let programs = Programs {
        tmux: None,
        ..programs()
    };
    assert_eq!(
        build_command(
            "host",
            &account(),
            "hs-web-term-ab12cd34",
            &programs,
            Some("w-anna-host")
        ),
        words(&[
            "/x/sr",
            "--quiet",
            "--pty",
            "--collect",
            "--wait",
            "--send-sighup",
            "--unit",
            "hs-web-term-ab12cd34",
            "-p",
            "User=anna",
            "-p",
            "WorkingDirectory=/home/anna",
            "-E",
            "TERM=xterm-256color",
            "--",
            "/bin/bash",
            "-l"
        ])
    );
    assert_eq!(tmux_server_command(&account(), &programs), None);
}

#[test]
fn an_instance_in_tmux_runs_incus_inside_it() {
    let command = build_command(
        "web-ct",
        &account(),
        "u1",
        &programs(),
        Some("w-anna-web-ct"),
    );
    assert_eq!(
        command,
        words(&[
            "/x/sr",
            "--quiet",
            "--pty",
            "--collect",
            "--wait",
            "--send-sighup",
            "--unit",
            "u1",
            "-p",
            "User=anna",
            "-p",
            "WorkingDirectory=/home/anna",
            "-E",
            "TERM=xterm-256color",
            "--",
            "sh",
            "-c",
            "for i in $(seq 30); do /x/tmux -L hs-web show -gv status >/dev/null 2>&1 && break; sleep 0.1; done; exec /x/tmux -L hs-web new-session -A -s w-anna-web-ct '/x/incus exec web-ct -- sh -c '\"'\"'if command -v bash >/dev/null 2>&1; then exec bash -l; else exec sh -l; fi'\"'\"'' \\; set -g status off \\; set -g mouse on \\; set -g window-size latest \\; set -g set-clipboard on \\; unbind -n MouseDown3Pane \\; unbind -n M-MouseDown3Pane \\; unbind -n MouseDown3Status \\; unbind -n MouseDown3StatusLeft \\; unbind -n MouseDown3StatusRight"
        ])
    );
}

#[test]
fn the_tmux_server_has_a_unit_of_its_own() {
    assert_eq!(
        tmux_server_command(&account(), &programs()),
        Some(words(&[
            "/x/sr",
            "--quiet",
            "--collect",
            "--unit",
            "hs-web-tmux",
            "-p",
            "User=anna",
            "-p",
            "WorkingDirectory=/home/anna",
            "--",
            "/x/tmux",
            "-L",
            "hs-web",
            "-D"
        ]))
    );
}
