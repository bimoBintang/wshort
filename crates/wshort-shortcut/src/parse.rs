//! Chord string parsing and formatting (see docs/ALGORITHMS.md §1.1.4).
//!
//! The string form is for humans only: identity is `Chord::id()`.

use std::fmt;

use wshort_domain::{Chord, KeyCode, Modifiers};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChordParseError {
    Empty,
    EmptyPart,
    UnknownModifier(String),
    DuplicateModifier(String),
    UnknownKey(String),
    NoModifier,
    AmbiguousAltGr,
    TooManyParts(usize),
}

impl fmt::Display for ChordParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "shortcut is empty"),
            Self::EmptyPart => write!(f, "shortcut contains an empty part (e.g. 'Ctrl++A')"),
            Self::UnknownModifier(m) => write!(f, "unknown modifier '{m}'"),
            Self::DuplicateModifier(m) => write!(f, "modifier '{m}' appears more than once"),
            Self::UnknownKey(k) => write!(f, "unknown key '{k}'"),
            Self::NoModifier => {
                write!(
                    f,
                    "shortcut must include at least one modifier (Ctrl/Alt/Shift/Win)"
                )
            }
            Self::AmbiguousAltGr => {
                write!(
                    f,
                    "AltGr already means Ctrl+Alt; do not combine it with Ctrl or Alt"
                )
            }
            Self::TooManyParts(n) => write!(f, "shortcut has {n} parts; maximum is 6"),
        }
    }
}

impl std::error::Error for ChordParseError {}

/// Parse `"ctrl+alt+1"`, `"Ctrl + Shift + F5"`, `"Win+Space"`.
pub fn parse_chord(input: &str) -> Result<Chord, ChordParseError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ChordParseError::Empty);
    }

    let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    if parts.len() > 6 {
        return Err(ChordParseError::TooManyParts(parts.len()));
    }
    if parts.iter().any(|p| p.is_empty()) {
        return Err(ChordParseError::EmptyPart);
    }

    let mut mods = Modifiers::empty();
    let mut key: Option<KeyCode> = None;

    for (idx, part) in parts.iter().enumerate() {
        let lower = part.to_ascii_lowercase();
        if let Some(m) = modifier_of(&lower) {
            if mods.contains(m) {
                return Err(ChordParseError::DuplicateModifier(lower));
            }
            mods = mods.union(m);
            continue;
        }

        // A non-modifier must be the last part: "Ctrl+1+A" is a typo, not a chord.
        if idx + 1 != parts.len() {
            return Err(ChordParseError::UnknownModifier(lower));
        }
        key = Some(parse_key(part)?);
    }

    if mods.contains(Modifiers::ALTGR)
        && (mods.contains(Modifiers::CTRL) || mods.contains(Modifiers::ALT))
    {
        return Err(ChordParseError::AmbiguousAltGr);
    }
    if mods == Modifiers::empty() {
        return Err(ChordParseError::NoModifier);
    }

    let key = key.ok_or(ChordParseError::NoModifier)?;
    Ok(Chord::new(mods, key))
}

fn modifier_of(lower: &str) -> Option<Modifiers> {
    match lower {
        "ctrl" | "control" | "ctl" => Some(Modifiers::CTRL),
        "alt" => Some(Modifiers::ALT),
        "shift" => Some(Modifiers::SHIFT),
        "win" | "meta" | "super" | "cmd" | "command" => Some(Modifiers::WIN),
        "altgr" | "alt-gr" => Some(Modifiers::ALTGR),
        _ => None,
    }
}

fn parse_key(part: &str) -> Result<KeyCode, ChordParseError> {
    if let Some(k) = named_key(&part.to_ascii_lowercase()) {
        return Ok(k);
    }

    let mut chars = part.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphanumeric() {
            return Ok(KeyCode(c.to_ascii_uppercase() as u16));
        }
        if c.is_ascii_punctuation() {
            return Ok(KeyCode(c as u16));
        }
    }

    Err(ChordParseError::UnknownKey(part.to_string()))
}

