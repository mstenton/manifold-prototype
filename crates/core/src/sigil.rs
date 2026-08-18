//! Core's shared sigil grammar (§12). A registered sigil selects a set of
//! answerers; answerers receive only the partial token they must answer.

use manifold_provider::SigilCandidate;

pub(crate) type SigilAnswerer = fn(&str) -> Vec<SigilCandidate>;

pub(crate) enum SigilAuthority {
    Core(SigilAnswerer),
    Providers,
    Scopes,
}

pub(crate) struct Sigil {
    character: char,
    answerers: Vec<SigilAuthority>,
}

impl Sigil {
    pub(crate) fn new(character: char, answerers: Vec<SigilAuthority>) -> Self {
        Self {
            character,
            answerers,
        }
    }

    fn answers(&self) -> &[SigilAuthority] {
        &self.answerers
    }
}

/// A registered sigil at the start of the current, un-tokenised tail. A space
/// immediately after it deliberately makes the whole tail literal (§12).
pub(crate) fn lex<'a>(
    token: &'a str,
    sigils: &'a [Sigil],
) -> Option<(&'a str, &'a [SigilAuthority])> {
    let mut characters = token.chars();
    let character = characters.next()?;
    if characters.next() == Some(' ') {
        return None;
    }
    let sigil = sigils.iter().find(|sigil| sigil.character == character)?;
    Some((&token[character.len_utf8()..], sigil.answers()))
}

/// Whitespace is the provisional token boundary. Bracketed Modifier arguments
/// need a bracket-aware lexer before spaces inside them can be supported.
pub(crate) fn tokens(tail: &str) -> impl Iterator<Item = &str> {
    tail.split_whitespace()
}

pub(crate) fn token_ranges(tail: &str) -> impl Iterator<Item = (std::ops::Range<usize>, &str)> {
    let mut offset = 0;
    tail.split_whitespace().map(move |token| {
        let start = offset
            + tail[offset..]
                .find(token)
                .expect("split_whitespace tokens occur in their source tail");
        offset = start + token.len();
        (start..offset, token)
    })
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
        let sigils = vec![Sigil::new(':', vec![SigilAuthority::Core(first)])];

        let (partial, _) = lex(":quit", &sigils).expect("colon is registered");
        assert_eq!(partial, "quit");
        assert!(lex("@scope", &sigils).is_none());
    }

    #[test]
    fn a_space_after_a_sigil_makes_the_token_literal() {
        let sigils = vec![Sigil::new(':', vec![SigilAuthority::Core(first)])];

        assert!(lex(": literal", &sigils).is_none());
    }

    #[test]
    fn a_sigil_keeps_all_of_its_answerers() {
        let sigils = vec![Sigil::new(
            ':',
            vec![SigilAuthority::Core(first), SigilAuthority::Core(second)],
        )];

        let (_, answerers) = lex(":", &sigils).expect("colon is registered");
        assert_eq!(answerers.len(), 2);
    }

    #[test]
    fn sigils_are_token_initial_and_escape_space_stays_literal() {
        let sigils = vec![Sigil::new(':', vec![SigilAuthority::Core(first)])];
        let tokens: Vec<_> = tokens("#hidden :quit : literal").collect();

        assert_eq!(tokens, ["#hidden", ":quit", ":", "literal"]);
        assert!(lex(tokens[0], &sigils).is_none());
        assert!(lex(tokens[1], &sigils).is_some());
        assert!(lex(": literal", &sigils).is_none());
    }

    #[test]
    fn token_ranges_preserve_each_tokens_byte_range() {
        let ranges: Vec<_> = token_ranges("#hidden #dir doc").collect();
        assert_eq!(
            ranges,
            [(0..7, "#hidden"), (8..12, "#dir"), (13..16, "doc")]
        );
    }
}
