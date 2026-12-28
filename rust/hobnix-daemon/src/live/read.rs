//! One read of one topic (`collect` and `_store` of `scripts/live-collect.py`): skip it while the storage is locked or the capability
//! is off, run `hs sys <words>`, and write what changed. Nothing is written when the output is the same.

use super::shared::{Books, CAPABILITY_TTL, Shared, now_millis};
use hobnix_core::db::live_store::{DelaySource, Document, LiveStore, Run};
use hobnix_core::jobs::now_whole_seconds;
use hobnix_core::live::rules::{self, Event, Write};
use hobnix_core::live::topics::{LockMode, Topic};
use hobnix_core::log::Level;
use hobnix_core::system::LiveRead;
use hobnix_core::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// A transaction that takes longer than this counts as slow in the heartbeat (`DbStore.SLOW_MS`).
const SLOW_STORE: Duration = Duration::from_millis(100);

/// Whether the capability a topic needs is on; the answer of the shell function counts for a minute.
async fn capability_on(shared: &Arc<Shared>, topic: &Topic) -> bool {
    match &topic.capability {
        Some(name) => capability_named(shared, name).await,
        None => true,
    }
}

/// Whether the capability `name` is on; the answer of the shell function counts for a minute.
pub(super) async fn capability_named(shared: &Arc<Shared>, name: &str) -> bool {
    let name = name.to_string();
    if let Some((asked, on)) = shared.books().capabilities.get(&name).copied()
        && asked.elapsed() < CAPABILITY_TTL
    {
        return on;
    }
    let host = Arc::clone(shared.host());
    let asked = name.clone();
    let on = tokio::task::spawn_blocking(move || host.scripts().capability_on(&asked))
        .await
        .unwrap_or(false);
    shared
        .books()
        .capabilities
        .insert(name, (Instant::now(), on));
    on
}

/// Reads `topic` once. True when the output is new (a new generation was written).
///
/// # Errors
/// `Failed` when the state database cannot be written; the caller tries again later.
pub(super) async fn collect(shared: &Arc<Shared>, topic: &Topic) -> Result<bool> {
    // a trigger that comes during this read stays for the next one
    let trigger = shared.books().triggers.remove(&topic.name);
    if topic.lock == LockMode::Skip && shared.settings().locked_marker.exists() {
        return Ok(false);
    }
    if !capability_on(shared, topic).await {
        return Ok(false);
    }
    // one read of a topic at a time: its own task and a wave never read it together
    let busy = shared.busy_of(&topic.name);
    let _one_at_a_time = match &busy {
        Some(lock) => Some(lock.lock().await),
        None => None,
    };
    let Ok(permit) = Arc::clone(shared.reads()).acquire_owned().await else {
        return Ok(false);
    };
    let began = Instant::now();
    let (host, words) = (Arc::clone(shared.host()), topic.words.clone());
    let read = tokio::task::spawn_blocking(move || host.scripts().live_read(&words))
        .await
        .map_err(|error| Error::failed("a live read did not end").because(error))?;
    drop(permit);
    let took = began.elapsed();
    let (shared_in, topic_in) = (Arc::clone(shared), topic.clone());
    let (changed, events) =
        tokio::task::spawn_blocking(move || store(&shared_in, &topic_in, &read, took))
            .await
            .map_err(|error| Error::failed("a live write did not end").because(error))??;
    tell(shared, topic, events).await;
    // only a read that made a new generation has a delay to show
    if let (true, Some(since)) = (changed, trigger) {
        record_delay(shared, &topic.name, since).await;
    }
    Ok(changed)
}

