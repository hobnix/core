//! The open terminal (#1432 step 5c, `TerminalSession` of `scripts/web_terminal.py` and `_terminal_ws` of `scripts/web-serve.py`): the daemon
//! redeems the ticket, makes the pty, starts the shell through `Host::shells()`, and relays bytes as lines until the shell ends, the page
//! leaves, the terminal is idle or too old, or the session is gone. The WebSocket itself is the web role's. Nothing here writes what is
//! typed or printed to a log: the journal gets who, which target and why it ended.

use super::pty::{self, Master};
use super::{Open, Tickets};
use crate::journal::Journal;
use crate::web_socket::auth::Signin;
use crate::web_socket::page::now_seconds;
use hobnix_core::api::socket::{
    Credential, TerminalInput, TerminalLine, TerminalOpenRequest, TerminalOpened,
};
use hobnix_core::auth::{hex, session_hash};
use hobnix_core::log::Level;
use hobnix_core::pair::{b64, unb64};
use hobnix_core::system::{Host, Shell, ShellSignal};
use hobnix_core::terminal::{Account, build_command, session_name, tmux_server_command};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

/// Columns and rows a page may ask for (`COLS`, `ROWS`).
const COLUMNS: std::ops::RangeInclusive<i64> = 1..=500;
const ROWS: std::ops::RangeInclusive<i64> = 1..=200;
/// What the shell prints is read this much at a time.
const CHUNK: usize = 16 << 10;
/// How long the tmux server unit may take to start.
const TMUX_START: Duration = Duration::from_secs(15);

/// The times of the loop.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// How long the loop waits for an event before it looks at the clock.
    pub tick: Duration,
    /// How often the session is looked at (`HS_WEB_TERM_CHECK`, 3 s).
    pub check: Duration,
    /// How long a closing shell may take to hang up before it is killed.
    pub close_wait: Duration,
}

impl Timing {
    /// The times of a server.
    pub const SERVER: Timing = Timing {
        tick: Duration::from_millis(500),
        check: Duration::from_secs(3),
        close_wait: Duration::from_secs(3),
    };
}

/// What reaches the loop.
#[derive(Debug)]
pub enum Event {
    /// What the shell printed.
    Output(Vec<u8>),
    /// The shell closed its terminal.
    ShellEnded,
    /// A line of the web role.
    Input(TerminalInput),
    /// The web role closed the connection.
    ClientGone,
}

/// An open terminal that has not run yet.
#[derive(Debug)]
pub struct Opened {
    master: Master,
    shell: Box<dyn Shell>,
    place: Open,
    unit: String,
    user: String,
    target: String,
    token: String,
    client: String,
    events: Receiver<Event>,
    sender: Sender<Event>,
}

impl Opened {
    /// Where lines of the web role go into the loop.
    pub fn sender(&self) -> Sender<Event> {
        self.sender.clone()
    }
}

/// What opening a terminal needs.
#[derive(Debug)]
pub struct Relay {
    tickets: Arc<Tickets>,
    host: Host,
    passwd: PathBuf,
    journal: Journal,
    timing: Timing,
}

/// The account `name` of an account list: its home folder and login shell.
fn account_of(passwd: &Path, name: &str) -> Option<Account> {
    let text = std::fs::read_to_string(passwd).ok()?;
    text.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next()? == name).then_some(())?;
        let home = fields.nth(4)?.to_owned();
        let shell = fields.next()?.to_owned();
        Some(Account {
            user: name.to_owned(),
            home,
            shell,
        })
    })
}

impl Relay {
    /// A relay that redeems the tickets of `tickets` and starts shells through `host`.
    pub fn new(
        tickets: Arc<Tickets>,
        host: Host,
        passwd: PathBuf,
        journal: Journal,
        timing: Timing,
    ) -> Relay {
        Relay {
            tickets,
            host,
            passwd,
            journal,
            timing,
        }
    }

    /// The gates of `_terminal_ws` after the handshake, then the shell on a pty. The ticket is used up whatever happens next.
    ///
    /// # Errors
    /// The [`TerminalOpened`] to answer with instead of `Open`.
    pub fn open(
        &self,
        signin: &Signin,
        request: &TerminalOpenRequest,
        now: u64,
    ) -> Result<Opened, TerminalOpened> {
        if !signin.terminal_on() {
            return Err(TerminalOpened::Off);
        }
        let Credential::Cookie { token, .. } = &request.credential else {
            return Err(TerminalOpened::Ticket);
        };
        let principal = signin
            .authenticate(&request.credential, &request.client, false)
            .map_err(|_refusal| TerminalOpened::Ticket)?;
        let session = session_hash(token.expose());
        let target = self
            .tickets
            .redeem(&request.ticket, &session, now)
            .ok_or(TerminalOpened::Ticket)?;
        if target != "host" && signin.storage_locked() {
            return Err(TerminalOpened::Locked);
        }
        let place = self
            .tickets
            .acquire(&session)
            .ok_or(TerminalOpened::TooMany)?;
        let name = session_name(&principal.user, &target);
        let started = self.start(signin.local_user(), &target, &name);
        let (master, shell, unit) = started.ok_or(TerminalOpened::Failed)?;
        let (sender, events) = channel();
        self.journal.write(
            Level::Info,
            "terminal_open",
            &[
                ("user", &principal.user),
                ("target", &target),
                ("client", &request.client),
            ],
        );
        Ok(Opened {
            master,
            shell,
            place,
            unit,
            user: principal.user,
            target,
            token: token.expose().to_owned(),
            client: request.client.clone(),
            events,
            sender,
        })
    }

