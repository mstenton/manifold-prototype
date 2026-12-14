//! The clipboard domain (§4): what was copied before, newest first.

use std::collections::BTreeSet;

use manifold_protocols::{Clipping, ClippingContent, ClippingListRequest};
use manifold_provider::{
    Presents, Provider, SearchResult, SigilCandidate, SourceAccess,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, CardVisual, Conditions, Detail, Facet, FacetContract,
    Item, ItemId, Meaning, Modifier, ModifierId, PresentationHints, Registrations, RequestKind,
    ScopeName, SourceRequest, Unavailable, VisualProminence,
};

const PROVENANCE: &str = "clipboard";
const CLIPPING_FACET: &str = "clipping";
const TYPABLE_FACET: &str = "typable";
const ID_ATTRIBUTE: &str = "clipping-id";
const URL: &str = "url";
/// What kind of thing was copied, said as the attribute `#text` and `#image`
/// are declared over (§10.1).
const KIND_ATTRIBUTE: &str = "content-kind";
const KINDS: [(&str, ClippingContent); 2] = [
    ("text", ClippingContent::Text),
    ("image", ClippingContent::Binary),
];

fn kind_name(content: ClippingContent) -> &'static str {
    KINDS
        .iter()
        .find(|(_, held)| *held == content)
        .map_or("", |(name, _)| name)
}

pub struct ClipboardProvider;

fn history(source: &dyn SourceAccess) -> Result<Vec<Clipping>, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("clipping-list".into()),
            payload: Box::new(ClippingListRequest),
        })?
        .payload
        .downcast::<Vec<Clipping>>()
        .map(|entries| *entries)
        .map_err(|_| Unavailable::Failed)
}

/// A clipping that is one whole web address. The listing is a preview: it marks
/// what it cut with an ellipsis, and half an address is not an address.
fn address(preview: &str) -> Option<&str> {
    let preview = preview.trim();
    let rest = preview
        .strip_prefix("https://")
        .or_else(|| preview.strip_prefix("http://"))?;
    (!rest.is_empty() && !rest.contains(char::is_whitespace) && !rest.ends_with('\u{2026}'))
        .then_some(preview)
}

fn item(clipping: Clipping) -> Item {
    let mut facets = BTreeSet::from([Facet(CLIPPING_FACET.to_string())]);
    let mut attributes = std::collections::BTreeMap::from([
        (
            AttributeName::new(ID_ATTRIBUTE),
            Attribute::Text(clipping.id.clone()),
        ),
        (
            AttributeName::new(KIND_ATTRIBUTE),
            Attribute::Text(kind_name(clipping.content).to_string()),
        ),
    ]);
    if clipping.content == ClippingContent::Text
        && let Some(url) = address(&clipping.preview)
    {
        facets.insert(Facet(URL.to_string()));
        attributes.insert(AttributeName::new(URL), Attribute::Text(url.to_string()));
    }
    // A picture is shown as what it is. Its description stays the name, so it
    // can be found by format and size, and the glyph is the picture's fallback.
    let visual = clipping.picture.map(|image| CardVisual {
        image,
        prominence: VisualProminence::Prominent,
        badge: None,
    });
    let (glyph, primary) = match clipping.content {
        ClippingContent::Text => {
            facets.insert(Facet(TYPABLE_FACET.to_string()));
            ("\u{f0ea}", clipping.preview)
        }
        ClippingContent::Binary => ("\u{f03e}", format!("Binary · {}", clipping.preview)),
    };
    Item {
        identity: ItemId::from_str(&format!("clipping:{}", clipping.id)),
        kind: "Clipping".to_string(),
        facets,
        attributes,
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: glyph.to_string(),
            primary,
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual,
        },
    }
}

fn modifier_id(name: &str) -> ModifierId {
    ModifierId::from_str(&format!("{PROVENANCE}:{name}"))
}

impl Provider for ClipboardProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (Facet(CLIPPING_FACET.to_string()), FacetContract::None),
                (Facet(TYPABLE_FACET.to_string()), FacetContract::None),
                (
                    Facet(URL.to_string()),
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new(URL),
                        shape: AttributeShape::Text,
                    },
                ),
            ],
            attribute_names: vec![
                (AttributeName::new(ID_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(URL), AttributeShape::Text),
                (AttributeName::new(KIND_ATTRIBUTE), AttributeShape::Text),
            ],
            scope: Some(ScopeName(PROVENANCE.to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f0ea}", "Clipboard")),
            // Whatever was copied, secrets included, is not for a passing
            // search to show (§8.5).
            addressed_only: true,
            ..Registrations::default()
        }
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        self.search_limited(query, modifiers, source, usize::MAX)
    }

    fn search_limited(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        self.search_under(query, modifiers, &Conditions::default(), source, limit)
    }

    /// A kind is declared, so Core composes `#text #image` as either and hands
    /// it over as conditions; this prunes by it before the limit is applied.
    fn search_under(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        source: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        // Anything still forwarded is another Provider's, and cannot be honoured.
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let kinds = conditions.either(&AttributeName::new(KIND_ATTRIBUTE));
        let entries = match history(source) {
            Ok(entries) => entries,
            Err(reason) => {
                return SearchResult {
                    items: Vec::new(),
                    reason: Some(reason),
                };
            }
        };
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        SearchResult {
            items: entries
                .into_iter()
                .filter(|entry| kinds.is_none_or(|kinds| kinds.contains(kind_name(entry.content))))
                .filter(|entry| {
                    let preview = entry.preview.to_lowercase();
                    words.iter().all(|word| preview.contains(word))
                })
                .take(limit)
                .map(item)
                .collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Ranks for ClipboardProvider {
    /// What passed through the clipboard is never written down (§10.6).
    fn usage_key(&self, _: &Item) -> Option<Vec<u8>> {
        None
    }
    /// Equal matches keep the history's order, newest first.
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        Score::new(query)
            .used(used)
            .name(&item.presentation_hints.primary)
            .kind(10)
            .total()
    }
}

impl manifold_provider::Completes for ClipboardProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        KINDS
            .iter()
            .filter(|(name, _)| name.starts_with(partial))
            .map(|(name, _)| {
                SigilCandidate::Modifier(
                    Modifier::new(modifier_id(name), &format!("#{name}"), "\u{f02b}")
                        .titled(&format!("kind:{name}"))
                        .about(&format!("Copied {name}"))
                        .meaning(Meaning::Is {
                            attribute: AttributeName::new(KIND_ATTRIBUTE),
                            word: (*name).to_string(),
                        }),
                )
            })
            .collect()
    }
}

