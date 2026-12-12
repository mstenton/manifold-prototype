//! Saved searches: a query kept as text and read back later (§12).
//!
//! A query being typed and a query being read from a file are the same
//! grammar and differ in one thing, which is when a token counts as
//! *committed*. Typing commits a token by moving the cursor past it, because
//! the one under the cursor is still being written. Text that is already
//! complete has no cursor, so here **every complete token is committed**, as if
//! it had been typed with a space after it.
//!
//! What typing forgives, a saved search must not. A token that does not
//! resolve while typing is just text and the user sees it; in a file nobody is
//! watching, a `#lua` that quietly became the word "#lua" would search for the
//! wrong thing and say nothing. So an unresolved token is a problem, reported
//! with the reason, and a saved search that has any problem is not run.
//!
//! The same goes for a Modifier that is *opaque*, one with no `Meaning`. Core
//! cannot say what it asks, only its Provider can, and a Provider may change
//! what it asks between one release and the next. A saved search that used it
//! would mean something different later with nothing to show for it. A
//! declarative Modifier is data Core composes the same way every time. Typed
//! live, an opaque Modifier still works as it did.

use manifold_vocab::{ModifierId, QUERY_ATTRIBUTE};

use super::*;

/// A query read from saved text: what to search for, and the Modifiers it
/// asked, in the order it asked them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSearch {
    pub text: String,
    pub modifiers: Vec<ModifierId>,
    /// The Modifier tokens as they were written, in order, which is what
    /// applying the search types back in.
    pub typed: Vec<String>,
}

/// Why a token of saved text cannot be part of a saved search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedProblem {
    pub token: String,
    pub reason: SavedReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedReason {
    /// No Provider offers a Modifier by this name (or its value is not one it
    /// can read). A Provider that is not running looks like this too.
    Unknown,
    /// It takes a value and was given none (`#size` for `#size(>1MB)`).
    NeedsValue,
    /// It has no `Meaning`, so only its Provider knows what it asks.
    Opaque,
    /// A scope or a bang. A saved search is a query, and a scope is a place
    /// the query is asked in; saying where is not part of this yet.
    Scope,
    /// A Control is something to do, not something to ask.
    Control,
}

impl SavedProblem {
    /// The reason in words, for the card that reports it.
    pub fn say(&self) -> String {
        let token = &self.token;
        match self.reason {
            SavedReason::Unknown => format!("{token}: nothing offers this Modifier"),
            SavedReason::NeedsValue => format!("{token}: needs a value in parentheses"),
            SavedReason::Opaque => format!(
                "{token}: only its Provider knows what it asks, so a saved search \
                 could change meaning without notice"
            ),
            SavedReason::Scope => format!("{token}: a scope is not part of a saved search"),
            SavedReason::Control => format!("{token}: a control is not a query"),
        }
    }
}

impl Core {
    /// Reads `text` as a saved search, or says what is wrong with each token
    /// that cannot be one. Nothing here searches.
    pub fn saved_search(&self, text: &str) -> Result<SavedSearch, Vec<SavedProblem>> {
        let mut words = Vec::new();
        let mut modifiers = Vec::new();
        let mut typed = Vec::new();
        let mut problems = Vec::new();
        let mut problem = |token: &str, reason| {
            problems.push(SavedProblem {
                token: token.to_string(),
                reason,
            });
        };
        for token in sigil::tokens(text) {
            // A sigil by itself, or one followed by a space, is the text of the
            // query (`# 1`): the same rule as typing, so it cannot be a problem.
            match token.chars().next() {
                Some('@' | '!') if token.len() > 1 => problem(token, SavedReason::Scope),
                Some(':') if token.len() > 1 => problem(token, SavedReason::Control),
                Some('#') if token.len() > 1 => match self.resolved_modifier(token) {
                    None => problem(
                        token,
                        if self.awaiting_value(token) {
                            SavedReason::NeedsValue
                        } else {
                            SavedReason::Unknown
                        },
                    ),
                    Some(resolved) => {
                        if resolved.iter().all(|id| self.declares_meaning(id)) {
                            modifiers.extend(resolved);
                            typed.push(token.to_string());
                        } else {
                            problem(token, SavedReason::Opaque);
                        }
                    }
                },
                _ => words.push(token),
            }
        }
        if problems.is_empty() {
            Ok(SavedSearch {
                text: words.join(" "),
                modifiers,
                typed,
            })
        } else {
            Err(problems)
        }
    }

    /// Whether `token` is a Modifier that is there but has no value yet.
    fn awaiting_value(&self, token: &str) -> bool {
        self.modifier_candidates(token).is_some_and(|candidates| {
            candidates
                .iter()
                .any(|candidate| candidate.label == token && Self::awaits_value(candidate))
        })
    }

    /// Whether `id` says what it asks as data. A joint Modifier (several
    /// Providers declaring one name) is judged by its first author, as
    /// `conditions_for` does, since every author declared the same request.
    fn declares_meaning(&self, id: &ModifierId) -> bool {
        let own = id
            .members()
            .and_then(|members| members.into_iter().next().map(|(_, own)| own))
            .unwrap_or_else(|| id.clone());
        self.meaning_of(&own).is_some()
    }
}

impl Core {
    /// Makes the Entry `search`: what is typed and committed above the session's
    /// own floor is cleared, each Modifier is committed in order and the words
    /// are left as text. Not pinned, unlike `begin`: this is something the user
    /// chose mid-session and may edit.
    pub(crate) fn apply_saved_search(&mut self, search: &SavedSearch) {
        let _ = self.set_buffer("");
        while self.committed_tokens().len() > self.pinned {
            let before = self.committed_tokens().len();
            self.handle_intent(Intent::DeleteBackward);
            if self.committed_tokens().len() >= before {
                break;
            }
        }
        for token in &search.typed {
            let before = self.committed_tokens().len();
            let _ = self.set_buffer(token);
            self.handle_intent(Intent::Complete);
            if self.committed_tokens().len() == before {
                // It resolved a moment ago and does not now: stop with what
                // there is rather than leave a half-typed token behind.
                let _ = self.set_buffer("");
                return;
            }
        }
        let _ = self.set_buffer(&search.text);
    }

    /// `ApplyQuery` (§12): the query text an Item carries, applied or refused.
    pub(crate) fn apply_query(&mut self, item: &Item) -> Result<(), Unavailable> {
        let Some(Attribute::Text(text)) = item.attributes.get(&AttributeName::new(QUERY_ATTRIBUTE))
        else {
            return Err(Unavailable::NotApplicable);
        };
        let search = self
            .saved_search(text)
            .map_err(|_| Unavailable::NotApplicable)?;
        self.apply_saved_search(&search);
        Ok(())
    }
}