    /// The pty and the shell on it, and the name of the unit it runs in.
    fn start(
        &self,
        user: &str,
        target: &str,
        name: &str,
    ) -> Option<(Master, Box<dyn Shell>, String)> {
        let shells = self.host.shells();
        let programs = shells.programs()?;
        let account = account_of(&self.passwd, user)?;
        let mut random = [0_u8; 4];
        self.host.kernel().fill_random(&mut random).ok()?;
        let unit = format!("hs-web-term-{}", hex(&random));
        let tmux_name = programs.tmux.is_some().then_some(name);
        if tmux_name.is_some()
            && let Some(server) = tmux_server_command(&account, &programs)
        {
            shells.run_quietly(&server, TMUX_START);
        }
        let argv = build_command(target, &account, &unit, &programs, tmux_name);
        let (master, slave) = pty::open().ok()?;
        let shell = shells.start_shell(&argv, slave).ok()?;
        Some((master, shell, unit))
    }

    /// Relays until the terminal ends; gives why. Always closes the shell, stops its unit and gives the place back.
    pub fn run(
        &self,
        opened: Opened,
        signin: &Signin,
        write: impl FnMut(&TerminalLine) -> io::Result<()>,
    ) -> &'static str {
        let mut live = opened;
        if let Ok(reader) = live.master.try_clone() {
            let sender = live.sender.clone();
            std::thread::spawn(move || read_shell(reader, &sender));
        } else if live.sender.send(Event::ShellEnded).is_err() {
            // nobody listens any more
        }
        let why = self.relay(&mut live, signin, write);
        let Opened {
            master,
            shell,
            place,
            unit,
            user,
            target,
            client,
            ..
        } = live;
        drop(master);
        shell.close(self.timing.close_wait);
        self.host.shells().stop_unit(&unit);
        drop(place);
        self.journal.write(
            Level::Info,
            "terminal_close",
            &[
                ("user", &user),
                ("target", &target),
                ("client", &client),
                ("why", why),
            ],
        );
        why
    }

    fn relay(
        &self,
        live: &mut Opened,
        signin: &Signin,
        mut write: impl FnMut(&TerminalLine) -> io::Result<()>,
    ) -> &'static str {
        let (idle, lifetime) = signin.terminal_times();
        let (started, mut last_check) = (Instant::now(), Instant::now());
        let mut last_input = started;
        loop {
            if last_input.elapsed() > idle {
                return finish(&mut write, 4001, "idle", "idle");
            }
            if started.elapsed() > lifetime {
                return finish(&mut write, 4002, "time limit", "time limit");
            }
            if last_check.elapsed() >= self.timing.check {
                last_check = Instant::now();
                let locked = live.target != "host" && signin.storage_locked();
                if locked || !signin.session_alive(&live.token, now_seconds()) {
                    return finish(&mut write, 4003, "session ended", "session ended");
                }
            }
            match live.events.recv_timeout(self.timing.tick) {
                Ok(Event::Output(bytes)) => {
                    let output = TerminalLine::Output { data: b64(&bytes) };
                    if write(&output).is_err() {
                        return "client left";
                    }
                }
                Ok(Event::ShellEnded) => {
                    return finish(&mut write, 1000, "shell ended", "shell ended");
                }
                Ok(Event::Input(TerminalInput::Input { data })) => {
                    last_input = Instant::now();
                    let typed = unb64(&data).unwrap_or_default();
                    if live.master.write_all(&typed).is_err() {
                        return finish(&mut write, 1000, "shell ended", "shell ended");
                    }
                }
                Ok(Event::Input(TerminalInput::Resize { columns, rows })) => {
                    resize(live, columns, rows);
                }
                Ok(Event::ClientGone) | Err(RecvTimeoutError::Disconnected) => return "client left",
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

/// Tells the page why the terminal ends; gives `why`.
fn finish(
    write: &mut impl FnMut(&TerminalLine) -> io::Result<()>,
    code: u16,
    reason: &str,
    why: &'static str,
) -> &'static str {
    let line = TerminalLine::End {
        code,
        reason: reason.to_owned(),
    };
    if write(&line).is_err() {
        // the page is gone already
    }
    why
}

/// A new size, when it is inside the bounds: the pty learns it and the shell is told with `SIGWINCH`.
fn resize(live: &mut Opened, columns: i64, rows: i64) {
    if let (true, true, Ok(columns), Ok(rows)) = (
        COLUMNS.contains(&columns),
        ROWS.contains(&rows),
        u16::try_from(columns),
        u16::try_from(rows),
    ) && live.master.resize(columns, rows).is_ok()
        && live.shell.signal(ShellSignal::WindowChange).is_err()
    {
        // a shell that cannot be told still has the new size on its terminal
    }
}

/// Reads what the shell prints until it closes its terminal.
fn read_shell(mut master: Master, sender: &Sender<Event>) {
    let mut chunk = vec![0_u8; CHUNK];
    loop {
        match master.read(&mut chunk) {
            Ok(count) if count > 0 => {
                let bytes = chunk.get(..count).unwrap_or_default().to_vec();
                if sender.send(Event::Output(bytes)).is_err() {
                    return;
                }
            }
            // the end of the file, or EIO once the last holder of the slave is gone
            Ok(_) | Err(_) => {
                if sender.send(Event::ShellEnded).is_err() {
                    // the loop is over
                }
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
