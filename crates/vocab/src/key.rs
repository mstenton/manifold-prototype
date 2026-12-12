//! The neutral key vocabulary (§1.1, §9.5). It lives here, not in Core, so
//! that an Adapter can say which key it would like without depending on Core.
//! What a key *means* stays Core's.

use std::fmt;

/// The named keys §1.1 assigns a fixed meaning to. Deliberately not a
/// general "any terminal key" enum — function keys, media keys and
/// anything else without a current consumer are left out (task
/// constraints), and adding one is adding a binding, not just a variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum NamedKey {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
    Tab,
    Backspace,
}

/// What was pressed, before modifiers: one of the named keys above, or a
/// character (`Insert`'s payload and everything else typed into the
/// Entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum KeyCode {
    Named(NamedKey),
    Char(char),
}

/// Only Control exists because only one binding (`ToggleSelection`,
/// below) currently reads a modifier. Shift and Alt are not represented —
/// there is nothing yet for either to mean.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct Modifiers {
    pub control: bool,
}

/// A neutral key press (§1.1, §9.5): a code plus its modifiers. A
/// Frontend builds one of these from whatever event type its own input
/// library hands it, and asks Core what it means — Core never learns
/// what that library was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Key {
    pub code: KeyCode,
    pub modifiers: Modifiers,
}

impl Key {
    pub fn named(named: NamedKey) -> Self {
        Self {
            code: KeyCode::Named(named),
            modifiers: Modifiers::default(),
        }
    }

    pub fn char(c: char) -> Self {
        Self {
            code: KeyCode::Char(c),
            modifiers: Modifiers::default(),
        }
    }

    /// Returns this key with the control modifier set, e.g.
    /// `Key::char(' ').with_control()` for the selection-toggle chord
    /// below.
    pub fn with_control(mut self) -> Self {
        self.modifiers.control = true;
        self
    }
}

/// The text form, which every Frontend can show (§10.4).
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.modifiers.control {
            f.write_str("Ctrl+")?;
        }
        match self.code {
            KeyCode::Char(' ') => f.write_str("Space"),
            KeyCode::Char(c) => write!(f, "{}", c.to_uppercase()),
            KeyCode::Named(named) => write!(f, "{named:?}"),
        }
    }
}
