//! Pure: the inventory and the lists to one entry per volume.

use super::files::Lists;
use super::inventory::{Content, Inventory, Volume};
use super::{Entry, Reason, State};
use std::collections::BTreeSet;

fn entry(id: &str, state: State, reason: Reason) -> Entry {
    Entry {
        id: id.to_string(),
        state,
        reason,
        instances: Vec::new(),
        content: None,
        last_ok: None,
        result: None,
    }
}

/// The first rule that fits decides (see the table in docs/backup-and-recovery.md).
fn decide(id: &str, found: Option<(Content, &[String])>, lists: &Lists) -> (State, Reason) {
    if lists.off.contains(id) {
        return (State::LeftOut, Reason::SwitchedOff);
    }
    let known = lists.known.contains_key(id);
    let Some((content, instances)) = found else {
        return (State::Missing, Reason::Gone);
    };
    match content {
        Content::Block => return (State::NotCovered, Reason::Block),
        Content::Iso => return (State::NotCovered, Reason::Iso),
        Content::Filesystem => {}
    }
    if instances.iter().any(|i| lists.in_backup.contains(i)) {
        (State::In, Reason::Attached)
    } else if known {
        (State::In, Reason::Listed)
    } else if instances.is_empty() {
        (State::LeftOut, Reason::NotAttached)
    } else {
        (State::LeftOut, Reason::InstanceNotInBackup)
    }
}

/// One entry per volume, sorted by id. Ids that are only in a list (switched off or known) get an entry too.
pub(super) fn classify(inventory: &Inventory, lists: &Lists) -> Vec<Entry> {
    let mut ids: BTreeSet<String> = inventory.volumes.iter().map(Volume::id).collect();
    ids.extend(lists.off.iter().cloned());
    ids.extend(lists.known.keys().cloned());
    ids.into_iter()
        .map(|id| {
            let volume = inventory.volumes.iter().find(|v| v.id() == id);
            let found = volume.map(|v| (v.content, v.instances.as_slice()));
            let (state, reason) = decide(&id, found, lists);
            let mut e = entry(&id, state, reason);
            if let Some(v) = volume {
                e.instances.clone_from(&v.instances);
                e.content = Some(v.content);
            }
            if let Some(k) = lists.known.get(&id) {
                e.last_ok = k.last_ok;
                e.result = k.result;
            }
            e
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::files::Known;
    use super::super::inventory::Volume;
    use super::*;

    fn vol(pool: &str, name: &str, content: Content, instances: &[&str]) -> Volume {
        Volume {
            pool: pool.into(),
            name: name.into(),
            content,
            instances: instances.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    fn lists(in_backup: &[&str], off: &[&str], known: &[&str]) -> Lists {
        Lists {
            in_backup: in_backup.iter().map(|s| (*s).to_string()).collect(),
            off: off.iter().map(|s| (*s).to_string()).collect(),
            known: known
                .iter()
                .map(|s| ((*s).to_string(), Known::default()))
                .collect(),
        }
    }

    fn one(volumes: Vec<Volume>, l: &Lists, id: &str) -> (State, Reason) {
        let inv = Inventory {
            pools: Vec::new(),
            volumes,
        };
        let e = classify(&inv, l).into_iter().find(|e| e.id == id).unwrap();
        (e.state, e.reason)
    }

    #[test]
    fn switched_off_wins_also_when_gone() {
        let l = lists(&["ct1"], &["p/v", "p/gone"], &["p/gone"]);
        let v = vec![vol("p", "v", Content::Filesystem, &["ct1"])];
        assert_eq!(
            one(v.clone(), &l, "p/v"),
            (State::LeftOut, Reason::SwitchedOff)
        );
        assert_eq!(one(v, &l, "p/gone"), (State::LeftOut, Reason::SwitchedOff));
    }

    #[test]
    fn known_and_gone_is_missing() {
        let l = lists(&[], &[], &["p/v"]);
        assert_eq!(one(Vec::new(), &l, "p/v"), (State::Missing, Reason::Gone));
    }

    #[test]
    fn block_and_iso_are_not_covered_even_when_attached_and_known() {
        let l = lists(&["ct1"], &[], &["p/b"]);
        let v = vec![
            vol("p", "b", Content::Block, &["ct1"]),
            vol("p", "i", Content::Iso, &[]),
        ];
        assert_eq!(
            one(v.clone(), &l, "p/b"),
            (State::NotCovered, Reason::Block)
        );
        assert_eq!(one(v, &l, "p/i"), (State::NotCovered, Reason::Iso));
    }

    #[test]
    fn attached_to_an_instance_in_the_backup_is_in() {
        let l = lists(&["ct2"], &[], &[]);
        let v = vec![vol("p", "v", Content::Filesystem, &["ct1", "ct2"])];
        assert_eq!(one(v, &l, "p/v"), (State::In, Reason::Attached));
    }

    #[test]
    fn known_and_detached_stays_in() {
        let l = lists(&[], &[], &["p/v"]);
        let v = vec![vol("p", "v", Content::Filesystem, &[])];
        assert_eq!(one(v, &l, "p/v"), (State::In, Reason::Listed));
    }

    #[test]
    fn the_rest_is_left_out() {
        let l = lists(&["ct9"], &[], &[]);
        let v = vec![
            vol("p", "a", Content::Filesystem, &["ct1"]),
            vol("p", "b", Content::Filesystem, &[]),
        ];
        assert_eq!(
            one(v.clone(), &l, "p/a"),
            (State::LeftOut, Reason::InstanceNotInBackup)
        );
        assert_eq!(one(v, &l, "p/b"), (State::LeftOut, Reason::NotAttached));
    }
}