impl Presents for ClipboardProvider {
    /// What a clipping is, said without repeating it: its content is private
    /// (§10.6) and is already the card.
    fn details(&self, item: &Item, _source: &dyn SourceAccess) -> Vec<Detail> {
        if !item.facets.contains(&Facet(CLIPPING_FACET.to_string())) {
            return Vec::new();
        }
        let has = |facet: &str| item.facets.contains(&Facet(facet.to_string()));
        let kind = if item.presentation_hints.visual.is_some() {
            "Picture"
        } else if has(URL) {
            "Web address"
        } else if has(TYPABLE_FACET) {
            "Text"
        } else {
            "Binary data"
        };
        vec![Detail {
            label: "Kind".to_string(),
            value: kind.to_string(),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::SourceResponse;

    struct History;

    impl SourceAccess for History {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            let entry = |id: &str, preview: &str, content| Clipping {
                id: id.to_string(),
                preview: preview.to_string(),
                content,
                picture: None,
            };
            Ok(SourceResponse {
                payload: Box::new(vec![
                    entry("3", "Newest note", ClippingContent::Text),
                    entry("2", "3 KiB png 4x4", ClippingContent::Binary),
                    entry("1", "older note", ClippingContent::Text),
                ]),
            })
        }
    }

    fn primaries_of(query: &str, kinds: &[&str]) -> Vec<String> {
        let (conditions, _) = Conditions::compose(
            kinds.iter().map(|kind| manifold_vocab::Predicate::Is {
                attribute: AttributeName::new(KIND_ATTRIBUTE),
                word: (*kind).to_string(),
            }),
            None,
        );
        ClipboardProvider
            .search_under(query, &[], &conditions, &History, usize::MAX)
            .items
            .into_iter()
            .map(|item| item.presentation_hints.primary)
            .collect()
    }

    fn primaries(query: &str, modifiers: &[ModifierId]) -> Vec<String> {
        ClipboardProvider
            .search(query, modifiers, &History)
            .items
            .into_iter()
            .map(|item| item.presentation_hints.primary)
            .collect()
    }

    #[test]
    fn matches_stay_newest_first_and_a_kind_narrows_them() {
        assert_eq!(primaries("note", &[]), ["Newest note", "older note"]);
        assert_eq!(primaries_of("", &["image"]), ["Binary · 3 KiB png 4x4"]);
        assert_eq!(
            primaries_of("", &["image", "text"]).len(),
            3,
            "two kinds named is either"
        );
        assert!(primaries("", &[ModifierId::from_str("files:lua")]).is_empty());
    }

    #[test]
    fn a_held_picture_is_the_card_visual_and_its_description_stays_its_name() {
        let held = std::path::PathBuf::from("/run/user/1/manifold-clipboard/2.img");
        let shown = item(Clipping {
            id: "2".to_string(),
            preview: "3 KiB png 4x4".to_string(),
            content: ClippingContent::Binary,
            picture: Some(held.clone()),
        });
        assert_eq!(shown.presentation_hints.visual.unwrap().image, held);
        assert_eq!(shown.presentation_hints.primary, "Binary · 3 KiB png 4x4");
        // Without one, the glyph is all there is, as before.
        let bare = item(Clipping {
            id: "3".to_string(),
            preview: "3 KiB png 4x4".to_string(),
            content: ClippingContent::Binary,
            picture: None,
        });
        assert!(bare.presentation_hints.visual.is_none());
    }

    #[test]
    fn a_clipping_says_what_kind_it_is_and_never_what_it_holds() {
        let clip = |preview: &str, content| {
            item(Clipping {
                id: "1".to_string(),
                preview: preview.to_string(),
                content,
                picture: None,
            })
        };
        let kind = |item: &Item| {
            ClipboardProvider.details(item, &manifold_provider::NoSource)[0]
                .value
                .clone()
        };
        assert_eq!(kind(&clip("hello there", ClippingContent::Text)), "Text");
        assert_eq!(
            kind(&clip("https://a.org/x", ClippingContent::Text)),
            "Web address"
        );
        assert_eq!(kind(&clip("1 KB", ClippingContent::Binary)), "Binary data");
    }
}
