//! The command line of the browser terminal (#1432 step 5b, `build_command` and its helpers of `scripts/web_terminal.py`). Pure text: where
//! the programs are, and starting them, is the system seam. The shell runs as the local account in a transient unit of `systemd-run`, as
//! an SSH login would; inside a tmux session of its own server, one per web user and target, so that closing the page only ends the tmux
//! client and the next terminal for that target attaches to the same shell.

/// The socket name of the tmux server of the web terminals (`tmux -L`).
pub const TMUX_SOCKET: &str = "hs-web";
/// The unit that holds the tmux server, so that a session outlives the unit of its client.
pub const TMUX_UNIT: &str = "hs-web-tmux";
/// What runs in an instance: bash when it has one, else sh.
const INSTANCE_SHELL: &str =
    "if command -v bash >/dev/null 2>&1; then exec bash -l; else exec sh -l; fi";

/// The programs the command line names, as paths or names to find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Programs {
    /// `systemd-run`.
    pub systemd_run: String,
    /// `tmux`; None when the system has none (the shell then ends with the connection).
    pub tmux: Option<String>,
    /// `incus`.
    pub incus: String,
}

/// The account the shell runs as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// The login name.
    pub user: String,
    /// Its home folder, where the shell starts.
    pub home: String,
    /// Its login shell.
    pub shell: String,
}

/// Python's `shlex.quote`.
pub fn quote(text: &str) -> String {
    let safe = |character: char| {
        character.is_ascii_alphanumeric()
            || matches!(
                character,
                '_' | '@' | '%' | '+' | '=' | ':' | ',' | '.' | '/' | '-'
            )
    };
    if text.is_empty() {
        "''".to_owned()
    } else if text.chars().all(safe) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\"'\"'"))
    }
}

/// Python's `shlex.join`.
pub fn join(words: &[String]) -> String {
    words
        .iter()
        .map(|word| quote(word))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The tmux session of one web user and target (a tmux name may not hold `.` or `:`).
pub fn session_name(user: &str, target: &str) -> String {
    let cleaned: String = user
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' || character == '-' {
                character
            } else {
                '_'
            }
        })
        .take(40)
        .collect();
    format!("w-{cleaned}-{target}")
}

/// What runs in the terminal: the login shell of the account on the host, `incus exec` in an instance.
pub fn shell_argv(target: &str, shell: &str, incus: &str) -> Vec<String> {
    if target == "host" {
        vec![shell.to_owned(), "-l".to_owned()]
    } else {
        ["exec", target, "--", "sh", "-c", INSTANCE_SHELL]
            .into_iter()
            .map(str::to_owned)
            .fold(vec![incus.to_owned()], |mut words, word| {
                words.push(word);
                words
            })
    }
}

/// The options of the tmux session, each after a `\;` (tmux owns the mouse: no right-click menus, and a selection goes to the browser as
/// an OSC 52 clipboard sequence).
const TMUX_OPTIONS: &[&str] = &[
    r"set -g status off",
    r"set -g mouse on",
    r"set -g window-size latest",
    r"set -g set-clipboard on",
    r"unbind -n MouseDown3Pane",
    r"unbind -n M-MouseDown3Pane",
    r"unbind -n MouseDown3Status",
    r"unbind -n MouseDown3StatusLeft",
    r"unbind -n MouseDown3StatusRight",
];

/// The `sh -c` text that waits (up to 3 s) for the tmux server unit, then attaches to the session or creates it running `inner`.
pub fn tmux_attach_script(name: &str, inner: &[String], tmux: &str) -> String {
    let tmux = quote(tmux);
    let options = TMUX_OPTIONS.iter().fold(String::new(), |mut text, option| {
        text.push_str(r" \; ");
        text.push_str(option);
        text
    });
    format!(
        "for i in $(seq 30); do {tmux} -L {socket} show -gv status >/dev/null 2>&1 && break; sleep 0.1; done; exec {tmux} -L {socket} new-session -A -s {name} {inner}{options}",
        socket = TMUX_SOCKET,
        name = quote(name),
        inner = quote(&join(inner)),
    )
}

/// The argv of the terminal: `systemd-run --pty` as `account` in the unit `unit`. With `name` (and a tmux) the shell runs in the tmux
/// session of that name and the unit holds only the tmux client.
pub fn build_command(
    target: &str,
    account: &Account,
    unit: &str,
    programs: &Programs,
    name: Option<&str>,
) -> Vec<String> {
    let mut inner = shell_argv(target, &account.shell, &programs.incus);
    if let (Some(name), Some(tmux)) = (name, programs.tmux.as_deref()) {
        inner = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            tmux_attach_script(name, &inner, tmux),
        ];
    }
    let mut words: Vec<String> = [
        programs.systemd_run.as_str(),
        "--quiet",
        "--pty",
        "--collect",
        "--wait",
        "--send-sighup",
        "--unit",
        unit,
        "-p",
        &format!("User={}", account.user),
        "-p",
        &format!("WorkingDirectory={}", account.home),
        "-E",
        "TERM=xterm-256color",
        "--",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    words.extend(inner);
    words
}

/// The argv that starts the tmux server in a unit of its own; it fails quietly when one runs already.
pub fn tmux_server_command(account: &Account, programs: &Programs) -> Option<Vec<String>> {
    let tmux = programs.tmux.as_deref()?;
    Some(
        [
            programs.systemd_run.as_str(),
            "--quiet",
            "--collect",
            "--unit",
            TMUX_UNIT,
            "-p",
            &format!("User={}", account.user),
            "-p",
            &format!("WorkingDirectory={}", account.home),
            "--",
            tmux,
            "-L",
            TMUX_SOCKET,
            "-D",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    )
}

#[cfg(test)]
mod tests;
