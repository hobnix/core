//! `hobnix backup-volumes list|run|set|restore`: words in, hobnix-core's volume backup, tab separated lines out.
//!
//! The lines are the contract with scripts/backup-volumes.sh and the row `hs sys backup volumes`: every field non-empty, `-` for none.

use crate::output::{self, EXIT_OUTPUT_LOST};
use hobnix_core::backup_volumes::{
    self, Entry, Event, RealHost, Repository, ResticTarget, RestoreEvent, RestorePlan,
    RestoreRepository, RestoreRequest, Settings, Summary, VolumeHost,
};
use hobnix_core::system::Config;
use hobnix_core::{EXIT_OK, EXIT_REFUSED, Error, Result};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: hobnix backup-volumes list | run --repo <path> --password-file <path> --host <name> | set <pool>/<volume> on|off | restore <pool>/<volume> (--repo <path> | --repository-file <path>) --password-file <path> [--snapshot <id>] [--as <name>] [--plan]";

fn refused() -> Error {
    Error::refused(USAGE.to_string())
}

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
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

fn entry_line(entry: &Entry) -> String {
    let instances = if entry.instances.is_empty() {
        "-".to_string()
    } else {
        entry.instances.join(",")
    };
    let last_ok = entry
        .last_ok
        .map_or("-".to_string(), |seconds| seconds.to_string());
    let result = match entry.result {
        Some(true) => "ok",
        Some(false) => "failed",
        None => "-",
    };
    let content = entry.content.map_or("-", |content| content.word());
    [
        entry.id.as_str(),
        entry.state.word(),
        entry.reason.word(),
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
    for entry in backup_volumes::list(host, &settings())? {
        emit_line(&[&entry_line(&entry)]);
    }
    Ok(EXIT_OK)
}

fn event_line(event: &Event) {
    match event {
        Event::None => emit_line(&["none"]),
        Event::Start(volume) => emit_line(&["start", volume]),
        Event::Ok(volume) => emit_line(&["ok", volume]),
        Event::Failed(volume, problem) => emit_line(&["failed", volume, problem.word()]),
        Event::Leftover(volume, leftover) => emit_line(&["leftover", volume, leftover.word()]),
        Event::Skipped(volume, step, why) => {
            emit_line(&["skipped", volume, step.word(), why.word()]);
        }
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

fn summary_line(summary: &Summary) {
    emit_line(&[
        "summary",
        &summary.included.to_string(),
        &summary.ok.to_string(),
        &summary.failed.to_string(),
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
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0));
    match backup_volumes::run(host, &settings(), &target, now, &mut |progress| {
        event_line(progress);
    }) {
        Ok(summary) => {
            summary_line(&summary);
            Ok(if summary.failed == 0 {
                EXIT_OK
            } else {
                EXIT_REFUSED
            })
        }
        Err(error) => {
            emit_line(&["failed", "-", "incus-unreadable"]);
            summary_line(&Summary {
                included: 0,
                ok: 0,
                failed: 1,
            });
            if output::error_line(format_args!("hobnix: {error}")).is_err() {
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

struct RestoreArgs {
    id: String,
    repository: Repository,
    password_file: PathBuf,
    snapshot: Option<String>,
    name: Option<String>,
    plan_only: bool,
}

fn parse_restore(rest: &[String]) -> Result<RestoreArgs> {
    let (id, options) = rest.split_first().ok_or_else(refused)?;
    let (mut repository, mut password_file, mut snapshot, mut name) = (None, None, None, None);
    let mut plan_only = false;
    let mut words = options.iter();
    while let Some(word) = words.next() {
        if word == "--plan" {
            plan_only = true;
            continue;
        }
        let value = words.next().ok_or_else(refused)?;
        match word.as_str() {
            "--repo" => repository = Some(Repository::Directory(PathBuf::from(value))),
            "--repository-file" => repository = Some(Repository::AddressFile(PathBuf::from(value))),
            "--password-file" => password_file = Some(PathBuf::from(value)),
            "--snapshot" => snapshot = Some(value.clone()),
            "--as" => name = Some(value.clone()),
            _ => return Err(refused()),
        }
    }
    Ok(RestoreArgs {
        id: id.clone(),
        repository: repository.ok_or_else(refused)?,
        password_file: password_file.ok_or_else(refused)?,
        snapshot,
        name,
        plan_only,
    })
}

fn plan_line(id: &str, plan: &RestorePlan) {
    emit_line(&[
        "plan",
        id,
        &plan.snapshot.id,
        &plan.snapshot.time.to_string(),
        &plan.new_name,
        &plan.pool,
    ]);
}

/// `restore <pool>/<volume> ...`: `--plan` prints the `plan` line and changes nothing; without it the volume is made and filled
/// and the line is `ok` (or `failed <volume> <step> <removed|kept|none>` and a non-zero exit).
fn restore(rest: &[String], host: &dyn VolumeHost) -> Result<u8> {
    let args = parse_restore(rest)?;
    let restic = RestoreRepository {
        repository: args.repository,
        password_file: args.password_file,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0));
    let request = RestoreRequest {
        id: &args.id,
        snapshot: args.snapshot.as_deref(),
        name: args.name.as_deref(),
    };
    let plan = backup_volumes::plan(host, &settings(), &restic, &request, now)?;
    plan_line(&args.id, &plan);
    if args.plan_only {
        return Ok(EXIT_OK);
    }
    backup_volumes::execute(host, &settings(), &restic, &plan, &mut |event| {
        let RestoreEvent::Failed(step, cleanup) = event;
        emit_line(&["failed", &args.id, step.word(), cleanup.word()]);
    })?;
    emit_line(&["ok", &args.id, &plan.new_name]);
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
        Some("restore") => restore(rest, &host),
        _ => Err(refused()),
    }?;
    Ok(if OUTPUT_LOST.load(Ordering::SeqCst) {
        EXIT_OUTPUT_LOST
    } else {
        code
    })
}
