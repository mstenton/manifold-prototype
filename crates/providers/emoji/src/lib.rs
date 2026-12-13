//! The emoji domain (§4): a bundled table, narrowed by name, tag, group and
//! skin tone, with what was used last offered first.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::OnceLock,
};

use manifold_provider::{
    Presents, Provider, SearchResult, SigilCandidate, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Conditions, Detail, Facet, FacetContract, Item,
    ItemId, Meaning, Modifier, ModifierId, PresentationHints, Registrations, RelationName,
    RelationOffer, ScopeName, VisualProminence,
};

/// See `NOTICE.md` for where this comes from.
const TABLE: &str = include_str!("../emoji.tsv");
const PROVENANCE: &str = "emoji";
const TEXT: &str = "text";
const RECENT_LIST: &str = "recent-list";
const GROUP_MODIFIER: &str = "emoji:group:";
const TONE_MODIFIER: &str = "emoji:tone:";
const ONLY_MODIFIER: &str = "emoji:only:";
/// Which group an emoji is in, which each `#smileys`, `#food`... is declared
/// over: stacked, they mean either (§10.1).
const GROUP_ATTRIBUTE: &str = "emoji-group";
/// Whether an emoji comes in skin tones, which `#toned` asks for.
const TONED_FACET: &str = "toned";
/// The same emoji in each skin tone, and emoji that mean nearly the same.
const TONES_RELATION: &str = "emoji-tones";
const SIMILAR_RELATION: &str = "emoji-similar";
/// How many similar emoji are offered: a neighbourhood, not the whole table.
const SIMILAR_LIMIT: usize = 12;
/// What `#toned` and `#recent` narrow to.
const ONLY: [(&str, &str); 2] = [
    ("toned", "Emoji that come in skin tones"),
    ("recent", "Emoji used lately"),
];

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

/// Which emoji a glyph is, and which skin tone it is shown in (an index into
/// `TONES`; `None` for the plain one). Items are recognised by what they are,
/// so a copied `👋` in another Provider's list is found as well (§13.1).
fn find(glyph: &str) -> Option<(&'static Emoji, Option<usize>)> {
    static BY_GLYPH: OnceLock<BTreeMap<&'static str, (usize, Option<usize>)>> = OnceLock::new();
    let by_glyph = BY_GLYPH.get_or_init(|| {
        let mut found = BTreeMap::new();
        for (position, emoji) in table().iter().enumerate() {
            found.insert(emoji.glyph, (position, None));
            for (tone, toned) in emoji.toned.into_iter().flatten().enumerate() {
                found.insert(toned, (position, Some(tone)));
            }
        }
        found
    });
    let (position, tone) = *by_glyph.get(glyph)?;
    Some((&table()[position], tone))
}

/// How many emoji carry each tag: a tag on few says more than one on many
/// (`face` is on hundreds, `pizza` on one).
fn tag_counts() -> &'static BTreeMap<&'static str, usize> {
    static COUNTS: OnceLock<BTreeMap<&'static str, usize>> = OnceLock::new();
    COUNTS.get_or_init(|| {
        let mut counts = BTreeMap::new();
        for emoji in table() {
            for tag in emoji.tags.split('|').filter(|tag| !tag.is_empty()) {
                *counts.entry(tag).or_insert(0) += 1;
            }
        }
        counts
    })
}

/// How alike two emoji are: the tags they share, each worth the less the more
/// emoji have it, and a little for the same group.
fn likeness(of: &Emoji, other: &Emoji) -> f64 {
    let counts = tag_counts();
    let theirs: BTreeSet<&str> = other.tags.split('|').collect();
    let shared: f64 = of
        .tags
        .split('|')
        .filter(|tag| theirs.contains(tag))
        .map(|tag| 1.0 / counts.get(tag).copied().unwrap_or(1) as f64)
        .sum();
    if shared == 0.0 {
        return 0.0;
    }
    shared + if of.group == other.group { 0.01 } else { 0.0 }
}

/// `1F44B 1F3FF` as `U+1F44B U+1F3FF`.
fn code_points(glyph: &str) -> String {
    glyph
        .chars()
        .map(|c| format!("U+{:04X}", c as u32))
        .collect::<Vec<_>>()
        .join(" ")
}