fn named_key(lower: &str) -> Option<KeyCode> {
    let k = match lower {
        "enter" | "return" => KeyCode::ENTER,
        "esc" | "escape" => KeyCode::ESCAPE,
        "tab" => KeyCode::TAB,
        "space" | "spc" => KeyCode::SPACE,
        "backspace" | "bksp" => KeyCode::BACKSPACE,
        "delete" | "del" => KeyCode::DELETE,
        "insert" | "ins" => KeyCode::INSERT,
        "home" => KeyCode::HOME,
        "end" => KeyCode::END,
        "pageup" | "pgup" => KeyCode::PAGE_UP,
        "pagedown" | "pgdn" => KeyCode::PAGE_DOWN,
        "up" | "arrowup" => KeyCode::ARROW_UP,
        "down" | "arrowdown" => KeyCode::ARROW_DOWN,
        "left" | "arrowleft" => KeyCode::ARROW_LEFT,
        "right" | "arrowright" => KeyCode::ARROW_RIGHT,
        "numpadadd" | "numpad+" => KeyCode::NUMPAD_ADD,
        "numpadsub" | "numpad-" => KeyCode::NUMPAD_SUB,
        "numpadmul" | "numpad*" => KeyCode::NUMPAD_MUL,
        "numpaddiv" | "numpad/" => KeyCode::NUMPAD_DIV,
        "numpaddecimal" | "numpad." => KeyCode::NUMPAD_DECIMAL,
        _ => {
            if let Some(rest) = lower.strip_prefix("numpad") {
                if rest.len() == 1 {
                    let c = rest.chars().next()?;
                    if c.is_ascii_digit() {
                        return Some(KeyCode(0x0120 + (c as u16 - '0' as u16)));
                    }
                }
            }
            if let Some(rest) = lower.strip_prefix('f') {
                if let Ok(n) = rest.parse::<u16>() {
                    if (1..=24).contains(&n) {
                        return Some(KeyCode(KeyCode::F1.0 + n - 1));
                    }
                }
            }
            return None;
        }
    };
    Some(k)
}

/// Canonical display form: `Ctrl+Alt+Shift+Win+AltGr+Key`.
#[must_use]
pub fn format_chord(chord: Chord) -> String {
    let mut out = String::new();
    for (bit, label) in [
        (Modifiers::CTRL, "Ctrl"),
        (Modifiers::ALT, "Alt"),
        (Modifiers::SHIFT, "Shift"),
        (Modifiers::WIN, "Win"),
        (Modifiers::ALTGR, "AltGr"),
    ] {
        if chord.mods.contains(bit) {
            if !out.is_empty() {
                out.push('+');
            }
            out.push_str(label);
        }
    }
    if !out.is_empty() {
        out.push('+');
    }
    out.push_str(&key_label(chord.key));
    out
}

fn key_label(key: KeyCode) -> String {
    if let Some(name) = reverse_named(key) {
        return name.to_string();
    }
    match u8::try_from(key.0) {
        Ok(byte) if byte.is_ascii_graphic() || byte == b' ' => (byte as char).to_string(),
        _ => format!("0x{:04X}", key.0),
    }
}

