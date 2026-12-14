//! `hobnix history status|move|back` (hobnix/core#1340, ADR 0042): the event log in `state.db` and `history.db`. `move` copies the events
//! into `history.db` with their ids (it makes the file, the first time) and leaves `state.db` as it is; `back` gives the events written
//! after the move to `state.db`. Neither changes the setting `historyStore`; that is a separate, visible step.
//! `status` prints tab separated lines, `-` for what is not there: `store`, `state`, `history` (count, newest id), `moved` (boundary) and `jobs`
//! (rows in `history.db`). `move` also copies the finished job records (`jobs`: new, known, unfinished, unreadable); the files stay.

use crate::output;
use hobnix_core::db::StateDb;
use hobnix_core::db::backup::backup_database;
use hobnix_core::db::history::HistoryDb;
use hobnix_core::db::history::housekeeping::Limits;
use hobnix_core::db::history::job_import::JobImport;
use hobnix_core::db::history::status::{EventLog, status};
use hobnix_core::db::history_store::{EventStore, HistoryPaths};
use hobnix_core::db::restore::{Kind, restore_database};
use hobnix_core::jobs::Store;
use hobnix_core::system::Config;
use hobnix_core::{EXIT_OK, Error, Result};

const EXIT_USAGE: u8 = 2;
const USAGE: &str =
    "usage: history status|move|back|backup DIR|restore state.db|history.db DIR|housekeeping";

fn number(value: Option<i64>) -> String {
    value.map_or_else(|| "-".to_string(), |n| n.to_string())
}

fn log_line(name: &str, log: Option<EventLog>) -> String {
    log.map_or_else(
        || format!("{name}\t-\t-\n"),
        |log| format!("{name}\t{}\t{}\n", log.count, number(log.newest)),
    )
}

fn show(paths: &HistoryPaths) -> Result<()> {
    let found = status(paths)?;
    let store = match found.store {
        EventStore::State => "state",
        EventStore::History => "history",
    };
    let text = format!(
        "store\t{store}\n{}{}moved\t{}\njobs\t{}\n",
        log_line("state", found.state),
        log_line("history", found.history),
        number(found.moved_up_to),
        number(found.jobs)
    );
    output::answer(&text)
}

fn move_in(paths: &HistoryPaths, config: &Config) -> Result<()> {
    let mut history = HistoryDb::open_or_create(&paths.history_db)?;
    let copied = history.move_events_from(&paths.state_db)?;
    // no folder of records yet is no job to move
    let jobs = match history.import_job_records(&paths.jobs_dir) {
        Ok(report) => report,
        Err(Error::Missing(_)) => JobImport::default(),
        Err(error) => return Err(error),
    };
    for file in &jobs.unreadable {
        // a lost warning does not change the move
        output::error_line(format_args!("hs-history: not a job record: {file}"))
            .unwrap_or_default();
    }
    // ADR 0043, S3: with the setting on history, the files whose rows are there are renamed; without it nothing is
    let renamed = Store::new(&paths.jobs_dir)
        .mirrored_to_history(config)
        .retire_ended_files();
    if renamed > 0 {
        // a lost note does not change the move; the answer lines are a contract and keep their shape
        output::error_line(format_args!(
            "hs-history: {renamed} job files renamed to .json.moved"
        ))
        .unwrap_or_default();
    }
    output::answer(&format!(
        "moved\t{copied}\njobs\t{}\t{}\t{}\t{}\n",
        jobs.imported,
        jobs.known,
        jobs.unfinished,
        jobs.unreadable.len()
    ))
}

/// Refused while the setting still sends new events to `history.db`: rows could arrive while they are given back.
fn back_in(paths: &HistoryPaths) -> Result<()> {
    if status(paths)?.store == EventStore::History {
        return Err(Error::refused(
            "historyStore is history: set it to state first, then give the events back",
        ));
    }
    let history = HistoryDb::open_existing(&paths.history_db)?;
    let mut state = StateDb::open_rw(&paths.state_db)?;
    let returned = history.move_events_back_to(&mut state)?;
    // ADR 0043, S4: the job files of a server on `state` are there again
    let files = Store::new(&paths.jobs_dir).give_back_files(&history)?;
    output::answer(&format!(
        "returned\t{returned}\njobs\t{}\t{}\n",
        files.renamed, files.written
    ))
}