fn group_name(number: u8) -> &'static str {
    GROUPS
        .iter()
        .find(|(_, group)| *group == number)
        .map_or("components", |(name, _)| name)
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

    /// A toned emoji says which tone it is in, as its only supporting line;
    /// the same name five times over would otherwise be five identical cards.
    fn item(&self, emoji: &Emoji, glyph: &str) -> Item {
        let supporting = match find(glyph) {
            Some((_, Some(tone))) => vec![format!("{} skin tone", TONES[tone])],
            _ => Vec::new(),
        };
        Item {
            identity: ItemId::from_str(&format!("emoji:{glyph}")),
            kind: "Emoji".to_string(),
            facets: BTreeSet::from([Facet(TEXT.to_string())])
                .into_iter()
                .chain(
                    emoji
                        .toned
                        .is_some()
                        .then(|| Facet(TONED_FACET.to_string())),
                )
                .collect(),
            attributes: [
                (AttributeName::new(TEXT), Attribute::Text(glyph.to_string())),
                (
                    AttributeName::new(RECENT_LIST),
                    Attribute::Path(self.recent_list.clone()),
                ),
                (
                    AttributeName::new(GROUP_ATTRIBUTE),
                    Attribute::Text(group_name(emoji.group).to_string()),
                ),
            ]
            .into(),
            provenance: PROVENANCE.to_string(),
            presentation_hints: PresentationHints {
                found_in: None,
                gauges: Default::default(),
                glyph: glyph.to_string(),
                primary: emoji.name.to_string(),
                supporting,
                bound_slots: Vec::new(),
                trailing: Vec::new(),
                visual: None,
            },
        }
    }
}

/// What an Item says it is, if it says it is some text.
fn text_of(item: &Item) -> Option<&str> {
    match item.attributes.get(&AttributeName::new(TEXT))? {
        Attribute::Text(text) => Some(text),
        _ => None,
    }
}

/// What the Modifiers this Provider reads for itself ask for. Whether an emoji
/// comes in skin tones, and which group it is in, are not among them: both are
/// declared, so Core composes them and hands them over as `Conditions` (§4.2).
#[derive(Default)]
struct Narrowing {
    tone: Option<usize>,
    recent: bool,
}

/// What was asked for, or `None` if a Modifier is not this Provider's to
/// honour (§10.1).
fn narrowing(modifiers: &[ModifierId]) -> Option<Narrowing> {
    let mut asked = Narrowing::default();
    let is = |modifier: &ModifierId, prefix: &str, name: &str| {
        *modifier == ModifierId::from_str(&format!("{prefix}{name}"))
    };
    for modifier in modifiers {
        if let Some((name, _)) = ONLY
            .iter()
            .find(|(name, _)| is(modifier, ONLY_MODIFIER, name))
        {
            match *name {
                "recent" => asked.recent = true,
                _ => return None,
            }
        } else {
            asked.tone = Some(
                TONES
                    .iter()
                    .position(|name| is(modifier, TONE_MODIFIER, name))?,
            );
        }
    }
    Some(asked)
}

impl Provider for EmojiProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn relates(&self) -> Option<&dyn manifold_provider::Relates> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (
                    Facet(TEXT.to_string()),
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new(TEXT),
                        shape: AttributeShape::Text,
                    },
                ),
                (Facet(TONED_FACET.to_string()), FacetContract::None),
            ],
            attribute_names: vec![
                (AttributeName::new(TEXT), AttributeShape::Text),
                (AttributeName::new(GROUP_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(RECENT_LIST), AttributeShape::Path),
            ],
            relation_names: vec![
                RelationName::new(TONES_RELATION),
                RelationName::new(SIMILAR_RELATION),
            ],
            scope: Some(ScopeName("emoji".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f118}", "Emoji")),
            // Nearly any word names some emoji (§8.5).
            addressed_only: true,
            ..Registrations::default()
        }
    }

    fn search(&self, query: &str, modifiers: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        self.matches(query, modifiers, &Conditions::default(), usize::MAX)
    }

    fn search_limited(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        _: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        self.matches(query, modifiers, &Conditions::default(), limit)
    }

    fn search_under(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        _: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        self.matches(query, modifiers, conditions, limit)
    }
}

impl manifold_provider::Ranks for EmojiProvider {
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
}

