//! The binding table (§9.5): Core's own neutral key vocabulary, and the
//! mapping from a `Key` to what it means.
//!
//! §1.1 requires that every key mean one thing everywhere, and that a
//! key's meaning never depend on what a Provider declared. If a Frontend
//! decided bindings itself, that guarantee would only hold by accident —
//! each Frontend would have to independently arrive at the same seven
//! bindings, and a Wayland Frontend with different event types would have
//! no shared vocabulary to arrive at them in. So Core defines `Key`
//! (never `crossterm`'s type, never any other Frontend's) and each
//! Frontend translates its own events into it at the edge — the same
//! shape as `Intent`: Core owns the vocabulary, Frontends translate.
//!
//! Kept minimal on purpose: the named keys below, a `char`, and a control
//! modifier are everything a current consumer reads. Nothing here exists
//! for a key no binding yet uses.

use std::collections::HashSet;

use crate::Intent;

/// The named keys §1.1 assigns a fixed meaning to. Deliberately not a
/// general "any terminal key" enum — function keys, media keys and
/// anything else without a current consumer are left out (task
/// constraints), and adding one is adding a binding, not just a variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCode {
    Named(NamedKey),
    Char(char),
}

/// Only Control exists because only one binding (`ToggleSelection`,
/// below) currently reads a modifier. Shift and Alt are not represented —
/// there is nothing yet for either to mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    pub control: bool,
}

/// A neutral key press (§1.1, §9.5): a code plus its modifiers. A
/// Frontend builds one of these from whatever event type its own input
/// library hands it, and asks Core what it means — Core never learns
/// what that library was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

/// §1.1's bindings. **Fixed, not suggested** — §1.1 states these
/// meanings hold everywhere and never depend on what a Provider
/// declared, so nothing in this table is displaced by a suggestion or a
/// config override (neither exists yet; see `Bindings::resolve`).
///
/// Selection toggle is the one binding §1.1 does not name a key for —
/// §4.4 only says it must be a Core binding. This picks Ctrl+Space:
/// plain Space is already Entry text input, and Ctrl+Space is what
/// `frontends/raw` used before this table existed, so the key the user
/// already has does not change.
///
/// Ctrl+A is `ShowActions` (§4.4, §9.1, §11.2), for the same reason:
/// §4.4's action-Layer fallback only fires when a Subject's kind has no
/// default, which makes every other action on a Subject that *does* have
/// one unreachable by key. This key choice is provisional — recorded here
/// because the binding table is where it lives, not promoted into §1.1
/// yet. Was Ctrl+Enter; moved here for testing, since Ctrl+Enter and
/// plain Enter are the same byte (`0x0D`) on any terminal that does not
/// speak the Kitty keyboard protocol, so most terminals cannot send the
/// two apart.
fn fixed_binding(key: &Key) -> Option<Intent> {
    if key.modifiers.control {
        return match key.code {
            KeyCode::Char(' ') => Some(Intent::ToggleSelection),
            KeyCode::Char('a') => Some(Intent::ShowActions),
            _ => None,
        };
    }

    match key.code {
        KeyCode::Named(NamedKey::Down) => Some(Intent::CursorDown),
        KeyCode::Named(NamedKey::Up) => Some(Intent::CursorUp),
        KeyCode::Named(NamedKey::Left) => Some(Intent::TextCursorLeft),
        KeyCode::Named(NamedKey::Right) => Some(Intent::TextCursorRight),
        KeyCode::Named(NamedKey::Enter) => Some(Intent::Activate),
        KeyCode::Named(NamedKey::Escape) => Some(Intent::Back),
        KeyCode::Named(NamedKey::Tab) => Some(Intent::Complete),
        KeyCode::Named(NamedKey::Backspace) => Some(Intent::DeleteBackward),
        KeyCode::Char(c) => Some(Intent::Insert(c)),
    }
}

/// Core's binding table (§9.5): the fixed §1.1 bindings, followed by
/// suggested bindings resolved against whatever a Frontend has reserved
/// for itself. Holds no suggestions yet
/// — no action is bindable, so there is nothing for an Adapter to
/// propose a key for — and no config, which does not exist. Both are
/// noted at the point they will enter, in `resolve` below, rather than
/// stubbed out ahead of having anything to resolve against.
#[derive(Debug, Clone, Default)]
pub struct Bindings {
    reserved: HashSet<Key>,
}

impl Bindings {
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares a key a Frontend needs for its own purposes — an escape
    /// hatch, not an action (§9.5's example: a terminal Frontend that
    /// already uses a chord for something else). Core resolves suggested
    /// bindings around a reservation rather than assigning over it. A
    /// reservation cannot displace a fixed §1.1 binding.
    ///
    /// With no suggestions yet, nothing is actually being displaced —
    /// this is currently meaningful only for a Frontend's own escape
    /// hatches, not for resolving a collision with an Adapter's
    /// suggested key.
    pub fn reserve(&mut self, key: Key) {
        self.reserved.insert(key);
    }

    /// What `key` means (§9.5). `None` is not an error — an unbound key,
    /// or a non-fixed key its own Frontend reserved, is a legitimate
    /// answer, and the caller's job is to do nothing, not to report a
    /// failure.
    ///
    /// Once actions are bindable, an Adapter's suggestion (an action id
    /// and a preferred key, per §9.5) is resolved here: after the fixed
    /// table — §1.1's bindings are not suggestions and neither a
    /// suggestion nor a reservation may shadow one — and before falling
    /// through to `None`, against both config and `self.reserved`.
    pub fn resolve(&self, key: Key) -> Option<Intent> {
        if let Some(intent) = fixed_binding(&key) {
            return Some(intent);
        }

        if self.reserved.contains(&key) {
            return None;
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_key_resolves_to_the_expected_intent() {
        let bindings = Bindings::new();

        assert_eq!(
            bindings.resolve(Key::named(NamedKey::Down)),
            Some(Intent::CursorDown)
        );
        assert_eq!(
            bindings.resolve(Key::char(' ').with_control()),
            Some(Intent::ToggleSelection)
        );
        assert_eq!(
            bindings.resolve(Key::char('a').with_control()),
            Some(Intent::ShowActions)
        );
    }

    #[test]
    fn an_unbound_key_resolves_to_nothing_and_is_not_an_error() {
        let bindings = Bindings::new();

        // Control held with any character but Space or 'a' names nothing
        // in the fixed table.
        assert_eq!(bindings.resolve(Key::char('x').with_control()), None);
    }

    #[test]
    fn reserving_a_fixed_key_does_not_displace_its_intent() {
        let mut bindings = Bindings::new();
        let key = Key::named(NamedKey::Down);

        assert_eq!(bindings.resolve(key), Some(Intent::CursorDown));

        bindings.reserve(key);
        assert_eq!(bindings.resolve(key), Some(Intent::CursorDown));
    }
}
