//! Canonical keyboard chord representation (see ALGORITHMS.md §1.1).

/// Modifier bitmask. Order-independent by construction.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const CTRL: Self = Self(0b0000_0001);
    pub const ALT: Self = Self(0b0000_0010);
    pub const SHIFT: Self = Self(0b0000_0100);
    pub const WIN: Self = Self(0b0000_1000);
    pub const ALTGR: Self = Self(0b0001_0000);

    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// Logical key code: layout-normalized, independent of CapsLock.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct KeyCode(pub u16);

impl KeyCode {
    pub const ENTER: Self = Self(0x0101);
    pub const ESCAPE: Self = Self(0x0102);
    pub const TAB: Self = Self(0x0103);
    pub const SPACE: Self = Self(0x0104);
    pub const BACKSPACE: Self = Self(0x0105);
    pub const DELETE: Self = Self(0x0106);
    pub const INSERT: Self = Self(0x0107);
    pub const HOME: Self = Self(0x0110);
    pub const END: Self = Self(0x0111);
    pub const PAGE_UP: Self = Self(0x0112);
    pub const PAGE_DOWN: Self = Self(0x0113);
    pub const ARROW_UP: Self = Self(0x0114);
    pub const ARROW_DOWN: Self = Self(0x0115);
    pub const ARROW_LEFT: Self = Self(0x0116);
    pub const ARROW_RIGHT: Self = Self(0x0117);
    pub const NUMPAD_ADD: Self = Self(0x012A);
    pub const NUMPAD_SUB: Self = Self(0x012B);
    pub const NUMPAD_MUL: Self = Self(0x012C);
    pub const NUMPAD_DIV: Self = Self(0x012D);
    pub const NUMPAD_DECIMAL: Self = Self(0x012E);
    pub const F1: Self = Self(0x0130);
}

/// Deterministic packed identifier: 8 bits modifiers + 16 bits key.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ChordId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Chord {
    pub mods: Modifiers,
    pub key: KeyCode,
}

impl Chord {
    #[must_use]
    pub const fn new(mods: Modifiers, key: KeyCode) -> Self {
        Self { mods, key }
    }

    /// Packing must be stable across releases: it is used as a hash key and in caches.
    #[must_use]
    pub const fn id(self) -> ChordId {
        ChordId(((self.mods.bits() as u32) << 16) | (self.key.0 as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K1: KeyCode = KeyCode(0x31); // '1'

    #[test]
    fn modifier_order_does_not_matter() {
        let a = Chord::new(Modifiers::CTRL.union(Modifiers::ALT), K1);
        let b = Chord::new(Modifiers::ALT.union(Modifiers::CTRL), K1);
        assert_eq!(a.id(), b.id());
    }

    #[test]
    fn different_modifiers_yield_different_ids() {
        let ctrl = Chord::new(Modifiers::CTRL, K1);
        let ctrl_alt = Chord::new(Modifiers::CTRL.union(Modifiers::ALT), K1);
        assert_ne!(ctrl.id(), ctrl_alt.id());
    }

    #[test]
    fn packing_is_injective_for_common_range() {
        let mut seen = std::collections::HashSet::new();
        for m in 0u8..32 {
            for k in 0u16..512 {
                assert!(seen.insert(Chord::new(Modifiers(m), KeyCode(k)).id().0));
            }
        }
    }

    #[test]
    fn contains_is_subset_semantics() {
        let both = Modifiers::CTRL.union(Modifiers::SHIFT);
        assert!(both.contains(Modifiers::CTRL));
        assert!(!Modifiers::CTRL.contains(both));
    }
}
