//! The user's saved searches, and what is wrong with their configuration
//! (§12.5). It is given both and reads nothing: where they came from is wiring's
//! business, so this crate has no file, no format and no idea what the config
//! looks like.
//!
//! A saved search is an Item that carries its query text (`QUERY_ATTRIBUTE`),
//! which is all `CoreEffect::ApplyQuery` needs; whether the text resolves is
//! Core's to say when it is run. A problem is an Item with no actions, shown
//! where the user will see it (the first screen) because a file nobody is
//! watching must not fail silently.

use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Facet, FacetContract, Item, ItemId, ModifierId,
    PresentationHints, QUERY_ATTRIBUTE, QUERY_FACET, Registrations, ScopeName,
};

const PROVENANCE: &str = "saved";

pub struct SavedProvider {
    /// A name and the query it stands for, in the order they were written.
    searches: Vec<(String, String)>,
    /// Each a line, said once.
    problems: Vec<String>,
}

impl SavedProvider {
    pub fn new(searches: Vec<(String, String)>, problems: Vec<String>) -> Self {
        Self { searches, problems }
    }

    /// Whether there is anything to offer. With nothing, the Provider is left
    /// out of the session altogether, so an empty config costs nothing.
    pub fn is_empty(&self) -> bool {
        self.searches.is_empty() && self.problems.is_empty()
    }
}

impl Provider for SavedProvider {
    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![(
                Facet(QUERY_FACET.to_string()),
                FacetContract::RequiresAttribute {
                    name: AttributeName::new(QUERY_ATTRIBUTE),
                    shape: AttributeShape::Text,
                },
            )],
            attribute_names: vec![(AttributeName::new(QUERY_ATTRIBUTE), AttributeShape::Text)],
            scope: Some(ScopeName("searches".to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f002}", "Saved searches")),
            ..Registrations::default()
        }
    }

    /// Declares no Modifiers, so under one it contributes nothing (§10.1).
    fn search(&self, query: &str, modifiers: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let wanted = query.to_lowercase();
        let mut items: Vec<Item> = self
            .searches
            .iter()
            .filter(|(name, _)| name.to_lowercase().contains(&wanted))
            .map(|(name, text)| search_item(name, text))
            .collect();
        // Problems are about the file, not about what is being looked for, so
        // they are not matched on the words of a search. They show when this
        // Provider is listed on its own (`@searches`, an empty query), and when
        // the user types the start of "config" (three letters or more), which
        // is how a problem is found from the global prompt: Core shows nothing
        // there for an empty query (§8.4), so "first screen" would be never.
        let asked_for_config = wanted.len() >= 3 && "config".starts_with(&wanted);
        if query.is_empty() || asked_for_config {
            items.splice(0..0, self.problems.iter().map(|line| problem_item(line)));
        }
        SearchResult {
            items,
            reason: None,
        }
    }
}

fn search_item(name: &str, query: &str) -> Item {
    Item {
        identity: ItemId::from_str(&format!("saved:{name}")),
        kind: "Search".to_string(),
        facets: [Facet(QUERY_FACET.to_string())].into(),
        attributes: [(
            AttributeName::new(QUERY_ATTRIBUTE),
            Attribute::Text(query.to_string()),
        )]
        .into(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            glyph: "\u{f002}".to_string(),
            primary: name.to_string(),
            supporting: vec![query.to_string()],
            ..Default::default()
        },
    }
}

fn problem_item(line: &str) -> Item {
    Item {
        identity: ItemId::from_str(&format!("saved-problem:{line}")),
        kind: "Problem".to_string(),
        facets: Default::default(),
        attributes: Default::default(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            glyph: "\u{f071}".to_string(),
            primary: "Config".to_string(),
            supporting: vec![line.to_string()],
            ..Default::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::NoSource;

    fn provider() -> SavedProvider {
        SavedProvider::new(
            vec![
                ("Big files".to_string(), "#size(>1MB)".to_string()),
                ("Recent notes".to_string(), "notes #newest".to_string()),
            ],
            vec!["search \"x\": its name is empty".to_string()],
        )
    }

    fn names(result: &SearchResult) -> Vec<&str> {
        result
            .items
            .iter()
            .map(|item| item.presentation_hints.primary.as_str())
            .collect()
    }

    #[test]
    fn listed_on_its_own_it_has_problems_then_searches() {
        let found = provider().search("", &[], &NoSource);
        assert_eq!(names(&found), ["Config", "Big files", "Recent notes"]);
    }

    #[test]
    fn typing_the_start_of_config_finds_the_problems_from_anywhere() {
        let found = provider().search("conf", &[], &NoSource);
        assert_eq!(names(&found), ["Config"]);
        // Too short to mean it, and not a prefix of it: just a search.
        assert!(!names(&provider().search("co", &[], &NoSource)).contains(&"Config"));
        assert!(!names(&provider().search("configs", &[], &NoSource)).contains(&"Config"));
    }

    #[test]
    fn typing_narrows_by_name_and_drops_the_problems() {
        let found = provider().search("NOTES", &[], &NoSource);
        assert_eq!(names(&found), ["Recent notes"]);
    }

    #[test]
    fn a_search_carries_its_query_for_core_to_apply() {
        let found = provider().search("big", &[], &NoSource);
        assert_eq!(
            found.items[0]
                .attributes
                .get(&AttributeName::new(QUERY_ATTRIBUTE)),
            Some(&Attribute::Text("#size(>1MB)".to_string()))
        );
        assert!(
            found.items[0]
                .facets
                .contains(&Facet(QUERY_FACET.to_string()))
        );
    }

    #[test]
    fn a_problem_offers_no_query_so_it_can_only_be_read() {
        let found = provider().search("", &[], &NoSource);
        assert!(found.items[0].facets.is_empty());
    }

    #[test]
    fn under_a_modifier_it_contributes_nothing() {
        let found = provider().search("", &[ModifierId::from_str("x:y")], &NoSource);
        assert!(found.items.is_empty());
    }

    #[test]
    fn nothing_to_offer_says_so() {
        assert!(SavedProvider::new(Vec::new(), Vec::new()).is_empty());
        assert!(!provider().is_empty());
    }
}
