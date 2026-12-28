//! `hobnix live <word>` (hidden, not an `hs` command): the rows `hs sys live ...` for `scripts/live.sh` (#1267), with the words,
//! lines and exit codes of `scripts/live_state.py`.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

use hobnix_core::db::live_view;
use hobnix_core::live::extensions;
use hobnix_core::live::settings::Settings;
use hobnix_core::live::topics::{self, Topic};
use hobnix_core::live::view::{self, View};
use hobnix_core::system::{Config, Host};
use hobnix_core::{EXIT_OK, Error, Result};

use crate::output;

/// The exit code for a call the script does not know.
const EXIT_USAGE: u8 = 2;
/// The limit of a slow delay when `live-limits.tsv` does not say.
const NOTE_LIMIT: f64 = 10.0;

fn usage(text: &str) -> u8 {
    output::exit_with(output::error_line(text), EXIT_USAGE)
}

/// The `note` seconds of `live-limits.tsv`.
fn note_limit(config: &Config) -> f64 {
    let scripts = config.setting("HS_SCRIPTS");
    let path = config
        .setting("HS_LIVE_LIMITS")
        .map(str::to_string)
        .or_else(|| scripts.map(|folder| format!("{folder}/lib/live-limits.tsv")));
    let text = path.and_then(|path| std::fs::read_to_string(path).ok());
    text.iter()
        .flat_map(|text| text.lines())
        .filter_map(|line| {
            let mut columns = line.split('\t');
            (columns.next() == Some("note")).then(|| columns.next()?.parse().ok())?
        })
        .next_back()
        .unwrap_or(NOTE_LIMIT)
}

fn capabilities(host: &Host, table: &[Topic]) -> BTreeMap<String, bool> {
    let mut answers = BTreeMap::new();
    for name in table.iter().filter_map(|topic| topic.capability.as_ref()) {
        if !answers.contains_key(name) {
            answers.insert(name.clone(), host.scripts().capability_on(name));
        }
    }
    answers
}

/// The core table and, after it, the live reads of the extension packages; a list that cannot be had adds nothing.
fn topic_table(host: &Host, scripts: &str) -> Result<(Vec<Topic>, BTreeSet<String>)> {
    // the table next to the scripts, as `live_state.py` reads it (`HS_LIVE_TOPICS` is the collector's knob)
    let path = format!("{scripts}/lib/live-topics.tsv");
    let written = std::fs::read_to_string(path)
        .map_err(|error| Error::failed("cannot read the table of live topics").because(error))?;
    let mut table = topics::parse(&written)?;
    let core = table.iter().map(|topic| topic.name.clone()).collect();
    let listed = host.scripts().extension_list();
    if let Some(found) = listed.and_then(|list| extensions::parse(&list).ok()) {
        table.extend(found.topics);
    }
    Ok((table, core))
}

/// What a word prints and its exit code.
fn printed(
    word: &str,
    wanted: &str,
    view: &View<'_>,
    host: &Host,
    config: &Config,
) -> (String, u8) {
    match word {
        "status" => (view.status(), EXIT_OK),
        "inspect" => {
            let database = &Settings::from_config(config).database;
            let leases = live_view::leases(database, view::whole_seconds(view.now));
            let answers = capabilities(host, view.topics);
            (view.inspect(&answers, &leases), EXIT_OK)
        }
        "raw" => (view.raw(wanted).unwrap_or_default(), EXIT_OK),
        _ => {
            let answers = capabilities(host, view.topics);
            let lines = view::check(view, &answers, note_limit(config));
            let code = u8::from(!lines.is_empty());
            (lines, code)
        }
    }
}

/// The database could not be read: the check says it as a problem.
fn unreadable(word: &str, error: &Error) -> Result<u8> {
    if word == "check" {
        output::answer(&view::database_down(&error.to_string()))?;
        return Ok(1);
    }
    let said = format!("live state failed: {error}");
    Ok(output::exit_with(output::error_line(said), 1))
}

fn show(config: &Config, host: &Host, word: &str, words: &[&str]) -> Result<u8> {
    let settings = Settings::from_config(config);
    let scripts = config.setting("HS_SCRIPTS").unwrap_or_default();
    let (table, core_names) = topic_table(host, scripts)?;
    let wanted = words.get(1).copied().unwrap_or_default();
    if word == "raw" && !(words.len() == 2 && table.iter().any(|topic| topic.name == wanted)) {
        return Ok(usage("unknown live topic"));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64());
    let stored = match live_view::read(&settings.database) {
        Ok(stored) => stored,
        Err(error) => return unreadable(word, &error),
    };
    let delays = live_view::delays(&settings.database);
    let view = View {
        topics: &table,
        core: &core_names,
        stored: &stored,
        delays: &delays,
        now,
    };
    let (answer, code) = printed(word, wanted, &view, host, config);
    output::answer(&answer)?;
    Ok(code)
}

pub(crate) fn run(config: &Config, args: &[String]) -> Result<u8> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    // answers only in a hobnix that knows the command: the shell runs the old code otherwise
    if words == ["probe"] {
        return Ok(EXIT_OK);
    }
    let host = Host::from_config(config);
    match words.first().copied().unwrap_or_default() {
        "refresh" => {
            host.scripts().topic_bump(args.get(1..).unwrap_or_default());
            Ok(EXIT_OK)
        }
        word @ ("status" | "inspect" | "raw" | "check") => show(config, &host, word, &words),
        _ => Ok(usage(
            "usage: hobnix live refresh <topic>...|--all | status | check | inspect | raw <topic>",
        )),
    }
}
