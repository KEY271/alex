//! Search-local, direct-mapped tables for bounds and static evaluations.

use crate::types::{Move, Value};

const SLOTS: usize = 1 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Bound {
    Exact,
    Lower,
    Upper,
}

#[derive(Clone, Copy)]
pub(crate) struct Entry {
    key: u64,
    history_key: u64,
    pub(crate) visited: u64,
    pub(crate) mv: Move,
    value: Value,
    depth: u8,
    bound: Bound,
}

impl Entry {
    pub(crate) fn new(
        key: u64,
        history_key: u64,
        depth: usize,
        mv: Move,
        value: Value,
        alpha: Value,
        beta: Value,
    ) -> Self {
        let bound = if value <= alpha {
            Bound::Upper
        } else if value >= beta {
            Bound::Lower
        } else {
            Bound::Exact
        };
        Self {
            key,
            history_key,
            visited: u64::MAX,
            depth: u8::try_from(depth).unwrap(),
            mv,
            value,
            bound,
        }
    }

    /// A sufficiently deep lower or exact bound can identify an extension candidate.
    pub(crate) fn singular_score(self, history: u64, depth: usize, mv: Move) -> Option<Value> {
        (self.history_key == history
            && self.mv == mv
            && self.bound != Bound::Upper
            && self.depth as usize + 3 >= depth
            && self.value.abs() < crate::types::VALUE_WIN)
            .then_some(self.value)
    }

    // Only scouts may reuse bounds across paths. The caller also propagates
    // visited keys through table hits so that dependencies are transitive.
    pub(crate) fn scout_cutoff(
        self,
        position: &crate::position::Position,
        depth: usize,
        alpha: Value,
        beta: Value,
    ) -> Option<(Value, bool)> {
        let value = self.cutoff(self.history_key, depth, alpha, beta)?;
        let changed = self.history_key != position.table_keys().1;
        if changed && (beta != alpha + 1 || !position.history_disjoint(self.visited)) {
            return None;
        }
        Some((value, changed))
    }

    pub(crate) fn cutoff(
        self,
        history_key: u64,
        depth: usize,
        alpha: Value,
        beta: Value,
    ) -> Option<Value> {
        // Scout probes can use deeper bounds. Preserve the requested horizon
        // for wide-window searches, which also construct the principal line.
        let stored = self.depth as usize;
        if self.history_key != history_key
            || stored < depth
            || (stored > depth && beta != alpha + 1)
        {
            return None;
        }
        // An in-window exact hit still needs its continuation for the PV.
        if (self.bound != Bound::Upper && self.value >= beta)
            || (self.bound != Bound::Lower && self.value <= alpha)
        {
            Some(self.value)
        } else {
            None
        }
    }
}

/// Static scores depend on the position and evaluator alone. Keep these
/// entries separate so quiescence probes cannot evict deep search bounds.
#[derive(Default)]
pub(crate) struct EvalTable {
    entries: Vec<Option<(u64, Value)>>,
}

impl EvalTable {
    pub(crate) fn get_or_evaluate(
        &mut self,
        key: u64,
        slots: usize,
        evaluate: impl FnOnce() -> Value,
    ) -> Value {
        if self.entries.is_empty() {
            debug_assert!(slots.is_power_of_two());
            self.entries.resize(slots, None);
        }
        let index = key as usize & (self.entries.len() - 1);
        let slot = &mut self.entries[index];
        if let Some((stored, value)) = *slot {
            if stored == key {
                return value;
            }
        }
        let value = evaluate();
        *slot = Some((key, value));
        value
    }
}

pub(crate) struct Table {
    entries: Vec<Option<Entry>>,
    occupied: usize,
}

impl Table {
    pub(crate) fn new() -> Self {
        Self::with_slots(SLOTS)
    }
    pub(crate) fn with_slots(slots: usize) -> Self {
        assert!(slots.is_power_of_two());
        Self {
            entries: vec![None; slots],
            occupied: 0,
        }
    }

