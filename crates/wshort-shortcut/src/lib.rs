//! Shortcut index, matching and conflict detection (see ALGORITHMS.md §1.3-§1.4).
//!
//! Platform input (WH_KEYBOARD_LL) will live in `wshort-input-win` (belum dibuat);
//! this crate stays pure.

pub mod parse;

use std::collections::HashMap;

use wshort_domain::{Chord, ChordId};

pub use parse::{format_chord, parse_chord, ChordParseError};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BindingId(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub id: BindingId,
    pub chord: Chord,
    pub command: String,
    pub priority: i16,
}

/// O(1) average lookup index. Duplicates are kept so conflicts can be reported.
#[derive(Default, Debug)]
pub struct ShortcutIndex {
    by_chord: HashMap<ChordId, Vec<Binding>>,
}

impl ShortcutIndex {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, binding: Binding) {
        self.by_chord
            .entry(binding.chord.id())
            .or_default()
            .push(binding);
    }

    #[must_use]
    pub fn lookup(&self, chord: Chord) -> &[Binding] {
        self.by_chord.get(&chord.id()).map_or(&[], Vec::as_slice)
    }

    /// Highest priority wins; ties are broken by binding id for determinism.
    #[must_use]
    pub fn resolve(&self, chord: Chord) -> Option<&Binding> {
        self.lookup(chord)
            .iter()
            .max_by(|a, b| a.priority.cmp(&b.priority).then_with(|| b.id.cmp(&a.id)))
    }

    /// Chords bound more than once.
    #[must_use]
    pub fn duplicates(&self) -> Vec<(ChordId, Vec<&Binding>)> {
        self.by_chord
            .iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|(k, v)| (*k, v.iter().collect()))
            .collect()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.by_chord.values().map(Vec::len).sum()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_chord.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wshort_domain::{KeyCode, Modifiers};

    fn chord(mods: Modifiers, k: u16) -> Chord {
        Chord::new(mods, KeyCode(k))
    }

    fn binding(id: &str, c: Chord, prio: i16) -> Binding {
        Binding {
            id: BindingId(id.to_string()),
            chord: c,
            command: "format.heading1".to_string(),
            priority: prio,
        }
    }

    #[test]
    fn lookup_is_exact() {
        let c = chord(Modifiers::CTRL.union(Modifiers::ALT), 0x31);
        let mut idx = ShortcutIndex::new();
        idx.insert(binding("a", c, 0));
        assert_eq!(idx.lookup(c).len(), 1);
        assert!(idx.lookup(chord(Modifiers::CTRL, 0x31)).is_empty());
    }

    #[test]
    fn duplicates_are_detected() {
        let c = chord(Modifiers::CTRL, 0x42);
        let mut idx = ShortcutIndex::new();
        idx.insert(binding("a", c, 0));
        idx.insert(binding("b", c, 0));
        assert_eq!(idx.duplicates().len(), 1);
        assert_eq!(idx.len(), 2);
    }

    #[test]
    fn higher_priority_wins_deterministically() {
        let c = chord(Modifiers::CTRL, 0x42);
        let mut idx = ShortcutIndex::new();
        idx.insert(binding("user", c, 10));
        idx.insert(binding("plugin", c, 0));
        assert_eq!(idx.resolve(c).map(|b| b.id.0.as_str()), Some("user"));
    }

    #[test]
    fn tie_break_is_stable() {
        let c = chord(Modifiers::CTRL, 0x42);
        let mut idx = ShortcutIndex::new();
        idx.insert(binding("a", c, 0));
        idx.insert(binding("b", c, 0));
        assert_eq!(idx.resolve(c).map(|b| b.id.0.as_str()), Some("a"));
    }
}
