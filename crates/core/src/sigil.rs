//! Core's shared sigil grammar (§12). A registered sigil selects a set of
//! answerers; answerers receive only the partial token they must answer.

use manifold_provider::SigilCandidate;

pub(crate) type SigilAnswerer = fn(&str) -> Vec<SigilCandidate>;

pub(crate) struct Sigil {
    character: char,
    answerers: Vec<SigilAnswerer>,
}

impl Sigil {
    pub(crate) fn new(character: char, answerers: Vec<SigilAnswerer>) -> Self {
        Self {
            character,
            answerers,
        }
    }

    fn answers(&self) -> Vec<SigilAnswerer> {
        self.answerers.clone()
    }
}

/// A registered sigil at the start of the current, un-tokenised tail. A space
/// immediately after it deliberately makes the whole tail literal (§12).
pub(crate) fn lex<'a>(tail: &'a str, sigils: &[Sigil]) -> Option<(&'a str, Vec<SigilAnswerer>)> {
    let mut characters = tail.chars();
    let character = characters.next()?;
    if characters.next() == Some(' ') {
        return None;
    }
    let sigil = sigils.iter().find(|sigil| sigil.character == character)?;
    Some((&tail[character.len_utf8()..], sigil.answers()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(_: &str) -> Vec<SigilCandidate> {
        Vec::new()
    }

    fn second(_: &str) -> Vec<SigilCandidate> {
        Vec::new()
    }

    #[test]
    fn registered_sigil_is_lexed_but_an_unregistered_character_is_not() {
        let sigils = vec![Sigil::new(':', vec![first])];

        let (partial, _) = lex(":quit", &sigils).expect("colon is registered");
        assert_eq!(partial, "quit");
        assert!(lex("@scope", &sigils).is_none());
    }

    #[test]
    fn a_space_after_a_sigil_makes_the_token_literal() {
        let sigils = vec![Sigil::new(':', vec![first])];

        assert!(lex(": literal", &sigils).is_none());
    }

    #[test]
    fn a_sigil_keeps_all_of_its_answerers() {
        let sigils = vec![Sigil::new(':', vec![first, second])];

        let (_, answerers) = lex(":", &sigils).expect("colon is registered");
        assert_eq!(answerers.len(), 2);
    }
}