/// The time from the trigger to the new generation (#486). A database that cannot be written now loses the sample, never the read.
async fn record_delay(shared: &Arc<Shared>, name: &str, since: i64) {
    let (writing, topic) = (Arc::clone(shared), name.to_string());
    let written = tokio::task::spawn_blocking(move || {
        let delay = now_millis().saturating_sub(since).max(0);
        writing
            .store()
            .delay(&topic, delay, now_whole_seconds(), DelaySource::Collector)
    })
    .await;
    if !matches!(written, Ok(Ok(()))) {
        shared
            .journal()
            .write(Level::Warn, "live_delay_lost", &[("topic", name)]);
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The numbers of one read, kept for the load and the heartbeat. True when the topic is read much more often than its interval and that
/// was not said yet (a loop?).
fn account(books: &mut Books, topic: &Topic, window: Duration, took: Duration, now: i64) -> bool {
    books.took_ms.insert(topic.name.clone(), millis(took));
    books
        .last_read
        .insert(topic.name.clone(), (Instant::now(), now));
    books.busy.push_back((Instant::now(), took.as_secs_f64()));
    while books
        .busy
        .front()
        .is_some_and(|(end, _)| end.elapsed() > window)
    {
        books.busy.pop_front();
    }
    let reads = books.reads_at.entry(topic.name.clone()).or_default();
    reads.push_back(Instant::now());
    while reads.front().is_some_and(|at| at.elapsed() > window) {
        reads.pop_front();
    }
    let count = f64::from(u32::try_from(reads.len()).unwrap_or(u32::MAX));
    let interval = f64::from(u32::try_from(topic.interval).unwrap_or(u32::MAX));
    let often = window >= Duration::from_mins(1)
        && interval > 0.0
        && count > 4.0 * (window.as_secs_f64() / interval) + 4.0;
    often && books.said.insert(topic.name.clone())
}

/// A document with a new generation.
fn put_document(
    store: &mut LiveStore,
    books: &mut Books,
    topic: &Topic,
    out: &str,
    run: Run<'_>,
) -> Result<()> {
    let generation = store.put(&topic.name, out, run)?;
    books.docs.insert(
        topic.name.clone(),
        Document {
            payload: out.to_string(),
            rc: run.rc,
            err: None,
            generation,
            updated: run.now,
            ts_err: None,
        },
    );
    books.counts.docs += 1;
    books.counts.bytes += i64::try_from(out.len()).unwrap_or(i64::MAX);
    Ok(())
}

/// A failure: the document keeps its output, and gets the code and the text.
fn fail_document(
    store: &mut LiveStore,
    books: &mut Books,
    topic: &Topic,
    text: &str,
    run: Run<'_>,
) -> Result<()> {
    store.fail(&topic.name, text, run)?;
    let mut doc = books.docs.remove(&topic.name).unwrap_or(Document {
        payload: String::new(),
        rc: 0,
        err: None,
        generation: 0,
        updated: 0,
        ts_err: None,
    });
    doc.rc = run.rc;
    doc.err = Some(text.to_string());
    doc.ts_err = Some(run.now);
    books.docs.insert(topic.name.clone(), doc);
    books.counts.fails += 1;
    Ok(())
}

/// Keeps the numbers of one read, and says once when the topic is read far too often.
fn count(shared: &Shared, books: &mut Books, topic: &Topic, took: Duration, now: i64) {
    if account(books, topic, shared.settings().window, took, now) {
        let line = format!(
            "topic {} is read much more often than its interval (a loop?)",
            topic.name
        );
        shared
            .journal()
            .write(Level::Warn, "live_topic_often", &[("problem", &line)]);
    }
}

/// Writes what the read changed. The store lock is taken before the books, as everywhere.
fn store(
    shared: &Shared,
    topic: &Topic,
    read: &LiveRead,
    took: Duration,
) -> Result<(bool, Vec<Event>)> {
    let now = now_whole_seconds();
    let mut store = shared.store();
    // a package that was switched off or changed during the read: the document is not written back
    if shared.topic(&topic.name).as_ref() != Some(topic) {
        return Ok((false, Vec::new()));
    }
    let mut books = shared.books();
    count(shared, &mut books, topic, took, now);
    let verdict = rules::verdict(
        books.docs.get(&topic.name),
        i64::from(read.code),
        &read.out,
        &read.err,
    );
    let source = topic.words.join(" ");
    let ttl = topic.ttl.unwrap_or(topic.interval.saturating_mul(3));
    let run = Run {
        rc: i64::from(read.code),
        millis: i64::try_from(millis(took)).unwrap_or(i64::MAX),
        source: &source,
        ttl: i64::try_from(ttl).unwrap_or(i64::MAX),
        now,
    };
    if verdict.failing {
        books.failing.insert(topic.name.clone());
    } else {
        books.failing.remove(&topic.name);
    }
    let began = Instant::now();
    let changed = match &verdict.write {
        Write::Nothing => false,
        Write::Put => {
            put_document(&mut store, &mut books, topic, &read.out, run)?;
            true
        }
        Write::Fail(text) => {
            fail_document(&mut store, &mut books, topic, text, run)?;
            shared.journal().write(
                Level::Warn,
                "live_topic_failed",
                &[
                    ("topic", &topic.name),
                    ("rc", &run.rc.to_string()),
                    ("error", text),
                ],
            );
            false
        }
    };
    let spent = began.elapsed();
    books.counts.wait_ms += i64::try_from(millis(spent)).unwrap_or(i64::MAX);
    if spent > SLOW_STORE {
        books.counts.slow += 1;
    }
    Ok((changed, verdict.events))
}

/// The events of a read go to the event log, outside the locks: writing one must not hold the other topics back.
async fn tell(shared: &Arc<Shared>, topic: &Topic, events: Vec<Event>) {
    for event in events {
        let (kind, text) = match event {
            Event::Recovered => (
                "live.collector-recovered",
                format!("live state '{}' reads again", topic.name),
            ),
            Event::Failed { rc, text } => (
                "live.collector-failed",
                format!("live state '{}' failed (rc {rc}): {text}", topic.name),
            ),
        };
        let (host, subject) = (Arc::clone(shared.host()), topic.name.clone());
        let sent = tokio::task::spawn_blocking(move || {
            host.scripts().emit_event(kind, &subject, &text, None, None)
        })
        .await;
        if !matches!(sent, Ok(Ok(()))) {
            shared
                .journal()
                .write(Level::Warn, "live_event_lost", &[("kind", kind)]);
        }
    }
}
