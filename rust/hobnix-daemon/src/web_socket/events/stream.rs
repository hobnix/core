//! One open stream: a bounded queue of what the hub hands it, and the topics it wants.

use super::{EventHub, held};
use hobnix_core::db::events::EventRow;
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Items a stream holds (`maxsize=256` of web-serve.py).
const QUEUE_CAP: usize = 256;

/// What a stream is told.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// The document or counter of `topic` has the new generation `generation`.
    Changed {
        /// The topic, by the name a page knows it by.
        topic: String,
        /// Its generation now.
        generation: i64,
    },
    /// A new row of the event log.
    Domain(Box<EventRow>),
    /// What the stream held was dropped (it fell behind) or cannot be replayed: the page reads everything again.
    Resync,
    /// The collector stopped.
    Down,
    /// The collector is back.
    Up,
}

pub(crate) struct Queue {
    items: Mutex<VecDeque<Item>>,
    ready: Condvar,
    topics: Mutex<Option<BTreeSet<String>>>,
    pub(super) sid: String,
    pub(super) owner: String,
}

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue")
            .field("sid", &self.sid)
            .finish_non_exhaustive()
    }
}

impl Queue {
    pub(super) fn new(topics: Option<BTreeSet<String>>, sid: &str, owner: &str) -> Queue {
        Queue {
            items: Mutex::new(VecDeque::new()),
            ready: Condvar::new(),
            topics: Mutex::new(topics),
            sid: sid.to_owned(),
            owner: owner.to_owned(),
        }
    }

    pub(super) fn topics(&self) -> Option<BTreeSet<String>> {
        held(&self.topics).clone()
    }

    /// Takes the new set; gives the old one.
    pub(super) fn replace_topics(
        &self,
        topics: Option<BTreeSet<String>>,
    ) -> Option<BTreeSet<String>> {
        std::mem::replace(&mut *held(&self.topics), topics)
    }

    fn wants(&self, topic: &str) -> bool {
        held(&self.topics)
            .as_ref()
            .is_none_or(|topics| topics.contains(topic) || topics.contains("*"))
    }

    /// Puts `item` on the queue. A `changed` of a topic the stream did not subscribe to is not (domain events and the rest always go).
    /// A full queue is emptied and holds a `Resync`: the hub never blocks on a slow stream.
    pub(super) fn offer(&self, item: &Item) {
        if let Item::Changed { topic, .. } = item
            && !self.wants(topic)
        {
            return;
        }
        let mut items = held(&self.items);
        if items.len() >= QUEUE_CAP {
            items.clear();
            items.push_back(Item::Resync);
        } else {
            items.push_back(item.clone());
        }
        drop(items);
        self.ready.notify_one();
    }

    fn take(&self, wait: Duration) -> Option<Item> {
        let mut items = held(&self.items);
        if let Some(item) = items.pop_front() {
            return Some(item);
        }
        let (mut items, _timeout) = self
            .ready
            .wait_timeout(items, wait)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        items.pop_front()
    }
}

/// An open stream; dropping it closes it.
#[derive(Debug)]
pub struct Stream {
    queue: Arc<Queue>,
    hub: Arc<EventHub>,
}

impl Stream {
    pub(super) fn new(queue: Arc<Queue>, hub: Arc<EventHub>) -> Stream {
        Stream { queue, hub }
    }

    /// The next item, waiting at most `wait` for one; None when there was none in that time (the caller sends a beat).
    pub fn next(&self, wait: Duration) -> Option<Item> {
        self.queue.take(wait)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.hub.close(&self.queue);
    }
}