impl manifold_provider::Completes for EmojiProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let groups = GROUPS
            .iter()
            .map(|(name, _)| (GROUP_MODIFIER, *name, format!("The {name} group")));
        let tones = TONES
            .iter()
            .map(|name| (TONE_MODIFIER, *name, format!("{name} skin tone")));
        let only = ONLY
            .iter()
            .map(|(name, detail)| (ONLY_MODIFIER, *name, detail.to_string()));
        groups
            .chain(tones)
            .chain(only)
            .filter(|(_, name, _)| name.starts_with(partial))
            .map(|(prefix, name, detail)| {
                let kind = match prefix {
                    GROUP_MODIFIER => "group",
                    TONE_MODIFIER => "tone",
                    _ => "only",
                };
                let modifier = Modifier::new(
                    ModifierId::from_str(&format!("{prefix}{name}")),
                    &format!("#{name}"),
                    "\u{f02b}",
                )
                .titled(&format!("{kind}:{name}"))
                .about(&detail);
                SigilCandidate::Modifier(match (prefix, name) {
                    (ONLY_MODIFIER, "toned") => modifier.meaning(Meaning::Facet {
                        facet: Facet(TONED_FACET.to_string()),
                        present: true,
                    }),
                    (GROUP_MODIFIER, group) => modifier.meaning(Meaning::Is {
                        attribute: AttributeName::new(GROUP_ATTRIBUTE),
                        word: group.to_string(),
                    }),
                    _ => modifier,
                })
            })
            .collect()
    }
}

impl manifold_provider::Relates for EmojiProvider {
    fn relations(&self, item: &Item) -> Vec<RelationOffer> {
        let Some((emoji, _)) = text_of(item).and_then(find) else {
            return Vec::new();
        };
        let mut offers = Vec::new();
        if emoji.toned.is_some() {
            offers.push(RelationOffer {
                volatile: false,
                name: RelationName::new(TONES_RELATION),
                label: "Skin tones".to_string(),
            });
        }
        offers.push(RelationOffer {
            volatile: false,
            name: RelationName::new(SIMILAR_RELATION),
            label: "Similar".to_string(),
        });
        offers
    }
    fn resolve_relation(
        &self,
        item: &Item,
        relation: &RelationName,
        _: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        let glyph = text_of(item)?;
        let (emoji, tone) = find(glyph)?;
        if *relation == RelationName::new(TONES_RELATION) {
            // The plain one and every tone but the one being looked at.
            let all = std::iter::once(emoji.glyph).chain(emoji.toned.into_iter().flatten());
            return Some(
                all.filter(|candidate| *candidate != glyph)
                    .map(|candidate| self.item(emoji, candidate))
                    .collect(),
            );
        }
        if *relation == RelationName::new(SIMILAR_RELATION) {
            let mut alike: Vec<(f64, &Emoji)> = table()
                .iter()
                .filter(|other| other.glyph != emoji.glyph)
                .map(|other| (likeness(emoji, other), other))
                .filter(|(likeness, _)| *likeness > 0.0)
                .collect();
            // Stable, so ties keep the table's order.
            alike.sort_by(|a, b| b.0.total_cmp(&a.0));
            return Some(
                alike
                    .into_iter()
                    .take(SIMILAR_LIMIT)
                    .map(|(_, other)| {
                        // Looked at in a tone, the neighbours are too, where
                        // they have one.
                        let shown = tone
                            .and_then(|tone| other.toned.map(|toned| toned[tone]))
                            .unwrap_or(other.glyph);
                        self.item(other, shown)
                    })
                    .collect(),
            );
        }
        None
    }
}

impl Presents for EmojiProvider {
    fn details(&self, item: &Item, _: &dyn SourceAccess) -> Vec<Detail> {
        let Some(glyph) = text_of(item) else {
            return Vec::new();
        };
        let Some((emoji, tone)) = find(glyph) else {
            return Vec::new();
        };
        let mut details = vec![
            Detail {
                label: "Group".to_string(),
                value: group_name(emoji.group).to_string(),
            },
            Detail {
                label: "Code points".to_string(),
                value: code_points(glyph),
            },
        ];
        match (tone, emoji.toned) {
            (Some(tone), _) => details.push(Detail {
                label: "Skin tone".to_string(),
                value: TONES[tone].to_string(),
            }),
            (None, Some(_)) => details.push(Detail {
                label: "Skin tones".to_string(),
                value: format!("{} variants", TONES.len()),
            }),
            (None, None) => {}
        }
        let tags: Vec<&str> = emoji.tags.split('|').filter(|t| !t.is_empty()).collect();
        if !tags.is_empty() {
            details.push(Detail {
                label: "Also called".to_string(),
                value: tags.into_iter().take(8).collect::<Vec<_>>().join(", "),
            });
        }
        details
    }
    /// An emoji is its glyph: its panel leads with it, at size (§9.4).
    fn panel_lead(&self, item: &Item) -> Option<VisualProminence> {
        find(text_of(item)?).map(|_| VisualProminence::Dominant)
    }
}