/// A consistent copy of `state.db` and `history.db` (the ones that are there) in `dir`, for the backup of the host files: the files are not
/// copied while they are written (ADR 0042 item 5). One line `backup<TAB>name<TAB>bytes` for each.
fn backup_in(paths: &HistoryPaths, dir: &str) -> Result<()> {
    let dir = std::path::Path::new(dir);
    if !dir.is_dir() {
        return Err(Error::missing(format!("no folder {}", dir.display())));
    }
    let mut lines = Vec::new();
    for (name, source) in [
        ("state.db", &paths.state_db),
        ("history.db", &paths.history_db),
    ] {
        if !source.is_file() {
            continue;
        }
        let bytes = backup_database(source, &dir.join(name))?;
        lines.push(format!("backup\t{name}\t{bytes}\n"));
    }
    output::answer(&lines.concat())
}

/// The daily housekeeping of `history.db` (plan 6.2): only when the setting `historyStore` says history, and a file is there. Prints
/// `skipped<TAB>reason`, or `housekeeping<TAB>ephemeral<TAB>metric<TAB>normal<TAB>job details<TAB>for space<TAB>used bytes`; the warnings go
/// to stderr as `hs-history: <line>` and do not change the exit code.
fn housekeeping_in(paths: &HistoryPaths) -> Result<()> {
    if status(paths)?.store != EventStore::History {
        return output::answer("skipped\tthe setting historyStore is state\n");
    }
    if !paths.history_db.is_file() {
        return output::answer("skipped\tthere is no history.db\n");
    }
    let limits = Limits::from_settings(&paths.settings_dir)?;
    let now = hobnix_core::jobs::now_whole_seconds();
    let mut history = HistoryDb::open_existing(&paths.history_db)?;
    let done = history.housekeeping(now, &limits)?;
    for warning in &done.warnings {
        // a lost warning does not change the run
        output::error_line(format_args!("hs-history: {warning}")).unwrap_or_default();
    }
    output::answer(&format!(
        "housekeeping\t{}\t{}\t{}\t{}\t{}\t{}\n",
        done.ephemeral, done.metric, done.normal, done.job_details, done.for_space, done.used_bytes
    ))
}

/// Puts `<dir>/<name>` (a copy `backup` made) back as the live `state.db` or `history.db`; the file it replaces is kept as
/// `<name>.before-restore-<time>`. Prints `restored<TAB>name<TAB>bytes<TAB>kept file or ->`. Nobody may have the live file open: the command
/// `hs history restore` stops the services first.
fn restore_in(paths: &HistoryPaths, name: &str, dir: &str) -> Result<()> {
    let (kind, live) = match name {
        "state.db" => (Kind::State, &paths.state_db),
        "history.db" => (Kind::History, &paths.history_db),
        other => {
            return Err(Error::refused(format!(
                "restore state.db or history.db, not {other}"
            )));
        }
    };
    let now = hobnix_core::jobs::now_whole_seconds();
    let done = restore_database(kind, &std::path::Path::new(dir).join(name), live, now)?;
    let aside = done
        .aside
        .map_or_else(|| "-".to_string(), |path| path.display().to_string());
    output::answer(&format!("restored\t{name}\t{}\t{aside}\n", done.bytes))
}

pub(crate) fn run(args: &[String], config: &Config) -> Result<u8> {
    let paths = HistoryPaths::from_config(config);
    match args {
        [word, dir] if word == "backup" => backup_in(&paths, dir)?,
        [word, name, dir] if word == "restore" => restore_in(&paths, name, dir)?,
        [word] if word == "status" => show(&paths)?,
        [word] if word == "move" => move_in(&paths, config)?,
        [word] if word == "back" => back_in(&paths)?,
        [word] if word == "housekeeping" => housekeeping_in(&paths)?,
        _ => {
            let written = output::error_line(format_args!("hobnix: {USAGE}"));
            return Ok(output::exit_with(written, EXIT_USAGE));
        }
    }
    Ok(EXIT_OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_dashes_and_a_file_has_its_numbers() {
        assert_eq!(log_line("state", None), "state\t-\t-\n");
        let log = EventLog {
            count: 3,
            newest: Some(9),
        };
        assert_eq!(log_line("history", Some(log)), "history\t3\t9\n");
        let empty = EventLog {
            count: 0,
            newest: None,
        };
        assert_eq!(log_line("state", Some(empty)), "state\t0\t-\n");
    }
}