    /// Fraction of occupied slots, in parts per thousand.
    pub(crate) fn hashfull(&self) -> usize {
        self.occupied * 1000 / self.entries.len()
    }

    pub(crate) fn probe(&self, key: u64) -> Option<Entry> {
        self.entries[key as usize & (self.entries.len() - 1)].filter(|entry| entry.key == key)
    }

    pub(crate) fn store(&mut self, entry: Entry) {
        let mask = self.entries.len() - 1;
        let slot = &mut self.entries[entry.key as usize & mask];
        if let Some(old) = slot {
            if old.depth > entry.depth
                || (old.key == entry.key
                    && old.history_key == entry.history_key
                    && old.depth == entry.depth
                    && old.bound == Bound::Exact)
            {
                return;
            }
        } else {
            self.occupied += 1;
        }
        *slot = Some(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_evaluations_check_the_full_position_key() {
        let mut cache = EvalTable::default();
        assert_eq!(cache.get_or_evaluate(0, 2, || 15), 15);
        assert_eq!(cache.get_or_evaluate(0, 2, || panic!()), 15);
        assert_eq!(cache.get_or_evaluate(2, 2, || -4), -4);
        assert_eq!(cache.get_or_evaluate(0, 2, || 15), 15);
    }

    #[test]
    fn deeper_bounds_only_cut_matching_history_scout_probes() {
        let lower = Entry::new(7, 9, 4, 1, 20, 10, 20);
        let upper = Entry::new(7, 9, 4, 1, 10, 10, 20);
        assert_eq!(lower.cutoff(9, 2, 19, 20), Some(20));
        assert_eq!(upper.cutoff(9, 2, 10, 11), Some(10));
        assert_eq!(upper.cutoff(9, 2, 8, 9), None);
        assert_eq!(lower.cutoff(8, 2, 19, 20), None);
        assert_eq!(lower.cutoff(9, 2, 18, 20), None);
        assert_eq!(lower.cutoff(9, 5, 19, 20), None);
    }

    #[test]
    fn only_matching_depth_and_proven_bounds_cut_off() {
        let upper = Entry::new(7, 0, 4, 1, 10, 10, 20);
        let lower = Entry::new(7, 0, 4, 1, 20, 10, 20);
        let exact = Entry::new(7, 0, 4, 1, 15, 10, 20);
        assert_eq!(upper.cutoff(0, 4, 10, 20), Some(10));
        assert_eq!(upper.cutoff(0, 4, 0, 10), None);
        assert_eq!(lower.cutoff(0, 4, 10, 20), Some(20));
        assert_eq!(lower.cutoff(0, 4, 20, 30), None);
        assert_eq!(exact.cutoff(1, 4, 0, 15), None);
        assert_eq!(exact.cutoff(0, 4, 0, 15), Some(15));
        assert_eq!(exact.cutoff(0, 4, 15, 20), Some(15));
        assert_eq!(exact.cutoff(0, 4, 10, 20), None);
        assert_eq!(exact.cutoff(0, 3, 0, 15), None);
        assert_eq!(exact.cutoff(0, 5, 0, 15), None);
    }

    #[test]
    fn collisions_check_the_full_key_and_keep_deeper_entries() {
        let mut table = Table::new();
        let other = SLOTS as u64;
        assert!(table.probe(0).is_none());
        table.store(Entry::new(0, 0, 3, 1, 5, 0, 10));
        assert!(table.probe(other).is_none());
        table.store(Entry::new(other, 0, 2, 2, 5, 0, 10));
        table.store(Entry::new(0, 0, 3, 3, 10, 0, 10));
        assert_eq!(table.probe(0).unwrap().mv, 1);
        table.store(Entry::new(other, 0, 4, 4, 5, 0, 10));
        assert_eq!(table.probe(other).unwrap().mv, 4);
        assert!(table.probe(0).is_none());
        assert_eq!(table.occupied, 1);
    }
}
