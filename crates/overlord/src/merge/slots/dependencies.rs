//! The explicit waits that can hold up a slot's call, for admission and the plan.

use super::calls::TrainDependencies;
use super::rows::{Slot, SlotState};
use overlord_core::Error;
use overlord_db::Db;
use std::collections::{BTreeMap, VecDeque, btree_map::Entry};

pub(super) struct Dependencies<'a> {
    pub(super) trains: TrainDependencies<'a>,
    live: BTreeMap<i64, &'a Slot>,
}

impl<'a> Dependencies<'a> {
    pub(super) fn new(db: &'a Db, key: &'a str, live: &'a [Slot]) -> Self {
        Self {
            trains: TrainDependencies::new(db, key),
            live: live.iter().map(|slot| (slot.slot_no, slot)).collect(),
        }
    }

    pub(super) fn live(&self, no: i64) -> Option<&'a Slot> {
        self.live.get(&no).copied()
    }

    /// Shortest witness through one of `first` from an independently callable source back to itself.
    /// Terminal/missing targets cannot extend a cycle. A called or carried slot can still hold another
    /// slot back, but its own explicit deps do not gate the call already in flight or the train's call.
    pub(super) fn cycle(&mut self, source: i64, first: &[i64]) -> Result<Option<Vec<i64>>, Error> {
        if first.is_empty() {
            return Ok(None);
        }
        let mut parents = BTreeMap::new();
        let mut queue = VecDeque::new();
        let mut current = source;
        let mut edges = first;
        loop {
            for &next in edges {
                let Entry::Vacant(entry) = parents.entry(next) else {
                    continue;
                };
                if (next != source && !self.live.contains_key(&next))
                    || self.trains.lands_together(current, next)?
                {
                    continue;
                }
                if next == source {
                    let mut path = vec![source, current];
                    while let Some(&parent) = parents.get(&current) {
                        path.push(parent);
                        current = parent;
                    }
                    path.reverse();
                    return Ok(Some(path));
                }
                entry.insert(current);
                queue.push_back(next);
            }
            let Some(slot) = queue.pop_front().and_then(|next| self.live(next)) else {
                return Ok(None);
            };
            current = slot.slot_no;
            edges = if slot.state == SlotState::Called
                || slot.depends.is_empty()
                || self.trains.is_carried(current)?
            {
                &[]
            } else {
                &slot.depends
            };
        }
    }
}

pub(super) fn cycle_label(path: &[i64]) -> String {
    path.iter()
        .map(|no| format!("#{no}"))
        .collect::<Vec<_>>()
        .join(" → ")
}
