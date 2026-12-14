//! `facts`: the lines next to the sign-in form, a port of `Facts` of scripts/web-serve.py. They come from the live document `status`
//! in the state database, else from `hs sys status` (overview-status.sh through `hobnix_core::system`, 15 s at most), and are reused
//! for a while: anyone on the network can ask for them.

use hobnix_core::api::socket::Fact;
use hobnix_core::db::live;
use hobnix_core::system::Host;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// `RC_TIMEOUT` of web-serve.py: the exit code of a status that did not come.
const NO_ANSWER: i64 = 124;

/// At most this many lines (web-serve.py: `facts[:3]`).
const MAX_FACTS: usize = 3;

/// The facts, read at most once per reuse time.
#[derive(Debug)]
pub struct Facts {
    state_db: PathBuf,
    reuse: Duration,
    host: Host,
    /// When the facts were read last, and what they were; held while they are read, so one read serves those who wait.
    last: Mutex<Option<(Instant, Vec<Fact>)>>,
}

impl Facts {
    /// Facts from the database at `state_db` or the scripts of `host`, reused for `reuse`.
    pub fn new(state_db: PathBuf, reuse: Duration, host: Host) -> Facts {
        Facts {
            state_db,
            reuse,
            host,
            last: Mutex::new(None),
        }
    }

    /// The facts now; `locked` says whether the storage is locked. Blocking: it may run the status command.
    pub fn get(&self, locked: bool) -> Vec<Fact> {
        // a thread that panicked while it read left the cache as it was
        let mut last = self
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((at, facts)) = last.as_ref()
            && at.elapsed() < self.reuse
            && !facts.is_empty()
        {
            return facts.clone();
        }
        let (rc, out) = self.status();
        let facts = facts_of(rc, &out, locked);
        *last = Some((Instant::now(), facts.clone()));
        facts
    }

    /// The exit code and output of the status: the stored document when it has output, else the command.
    fn status(&self) -> (i64, String) {
        // a database that cannot be read now is the command too (web-serve.py: OSError -> None)
        if let Ok(Some(document)) = live::read_document(&self.state_db, "status")
            && !document.out.is_empty()
        {
            return (document.rc, document.out);
        }
        self.host
            .scripts()
            .overview_status()
            .map_or((NO_ANSWER, String::new()), |(code, out)| {
                (i64::from(code), out)
            })
    }
}

fn fact(dot: &str, text: String) -> Fact {
    Fact {
        dot: dot.to_string(),
        text,
    }
}

/// `Facts._read` of web-serve.py: the lines of `hs sys status` (`rc`, `out`) as at most three facts.
pub(super) fn facts_of(rc: i64, out: &str, locked: bool) -> Vec<Fact> {
    let mut rows: HashMap<&str, Vec<&str>> = HashMap::new();
    for line in out.lines() {
        let mut fields = line.trim_end_matches('\r').split('\t');
        let name = fields.next().unwrap_or_default();
        rows.entry(name).or_insert_with(|| fields.collect());
    }
    let row = |name: &str| rows.get(name).cloned().unwrap_or_default();
    let mut facts = Vec::new();
    if locked {
        facts.push(fact(
            "warn",
            "Storage is locked, nothing runs until it is unlocked".to_string(),
        ));
    } else if let [running, all, ..] = row("instances").as_slice() {
        let lead = if row("encryption").first() == Some(&"open") {
            "Encryption open · "
        } else {
            ""
        };
        facts.push(fact(
            "ok",
            format!("{lead}{running} of {all} instances running"),
        ));
    }
    let backup = row("backup");
    match backup.as_slice() {
        ["ok", seconds, ..]
            if !seconds.is_empty() && seconds.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            facts.push(fact("ok", format!("Last backup {}", backup_age(seconds))));
        }
        ["failed", ..] => facts.push(fact("warn", "The last backup failed".to_string())),
        _ => {}
    }
    if let [_, disks, ..] = row("smart").as_slice()
        && !disks.trim().is_empty()
    {
        facts.push(fact("warn", format!("Disks to look at: {disks}")));
    }
    if rc != 0 && facts.is_empty() {
        facts.push(fact("off", "Status is not available right now".to_string()));
    }
    facts.truncate(MAX_FACTS);
    facts
}

/// "less than an hour ago", "N hours ago" below two days, else "N days ago".
fn backup_age(seconds: &str) -> String {
    // more digits than u128 holds is longer ago than any backup
    let hours = seconds
        .parse::<u128>()
        .map_or(u128::MAX, |seconds| seconds / 3600);
    if hours < 1 {
        "less than an hour ago".to_string()
    } else if hours < 48 {
        format!("{hours} hours ago")
    } else {
        format!("{} days ago", hours / 24)
    }
}

#[cfg(test)]
mod tests;