impl EmojiProvider {
    fn matches(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        limit: usize,
    ) -> SearchResult {
        let Some(Narrowing {
            tone,
            recent: recent_only,
        }) = narrowing(modifiers)
        else {
            return SearchResult::default();
        };
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let shown = |emoji: &Emoji| match tone {
            // Asking for a tone asks only for emoji that have one.
            Some(tone) => emoji.toned.map(|toned| toned[tone]),
            None => Some(emoji.glyph),
        };
        // Pruned here, not left for Core to remove afterwards: a search that
        // stops at its limit would otherwise come back with only the emoji
        // that happened to rank first and then failed the facet.
        let toned = conditions.facet(&Facet(TONED_FACET.to_string()));
        let groups = conditions.either(&AttributeName::new(GROUP_ATTRIBUTE));
        let eligible = |emoji: &&Emoji| {
            groups.is_none_or(|groups| groups.contains(group_name(emoji.group)))
                && toned.is_none_or(|wanted| emoji.toned.is_some() == wanted)
        };
        let used = std::fs::read_to_string(&self.recent_list).unwrap_or_default();

        // With nothing typed, what was used last leads; once typing starts the
        // order depends only on the words, so it stays predictable.
        let recent: Vec<(&Emoji, &str)> = if words.is_empty() || recent_only {
            used.lines()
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
                // Words narrow what was used, as they narrow everything.
                .filter(|(emoji, _)| words.iter().all(|word| score(emoji, word).is_some()))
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
                (!recent_only && !recent.iter().any(|(_, used)| *used == glyph))
                    .then_some((worst, emoji, glyph))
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
    use manifold_provider::{Completes, Relates};
    use manifold_vocab::Predicate;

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
        // As Core hands them over: a group is declared, so it becomes a
        // condition; a tone or `recent` is this Provider's own identity.
        let declared: Vec<Predicate> = modifiers
            .iter()
            .filter_map(|id| id.strip_prefix(GROUP_MODIFIER))
            .map(|group| Predicate::Is {
                attribute: AttributeName::new(GROUP_ATTRIBUTE),
                word: group.to_string(),
            })
            .collect();
        let own: Vec<_> = modifiers
            .iter()
            .filter(|id| !id.starts_with(GROUP_MODIFIER))
            .map(|id| ModifierId::from_str(id))
            .collect();
        let (conditions, _) = Conditions::compose(declared, None);
        provider.matches(query, &own, &conditions, 10)
    }

    /// Searched as Core searches: declarative Modifiers composed once and handed
    /// over as conditions, the rest as identities.
    fn search_asking(provider: &EmojiProvider, query: &str, asked: &[Predicate]) -> SearchResult {
        let (conditions, _) = Conditions::compose(asked.iter().cloned(), None);
        provider.matches(query, &[], &conditions, 10)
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

    fn item_of(glyph: &str) -> Item {
        EmojiProvider::new(PathBuf::new()).item(find(glyph).unwrap().0, glyph)
    }

    fn resolved(provider: &EmojiProvider, glyph: &str, relation: &str) -> Vec<String> {
        struct NoSource;
        impl SourceAccess for NoSource {
            fn source(
                &self,
                _: &manifold_vocab::SourceRequest,
            ) -> Result<manifold_vocab::SourceResponse, manifold_vocab::Unavailable> {
                Err(manifold_vocab::Unavailable::NotApplicable)
            }
        }
        provider
            .resolve_relation(&item_of(glyph), &RelationName::new(relation), &NoSource)
            .unwrap()
            .into_iter()
            .map(|item| item.presentation_hints.glyph)
            .collect()
    }

    #[test]
    fn a_toned_emoji_relates_to_its_other_tones_and_the_plain_one() {
        let provider = provider("tones", "");
        let tones = resolved(&provider, "👋🏿", TONES_RELATION);
        assert_eq!(tones, ["👋", "👋🏻", "👋🏼", "👋🏽", "👋🏾"]);
        // Every other tone of the plain one, and not itself.
        assert_eq!(resolved(&provider, "👋", TONES_RELATION).len(), 5);
        // Nothing to offer on an emoji with no tones.
        assert!(
            provider
                .relations(&item_of("🍕"))
                .iter()
                .all(|offer| offer.name != RelationName::new(TONES_RELATION))
        );
    }

    #[test]
    fn similar_emoji_share_rare_tags_and_follow_the_tone_looked_at() {
        let provider = provider("similar", "");
        let similar = resolved(&provider, "💙", SIMILAR_RELATION);
        assert!(!similar.is_empty() && similar.len() <= SIMILAR_LIMIT);
        assert!(!similar.contains(&"💙".to_string()));
        assert!(similar.contains(&"🩵".to_string()), "{similar:?}");
        // Looked at in a tone, the neighbours that have one are in it.
        let toned = resolved(&provider, "👋🏿", SIMILAR_RELATION);
        assert!(toned.iter().any(|glyph| glyph.ends_with('🏿')), "{toned:?}");
    }

    #[test]
    fn what_is_not_an_emoji_is_not_related_or_led_with() {
        let provider = provider("not", "");
        let mut text = item_of("🍕");
        text.attributes.insert(
            AttributeName::new(TEXT),
            Attribute::Text("pizza".to_string()),
        );
        assert!(provider.relations(&text).is_empty());
        assert_eq!(provider.panel_lead(&text), None);
        assert_eq!(
            provider.panel_lead(&item_of("🍕")),
            Some(VisualProminence::Dominant)
        );
    }

    #[test]
    fn the_panel_states_what_an_emoji_is() {
        struct NoSource;
        impl SourceAccess for NoSource {
            fn source(
                &self,
                _: &manifold_vocab::SourceRequest,
            ) -> Result<manifold_vocab::SourceResponse, manifold_vocab::Unavailable> {
                Err(manifold_vocab::Unavailable::NotApplicable)
            }
        }
        let provider = provider("details", "");
        let details = provider.details(&item_of("👋🏿"), &NoSource);
        let value = |label: &str| {
            details
                .iter()
                .find(|detail| detail.label == label)
                .map(|detail| detail.value.as_str())
        };
        assert_eq!(value("Code points"), Some("U+1F44B U+1F3FF"));
        assert_eq!(value("Skin tone"), Some("dark"));
        assert_eq!(value("Group"), Some("people"));
    }

    fn toned(present: bool) -> Predicate {
        Predicate::Facet {
            facet: Facet(TONED_FACET.to_string()),
            present,
        }
    }

    #[test]
    fn toned_is_declared_as_a_facet_and_pruned_by_the_conditions() {
        let provider = provider("toned", "");
        let only = search_asking(&provider, "", &[toned(true)]);
        assert!(!only.items.is_empty());
        assert!(only.items.iter().all(|item| {
            item.facets.contains(&Facet(TONED_FACET.to_string()))
                && find(&item.presentation_hints.glyph)
                    .is_some_and(|(emoji, _)| emoji.toned.is_some())
        }));
        let without = search_asking(&provider, "", &[toned(false)]);
        assert!(
            without
                .items
                .iter()
                .all(|item| { !item.facets.contains(&Facet(TONED_FACET.to_string())) })
        );
        // With a limit this small, pruning after the fact would leave gaps.
        assert_eq!(only.items.len(), 10);
    }

    #[test]
    fn toned_is_declared_and_never_forwarded_as_an_identity() {
        let provider = provider("toned-declared", "");
        let declared = provider.modifier_candidates("toned");
        let Some(SigilCandidate::Modifier(modifier)) = declared.first() else {
            panic!("#toned is offered");
        };
        assert!(modifier.means.is_some());
        // A Provider handed it anyway would not honour it silently.
        assert!(
            search(&provider, "", &["emoji:only:toned"])
                .items
                .is_empty()
        );
    }

    #[test]
    fn recent_narrows_like_any_modifier() {
        let provider = provider("only", "🍕\n👋🏿\n");
        // Only what was used, and the words still apply.
        assert_eq!(
            glyphs(&search(&provider, "", &["emoji:only:recent"])),
            ["🍕", "👋🏿"]
        );
        assert_eq!(
            glyphs(&search(&provider, "waving", &["emoji:only:recent"])),
            ["👋🏿"]
        );
    }
}
