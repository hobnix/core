//! Adapter of the strangler: the only crate that writes to the terminal.

use hobnix_core::log::{self, Level};
use hobnix_core::system::Config;
use hobnix_core::system::socket::{self, PokeWord};
use hobnix_core::{EXIT_OK, Error};
use std::process::ExitCode;

mod admin;
mod apps;
mod backup_config;
mod backup_drill;
mod backup_init;
mod backup_prune;
mod backup_read;
mod backup_restore;
mod backup_restore_ct;
mod backup_verify;
mod backup_volumes;
mod changes;
mod complete;
mod config;
mod ct;
mod dc;
mod docker;
mod docker_registry;
mod event_notify;
mod events;
mod expiry;
mod forecast;
mod front;
mod hardware;
mod health;
mod help;
mod history;
mod iso;
mod job;
mod jobs;
mod live;
mod logs;
mod net;
mod notify;
mod output;
mod overview;
mod packaged;
mod packages;
mod pair;
mod parts;
mod pkg;
mod pools;
mod preset;
mod rebuild;
mod recipes;
mod registry;
mod release;
mod resolve;
mod secrets;
mod setup;
mod ssh_key;
mod state;
mod state_put;
mod system;
mod token;
mod token_store;
mod ui;
mod ups;
mod users;

/// `hobnix --version`: one line.
fn print_version() -> u8 {
    let written = output::line(format_args!("hobnix {}", hobnix_core::version()));
    output::exit_with(written, EXIT_OK)
}

fn run(args: &[String], config: &Config) -> hobnix_core::Result<u8> {
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        None | Some("--version") => Ok(print_version()),
        Some("backup-volumes") => backup_volumes::run_command(rest),
        Some(name) if name.starts_with("backup-") => run_backup(name, rest, config),
        Some("changes") => changes::run(rest, config),
        Some("complete") => complete::run(rest, config),
        Some("config") => config::run(rest, config),
        Some("ct") => ct::run(rest, config),
        Some("apps") => apps::run(rest, config),
        Some("recipes") => recipes::run(rest, config),
        Some("admin") => admin::run(rest, config),
        Some("dc") => dc::run(rest, config),
        Some("docker") => docker::run(rest, config),
        Some("docker-registry") => docker_registry::run(rest, config),
        Some("event-emit") => events::run(rest),
        Some("event-notify") => Ok(event_notify::run(rest, config)),
        Some("expiry") => expiry::run(rest, config),
        Some("front") => front::run(rest, config),
        Some("hardware") => hardware::run(rest, config),
        Some("preset") => preset::run(rest, config),
        Some("iso") => iso::run(rest, config),
        Some("health") => health::run(rest, config),
        Some("ops") => packaged::run(rest, config),
        Some("overview") => overview::run(rest, config),
        Some("state") => state::run(rest, config),
        Some("forecast") => forecast::run(rest),
        Some("state-put") => state_put::run(rest),
        Some("live") => live::run(config, rest),
        Some("help") => help::run(rest, config),
        Some("history") => history::run(rest, config),
        Some("job") => job::run(rest, config),
        Some("job-record") => jobs::run(rest, config),
        Some("job-records") => jobs::records(rest),
        Some("logs") => logs::run(rest, config),
        Some("notify") => notify::run(rest, config),
        Some("secrets") => secrets::run(rest, config),
        Some("setup") => setup::run(rest, config),
        Some("ssh-key") => ssh_key::run(rest, config),
        Some("remote-codes") => pair::codes(rest, config),
        Some("remote-claim") => pair::claim(rest, config),
        Some("remote-accept") => pair::accept(rest, config),
        Some("rebuild") => rebuild::run(rest, config),
        Some("release") => release::run(rest, config),
        Some("registry") => registry::run(rest, config),
        Some("pair") => pair::run(rest, config),
        Some("parts") => parts::run(rest, config),
        Some("pkg") => pkg::run(rest, config),
        Some("pools") => pools::run(rest, config),
        Some("poke") => poke(rest, config),
        Some("system") => system::run(rest, config),
        Some("ups") => ups::run(rest, config),
        Some("token") => token::run(rest, config),
        Some("token-store") => token_store::run(rest, config),
        Some("users") => users::run(rest, config),
        Some(other) => run_network(other, rest, config),
    }
}

/// The network subcommands; the last stop of [`run`], so a name outside the list is an unknown subcommand.
fn run_network(name: &str, rest: &[String], config: &Config) -> hobnix_core::Result<u8> {
    match Some(name) {
        Some("dns") => net::run("dns", rest, config),
        Some("ports") => net::run("ports", rest, config),
        Some("net-nics") => net::run("net-nics", rest, config),
        Some("net-check") => net::run("net-check", rest, config),
        Some("netmap-counters") => net::run("netmap-counters", rest, config),
        Some("unifi") => net::run("unifi", rest, config),
        Some("gateway") => net::run("gateway", rest, config),
        Some("netmap") => net::run("netmap", rest, config),
        Some("services") => net::run("services", rest, config),
        _ => Err(Error::refused(format!("unknown subcommand: {name}"))),
    }
}

/// The `backup-*` subcommands; a name outside the list is an unknown subcommand like any other.
fn run_backup(name: &str, rest: &[String], config: &Config) -> hobnix_core::Result<u8> {
    match name {
        "backup-config" => backup_config::run(rest, config),
        "backup-drill" => backup_drill::run(rest, config),
        "backup-init" => backup_init::run(rest, config),
        "backup-prune" => backup_prune::run(rest, config),
        "backup-verify" => backup_verify::run(rest, config),
        "backup-read" => backup_read::run(rest, config),
        "backup-restore" => backup_restore::run(rest, config),
        "backup-restore-ct" => backup_restore_ct::run(rest, config),
        other => Err(Error::refused(format!("unknown subcommand: {other}"))),
    }
}

/// `hobnix poke <word>` (hidden, not an `hs` command): one poke to `hobnixd` for lib/job.sh (ADR 0041). Best effort: a daemon that
/// is not there is no error; only a word outside the list is refused.
fn poke(args: &[String], config: &Config) -> hobnix_core::Result<u8> {
    let [word] = args else {
        return Err(Error::refused("usage: hobnix poke jobs|topics"));
    };
    let word = PokeWord::parse(word.as_bytes())
        .ok_or_else(|| Error::refused(format!("unknown poke word: {word}")))?;
    socket::poke_daemon(&config.daemon_socket(), word);
    Ok(EXIT_OK)
}

fn main() -> ExitCode {
    let config = Config::from_env();
    if log::enabled(Level::Debug, config.log_level()) {
        let line = log::format(
            Level::Debug,
            "start",
            &[("version", hobnix_core::version())],
        );
        // the command does not run when its first line is already lost
        if output::error_line(line).is_err() {
            return ExitCode::from(output::EXIT_OUTPUT_LOST);
        }
    }
    let args: hobnix_core::Result<Vec<String>> = std::env::args_os()
        .skip(1)
        .map(|argument| {
            argument
                .to_str()
                .map(str::to_string)
                .ok_or_else(|| Error::refused("argument is not valid UTF-8"))
        })
        .collect();
    match args.and_then(|arguments| run(&arguments, &config)) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            let written = output::error_line(format_args!("hobnix: {error}"));
            ExitCode::from(output::exit_with(written, error.exit_code()))
        }
    }
}
