//! `hobnix backup-volumes list|run|set`: words in, hobnix-core's volume backup, tab separated lines out.
//!
//! The lines are the contract with scripts/backup-volumes.sh and the row `hs sys backup volumes`: every field non-empty, `-` for none.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_volumes::{
    self, Entry, Event, RealHost, ResticTarget, Settings, Summary, VolumeHost,
};
use hobnix_core::system::Config;
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: hobnix backup-volumes list | run --repo <path> --password-file <path> --host <name> | set <pool>/<volume> on|off";

fn refused() -> Error {
    Error::refused(USAGE.to_string())
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn settings() -> Settings {
    Settings {
        state_dir: PathBuf::from(env_or("HS_STATE_DIR", "/var/lib/hs")),
        mount_base: PathBuf::from(env_or("HS_BACKUP_VOLUME_MOUNT", "/run/hs/backup-volumes")),
        pools_dir: PathBuf::from(env_or("HS_INCUS_POOLS_DIR", "/var/lib/incus/storage-pools")),
    }
}

fn host() -> RealHost {
    RealHost::new(&Config::from_env())
}

/// Set when a line could not be written: the run ends with the exit code of a lost output, never with a success.
static OUTPUT_LOST: AtomicBool = AtomicBool::new(false);

/// One line; standard output is line buffered, so the renderer sees it at once while restic runs.
fn emit_line(fields: &[&str]) {
    if output::line(fields.join("\t")).is_err() {
        OUTPUT_LOST.store(true, Ordering::SeqCst);
    }
}

fn entry_line(e: &Entry) -> String {
    let instances = if e.instances.is_empty() {
        "-".to_string()
    } else {
        e.instances.join(",")
    };
    let last_ok = e.last_ok.map_or("-".to_string(), |v| v.to_string());
    let result = match e.result {
        Some(true) => "ok",
        Some(false) => "failed",
        None => "-",
    };
    let content = e.content.map_or("-", |c| c.word());
    [
        e.id.as_str(),
        e.state.word(),
        e.reason.word(),
        &instances,
        content,
        &last_ok,
        result,
    ]
    .join("\t")
}

fn list(rest: &[String], host: &dyn VolumeHost) -> Result<u8> {
    if !rest.is_empty() {
        return Err(refused());
    }
    for e in backup_volumes::list(host, &settings())? {
        emit_line(&[&entry_line(&e)]);
    }
    Ok(EXIT_OK)
}

fn event_line(event: &Event) {
    match event {
        Event::None => emit_line(&["none"]),
        Event::Start(v) => emit_line(&["start", v]),
        Event::Ok(v) => emit_line(&["ok", v]),
        Event::Failed(v, p) => emit_line(&["failed", v, p.word()]),
        Event::Leftover(v, l) => emit_line(&["leftover", v, l.word()]),
        Event::Skipped(v, s, r) => emit_line(&["skipped", v, s.word(), r.word()]),
    }
}

struct RunArgs {
    repo: PathBuf,
    password_file: PathBuf,
    host: String,
}

fn parse_run(rest: &[String]) -> Result<RunArgs> {
    let (mut repo, mut password_file, mut host) = (None, None, None);
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        let value = words.next().ok_or_else(refused)?;
        match word.as_str() {
            "--repo" => repo = Some(PathBuf::from(value)),
            "--password-file" => password_file = Some(PathBuf::from(value)),
            "--host" => host = Some(value.clone()),
            _ => return Err(refused()),
        }
    }
    Ok(RunArgs {
        repo: repo.ok_or_else(refused)?,
        password_file: password_file.ok_or_else(refused)?,
        host: host.ok_or_else(refused)?,
    })
}

fn summary_line(s: &Summary) {
    emit_line(&[
        "summary",
        &s.included.to_string(),
        &s.ok.to_string(),
        &s.failed.to_string(),
    ]);
}

fn run(rest: &[String], host: &dyn VolumeHost) -> Result<u8> {
    let args = parse_run(rest)?;
    let target = ResticTarget {
        repo: args.repo,
        password_file: args.password_file,
        host: args.host,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    match backup_volumes::run(host, &settings(), &target, now, &mut |e| event_line(e)) {
        Ok(summary) => {
            summary_line(&summary);
            Ok(if summary.failed == 0 {
                EXIT_OK
            } else {
                EXIT_REFUSED
            })
        }
        Err(e) => {
            emit_line(&["failed", "-", "incus-unreadable"]);
            summary_line(&Summary {
                included: 0,
                ok: 0,
                failed: 1,
            });
            if output::error_line(format_args!("hobnix: {e}")).is_err() {
                OUTPUT_LOST.store(true, Ordering::SeqCst);
            }
            Ok(EXIT_REFUSED)
        }
    }
}

fn set(rest: &[String], host: &dyn VolumeHost) -> Result<u8> {
    let [id, word] = rest else {
        return Err(refused());
    };
    let on = match word.as_str() {
        "on" => true,
        "off" => false,
        _ => return Err(refused()),
    };
    let changed = backup_volumes::set(host, &settings(), id, on)?;
    emit_line(&[if changed { "changed" } else { "unchanged" }, id, word]);
    Ok(EXIT_OK)
}

/// `args` = everything after `backup-volumes`. Returns the exit code.
pub(crate) fn run_command(args: &[String]) -> Result<u8> {
    let rest = args.get(1..).unwrap_or_default();
    let host = host();
    let code = match args.first().map(String::as_str) {
        Some("list") => list(rest, &host),
        Some("run") => run(rest, &host),
        Some("set") => set(rest, &host),
        _ => Err(refused()),
    }?;
    Ok(if OUTPUT_LOST.load(Ordering::SeqCst) {
        EXIT_OUTPUT_LOST
    } else {
        code
    })
}
