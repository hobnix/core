//! The load file (`stats` and `write_stats` of `scripts/live-collect.py`): what the collector costs right now, written with each
//! heartbeat for `hs live load` and `perf-baseline.sh`. The keys are a contract with them: `time`, `window`, `cpu_s`, `since`, `busy`,
//! `stretch`, `reads` and `topics` (the reads of the window and the milliseconds of the last read of each topic that was read).

use super::shared::Shared;
use hobnix_core::jobs::now_whole_seconds;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

fn rounded(number: f64, places: i32) -> f64 {
    let factor = 10_f64.powi(places);
    (number * factor).round() / factor
}

/// The numbers of the load at `now` (seconds of the epoch), when this process and its children have used `cpu` CPU seconds in all.
pub(super) fn stats(shared: &Shared, now: i64, cpu: f64) -> Value {
    let books = shared.books();
    let settings = shared.settings();
    let load = shared.load(&books);
    let mut topics = Map::new();
    let mut reads = 0_usize;
    for (name, started) in &books.reads_at {
        let count = started
            .iter()
            .filter(|at| at.elapsed() <= settings.window)
            .count();
        if count > 0 {
            reads += count;
            let took = books.took_ms.get(name).copied().unwrap_or(0);
            topics.insert(name.clone(), json!({ "reads": count, "ms": took }));
        }
    }
    json!({
        "time": now,
        "window": settings.window.as_secs_f64(),
        "cpu_s": rounded((cpu - shared.cpu_at_start()).max(0.0), 1),
        "since": shared.started(),
        "busy": rounded(load, 3),
        "stretch": rounded(settings.pacing.stretch(load), 2),
        "reads": reads,
        "topics": topics,
    })
}

/// The file `<path>.new` is written whole and moved over the file, so that a reader never sees half of it.
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let mut staged = PathBuf::from(path).into_os_string();
    staged.push(".new");
    let staged = PathBuf::from(staged);
    std::fs::write(&staged, text)?;
    std::fs::rename(&staged, path)
}

/// Writes the load file. A folder that cannot be written is no failure of the collector: the numbers are lost for now.
pub(super) fn write(shared: &Shared) {
    let cpu = shared.host().kernel().process_cpu_seconds().unwrap_or(0.0);
    let text = stats(shared, now_whole_seconds(), cpu).to_string();
    replace(&shared.settings().load_file, &text).unwrap_or_default();
}
