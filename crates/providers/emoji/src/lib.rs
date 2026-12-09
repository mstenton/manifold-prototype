//! The emoji domain (§4): a bundled table, narrowed by name, tag, group and
//! skin tone, with what was used last offered first.

use std::{collections::BTreeSet, path::PathBuf, sync::OnceLock};

use manifold_provider::{
    Provider, SearchResult, SigilCandidate, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Facet, FacetContract, Item, ItemId, Modifier,
    ModifierId, PresentationHints, Registrations, ScopeName,
};

/// See `NOTICE.md` for where this comes from.
const TABLE: &str = include_str!("../emoji.tsv");
const PROVENANCE: &str = "emoji";
const TEXT: &str = "text";
const RECENT_LIST: &str = "recent-list";
const GROUP_MODIFIER: &str = "emoji:group:";
const TONE_MODIFIER: &str = "emoji:tone:";

/// A name to type and the table's group number. Group 2 is the bare skin tone
/// and hair swatches, which nobody asks for by group.
const GROUPS: [(&str, u8); 9] = [
    ("smileys", 0),
    ("people", 1),
    ("nature", 3),
    ("food", 4),
    ("travel", 5),
    ("activities", 6),
    ("objects", 7),
    ("symbols", 8),
    ("flags", 9),
];
/// In the order the table lists each emoji's variants.
const TONES: [&str; 5] = ["light", "medium-light", "medium", "medium-dark", "dark"];

struct Emoji {
    glyph: &'static str,
    group: u8,
    name: &'static str,
    /// `|` separated.
    tags: &'static str,
    toned: Option<[&'static str; 5]>,
}

fn table() -> &'static [Emoji] {
    static PARSED: OnceLock<Vec<Emoji>> = OnceLock::new();
    PARSED.get_or_init(|| {
        TABLE
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\t');
                let (glyph, group) = (fields.next()?, fields.next()?.parse().ok()?);
                let (name, tags) = (fields.next()?, fields.next()?);
                let toned: Vec<&str> = fields.collect();
                Some(Emoji {
                    glyph,
                    group,
                    name,
                    tags,
                    toned: toned.try_into().ok(),
                })
            })
            .collect()
    })
}

/// How well one lower-case word names an emoji; `None` if it does not.
fn score(emoji: &Emoji, word: &str) -> Option<u8> {
    let name = emoji.name;
    // Names are lower case apart from flags and a few proper nouns.
    let lowered;
    let name = if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
        lowered = name.to_lowercase();
        lowered.as_str()
    } else {
        name
    };
    if name == word {
        Some(4)
    } else if name.split([' ', '-', ':']).any(|part| part == word)
        || emoji.tags.split('|').any(|tag| tag == word)
    {
        Some(3)
    } else if name
        .split([' ', '-', ':'])
        .any(|part| part.starts_with(word))
    {
        Some(2)
    } else if emoji.tags.split('|').any(|tag| tag.starts_with(word)) {
        Some(1)
    } else if name.contains(word) {
        Some(0)
    } else {
        None
    }
}

pub struct EmojiProvider {
    recent_list: PathBuf,
}

impl EmojiProvider {
    pub fn from_environment() -> Self {
        let state = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state")
            });
        Self::new(state.join("manifold/emoji-recent"))
    }

    pub fn new(recent_list: PathBuf) -> Self {
        Self { recent_list }
    }

    fn item(&self, emoji: &Emoji, glyph: &str) -> Item {
        Item {
            identity: ItemId::from_str(&format!("emoji:{glyph}")),
            kind: "Emoji".to_string(),
            facets: BTreeSet::from([Facet(TEXT.to_string())]),
            attributes: [
                (AttributeName::new(TEXT), Attribute::Text(glyph.to_string())),
                (
                    AttributeName::new(RECENT_LIST),
                    Attribute::Path(self.recent_list.clone()),
                ),
            ]
            .into(),
            provenance: PROVENANCE.to_string(),
            presentation_hints: PresentationHints {
                found_in: None,
                gauges: Default::default(),
                glyph: glyph.to_string(),
                primary: emoji.name.to_string(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                trailing: Vec::new(),
                visual: None,
            },
        }
    }
}

/// The group and tone asked for, or `None` if a Modifier is not this
/// Provider's to honour (§10.1).
fn narrowing(modifiers: &[ModifierId]) -> Option<(Vec<u8>, Option<usize>)> {
    let mut groups = Vec::new();
    let mut tone = None;
    let is = |modifier: &ModifierId, prefix: &str, name: &str| {
        *modifier == ModifierId::from_str(&format!("{prefix}{name}"))
    };
    for modifier in modifiers {
        let group = GROUPS
            .iter()
            .find(|(name, _)| is(modifier, GROUP_MODIFIER, name));
        match group {
            Some((_, number)) => groups.push(*number),
            None => {
                tone = Some(
                    TONES
                        .iter()
                        .position(|name| is(modifier, TONE_MODIFIER, name))?,
                );
            }
        }
    }
    Some((groups, tone))
}