fn reverse_named(key: KeyCode) -> Option<&'static str> {
    let n = match key {
        KeyCode::ENTER => "Enter",
        KeyCode::ESCAPE => "Esc",
        KeyCode::TAB => "Tab",
        KeyCode::SPACE => "Space",
        KeyCode::BACKSPACE => "Backspace",
        KeyCode::DELETE => "Delete",
        KeyCode::INSERT => "Insert",
        KeyCode::HOME => "Home",
        KeyCode::END => "End",
        KeyCode::PAGE_UP => "PageUp",
        KeyCode::PAGE_DOWN => "PageDown",
        KeyCode::ARROW_UP => "Up",
        KeyCode::ARROW_DOWN => "Down",
        KeyCode::ARROW_LEFT => "Left",
        KeyCode::ARROW_RIGHT => "Right",
        KeyCode::NUMPAD_ADD => "NumpadAdd",
        KeyCode::NUMPAD_SUB => "NumpadSub",
        KeyCode::NUMPAD_MUL => "NumpadMul",
        KeyCode::NUMPAD_DIV => "NumpadDiv",
        KeyCode::NUMPAD_DECIMAL => "NumpadDecimal",
        _ => {
            let v = key.0;
            if (0x0130..=0x0147).contains(&v) {
                return Some(F_NAMES[(v - 0x0130) as usize]);
            }
            if (0x0120..=0x0129).contains(&v) {
                return Some(NUMPAD_DIGITS[(v - 0x0120) as usize]);
            }
            return None;
        }
    };
    Some(n)
}

static F_NAMES: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

static NUMPAD_DIGITS: [&str; 10] = [
    "Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7",
    "Numpad8", "Numpad9",
];

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn modifier_order_is_irrelevant() {
        assert_eq!(
            parse_chord("ctrl+alt+1").unwrap(),
            parse_chord("Alt+Ctrl+1").unwrap()
        );
    }

    #[test]
    fn case_and_spaces_are_ignored() {
        assert_eq!(
            parse_chord("CTRL + SHIFT + f5").unwrap(),
            parse_chord("ctrl+shift+F5").unwrap()
        );
    }

    #[test]
    fn parses_named_and_punctuation_keys() {
        assert_eq!(
            parse_chord("Ctrl+PageDown").unwrap().key,
            KeyCode::PAGE_DOWN
        );
        assert_eq!(parse_chord("Ctrl+;").unwrap().key, KeyCode(';' as u16));
        assert_eq!(parse_chord("Ctrl+Numpad7").unwrap().key, KeyCode(0x0127));
        assert_eq!(parse_chord("Ctrl+F24").unwrap().key, KeyCode(0x0147));
    }

    #[test]
    fn rejects_bare_keys() {
        assert_eq!(parse_chord("a"), Err(ChordParseError::NoModifier));
        assert_eq!(parse_chord("F5"), Err(ChordParseError::NoModifier));
    }

    #[test]
    fn rejects_duplicate_modifier() {
        assert_eq!(
            parse_chord("Ctrl+Ctrl+A"),
            Err(ChordParseError::DuplicateModifier("ctrl".into()))
        );
    }

    #[test]
    fn rejects_unknown_key() {
        assert!(matches!(
            parse_chord("Ctrl+Banana"),
            Err(ChordParseError::UnknownKey(_))
        ));
    }

    #[test]
    fn rejects_modifier_after_key() {
        assert!(matches!(
            parse_chord("Ctrl+A+Shift"),
            Err(ChordParseError::UnknownModifier(_))
        ));
    }

    #[test]
    fn rejects_altgr_with_ctrl() {
        assert_eq!(
            parse_chord("Ctrl+AltGr+Q"),
            Err(ChordParseError::AmbiguousAltGr)
        );
    }

    #[test]
    fn format_round_trips_for_supported_chords() {
        for s in [
            "Ctrl+Alt+1",
            "Ctrl+Shift+F5",
            "Win+Space",
            "Ctrl+Alt+Shift+Delete",
            "Alt+PageUp",
            "Ctrl+;",
        ] {
            let parsed = parse_chord(s).unwrap();
            let formatted = format_chord(parsed);
            assert_eq!(
                parse_chord(&formatted).unwrap(),
                parsed,
                "round-trip failed for {s}"
            );
        }
    }

    #[test]
    fn format_is_canonical_regardless_of_input_order() {
        assert_eq!(
            format_chord(parse_chord("shift+ctrl+alt+1").unwrap()),
            "Ctrl+Alt+Shift+1"
        );
    }
}
