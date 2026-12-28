//! The topics the collector runs, with their dependency graph and the wake and lock of each. The topics of the core table stay; the
//! live reads of the extension packages change while the collector runs, and the table is then made anew.

use hobnix_core::live::topics::{self, Topic};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::sync::Notify;

/// One state of the topics; never changed, only replaced.
#[derive(Debug)]
pub(super) struct Table {
    pub(super) topics: Vec<Topic>,
    pub(super) needs: BTreeMap<String, Vec<String>>,
    pub(super) needed: BTreeSet<String>,
    pub(super) order: Vec<String>,
    pub(super) problems: Vec<String>,
    pub(super) wakes: BTreeMap<String, Arc<Notify>>,
    pub(super) busy: BTreeMap<String, Arc<tokio::sync::Mutex<()>>>,
}

impl Table {
    /// The table of `list`. A topic that `before` has as it is keeps its wake, and one of the same name its lock.
    pub(super) fn new(list: Vec<Topic>, before: Option<&Table>) -> Table {
        let graph = topics::graph(&list);
        let wakes = list
            .iter()
            .map(|topic| {
                let kept = before
                    .filter(|old| old.topic(&topic.name) == Some(topic))
                    .and_then(|old| old.wakes.get(&topic.name));
                (topic.name.clone(), kept.map(Arc::clone).unwrap_or_default())
            })
            .collect();
        let busy = list
            .iter()
            .map(|topic| {
                let kept = before.and_then(|old| old.busy.get(&topic.name));
                (topic.name.clone(), kept.map(Arc::clone).unwrap_or_default())
            })
            .collect();
        Table {
            needed: graph.needs.values().flatten().cloned().collect(),
            order: graph.order,
            needs: graph.needs,
            problems: graph.problems,
            wakes,
            busy,
            topics: list,
        }
    }

    pub(super) fn topic(&self, name: &str) -> Option<&Topic> {
        self.topics.iter().find(|topic| topic.name == name)
    }
}