impl Provider for EmojiProvider {
    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(
                Facet(TEXT.to_string()),
                FacetContract::RequiresAttribute {
                    name: AttributeName::new(TEXT),
                    shape: AttributeShape::Text,
                },
            )],
            attribute_names: vec![
                (AttributeName::new(TEXT), AttributeShape::Text),
                (AttributeName::new(RECENT_LIST), AttributeShape::Path),
            ],
            scope: Some(ScopeName("emoji".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f118}", "Emoji")),
            // Nearly any word names some emoji (§8.5).
            addressed_only: true,
            ..Registrations::default()
        }
    }

    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let groups = GROUPS.iter().map(|(name, _)| (GROUP_MODIFIER, *name));
        let tones = TONES.iter().map(|name| (TONE_MODIFIER, *name));
        groups
            .chain(tones)
            .filter(|(_, name)| name.starts_with(partial))
            .map(|(prefix, name)| {
                let (kind, detail) = if prefix == GROUP_MODIFIER {
                    ("group", format!("Only the {name} group"))
                } else {
                    ("tone", format!("In the {name} skin tone"))
                };
                SigilCandidate::Modifier(
                    Modifier::new(
                        ModifierId::from_str(&format!("{prefix}{name}")),
                        &format!("#{name}"),
                        "\u{f02b}",
                    )
                    .titled(&format!("{kind}:{name}"))
                    .about(&detail),
                )
            })
            .collect()
    }

    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        let name = &item.presentation_hints.primary;
        let mut score = Score::new(query).used(used).name(name).kind(10);
        if let Some(emoji) = table().iter().find(|emoji| emoji.name == name) {
            for tag in emoji.tags.split('|') {
                score = score.also(tag);
            }
        }
        score.total()
    }

    fn search(&self, query: &str, modifiers: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        self.matches(query, modifiers, usize::MAX)
    }

    fn search_limited(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        _: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        self.matches(query, modifiers, limit)
    }
}

impl EmojiProvider {
    fn matches(&self, query: &str, modifiers: &[ModifierId], limit: usize) -> SearchResult {
        let Some((groups, tone)) = narrowing(modifiers) else {
            return SearchResult::default();
        };
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let shown = |emoji: &Emoji| match tone {
            // Asking for a tone asks only for emoji that have one.
            Some(tone) => emoji.toned.map(|toned| toned[tone]),
            None => Some(emoji.glyph),
        };
        let eligible = |emoji: &&Emoji| groups.is_empty() || groups.contains(&emoji.group);

        // With nothing typed, what was used last leads; once typing starts the
        // order depends only on the words, so it stays predictable.
        let recent: Vec<(&Emoji, &str)> = if words.is_empty() {
            std::fs::read_to_string(&self.recent_list)
                .unwrap_or_default()
                .lines()
                .filter_map(|used| {
                    table().iter().filter(eligible).find_map(|emoji| {
                        let toned = emoji.toned.into_iter().flatten();
                        let glyph = std::iter::once(emoji.glyph)
                            .chain(toned)
                            .find(|glyph| *glyph == used)?;
                        // Under a tone, a recent emoji is shown in that tone.
                        Some((emoji, if tone.is_some() { shown(emoji)? } else { glyph }))
                    })
                })
                .collect()
        } else {
            Vec::new()
        };

        let mut found: Vec<(u8, &Emoji, &str)> = table()
            .iter()
            .filter(eligible)
            .filter_map(|emoji| {
                // The weakest word decides, so every word has to match.
                let worst = words
                    .iter()
                    .map(|word| score(emoji, word))
                    .try_fold(u8::MAX, |worst, score| Some(worst.min(score?)))?;
                let glyph = shown(emoji)?;
                (!recent.iter().any(|(_, used)| *used == glyph)).then_some((worst, emoji, glyph))
            })
            .collect();
        // Stable, so the table's own order holds within a score.
        found.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));

        SearchResult {
            items: recent
                .into_iter()
                .chain(found.into_iter().map(|(_, emoji, glyph)| (emoji, glyph)))
                .take(limit)
                .map(|(emoji, glyph)| self.item(emoji, glyph))
                .collect(),
            reason: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(test: &str, recent: &str) -> EmojiProvider {
        let list =
            std::env::temp_dir().join(format!("manifold-emoji-{}-{test}", std::process::id()));
        std::fs::write(&list, recent).unwrap();
        EmojiProvider::new(list)
    }

    fn glyphs(result: &SearchResult) -> Vec<&str> {
        result
            .items
            .iter()
            .map(|item| item.presentation_hints.glyph.as_str())
            .collect()
    }

    fn search(provider: &EmojiProvider, query: &str, modifiers: &[&str]) -> SearchResult {
        let modifiers: Vec<_> = modifiers
            .iter()
            .map(|id| ModifierId::from_str(id))
            .collect();
        provider.matches(query, &modifiers, 10)
    }

    #[test]
    fn a_name_or_tag_finds_an_emoji_and_every_word_must_match() {
        let provider = provider("words", "");
        assert_eq!(glyphs(&search(&provider, "waving hand", &[]))[0], "👋");
        assert!(glyphs(&search(&provider, "hello", &[])).contains(&"👋"));
        assert!(search(&provider, "waving zzz", &[]).items.is_empty());
    }

    #[test]
    fn what_was_used_last_leads_an_empty_query_only() {
        let provider = provider("recent", "🍕\n👋🏿\n");
        assert_eq!(glyphs(&search(&provider, "", &[]))[..2], ["🍕", "👋🏿"]);
        assert_eq!(glyphs(&search(&provider, "grinning face", &[]))[0], "😀");
    }

    #[test]
    fn group_and_tone_narrow_together_and_a_foreign_modifier_empties() {
        let provider = provider("modifiers", "");
        let toned = search(
            &provider,
            "waving",
            &["emoji:tone:dark", "emoji:group:people"],
        );
        assert_eq!(glyphs(&toned), ["👋🏿"]);
        assert!(
            search(&provider, "waving", &["emoji:group:food"])
                .items
                .is_empty()
        );
        assert!(search(&provider, "waving", &["files:lua"]).items.is_empty());
    }
}
