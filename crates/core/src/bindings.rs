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

use manifold_vocab::{Key, KeyCode, NamedKey};

use crate::Intent;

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
/// for itself. There is no config yet; it will override suggestions in
/// `assign`.
#[derive(Debug, Clone, Default)]
pub struct Bindings {
    reserved: HashSet<Key>,
    /// Keys a suggestion currently holds on the top Layer.
    assigned: HashSet<Key>,
}

impl Bindings {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `key` means one thing everywhere (§1.1), so nothing else may
    /// have it.
    pub fn is_fixed(key: &Key) -> bool {
        fixed_binding(key).is_some()
    }

    /// Declares a key a Frontend needs for its own purposes — an escape
    /// hatch, not an action (§9.5's example: a terminal Frontend that
    /// already uses a chord for something else). Core resolves suggested
    /// bindings around a reservation rather than assigning over it. A
    /// reservation cannot displace a fixed §1.1 binding.
    pub fn reserve(&mut self, key: Key) {
        self.reserved.insert(key);
    }

    /// Gives each suggestion its preferred key if that key is free, in the
    /// order offered (§9.5). A fixed or reserved key is never taken, and of two
    /// suggestions wanting one key the first has it; a suggestion that loses
    /// gets no binding. Returns what was bound and replaces the previous
    /// assignment.
    pub fn assign<T>(&mut self, suggestions: impl IntoIterator<Item = (Key, T)>) -> Vec<(Key, T)> {
        self.assigned.clear();
        suggestions
            .into_iter()
            .filter(|(key, _)| {
                fixed_binding(key).is_none()
                    && !self.reserved.contains(key)
                    && self.assigned.insert(*key)
            })
            .collect()
    }

    /// What `key` means (§9.5). `None` is not an error — an unbound key,
    /// or a non-fixed key its own Frontend reserved, is a legitimate
    /// answer, and the caller's job is to do nothing, not to report a
    /// failure.
    pub fn resolve(&self, key: Key) -> Option<Intent> {
        fixed_binding(&key).or_else(|| {
            self.assigned
                .contains(&key)
                .then_some(Intent::Shortcut(key))
        })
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

    #[test]
    fn a_suggestion_takes_only_a_free_key() {
        let mut bindings = Bindings::new();
        let wanted = Key::char('p').with_control();
        let reserved = Key::char('n').with_control();
        bindings.reserve(reserved);

        let bound = bindings.assign([
            (Key::char('a').with_control(), "fixed"),
            (Key::char('p'), "typing"),
            (reserved, "reserved"),
            (wanted, "first"),
            (wanted, "second"),
        ]);

        assert_eq!(bound, [(wanted, "first")]);
        assert_eq!(bindings.resolve(wanted), Some(Intent::Shortcut(wanted)));
        assert_eq!(bindings.resolve(reserved), None);
    }
}
