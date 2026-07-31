//! The Core role (§4). Orchestration. The only role that knows both
//! Provider and Adapter exist (§5.2).

use manifold_adapter::Adapter;
use manifold_frontend::Frontend;
use manifold_provider::Provider;
use manifold_vocab::{CardSpec, Item, Registry, RegistryError};

pub struct Core {
    providers: Vec<Box<dyn Provider>>,
    adapters: Vec<Box<dyn Adapter>>,
    /// Core holds the registry and owns nothing in it (§3.2) — this field
    /// stores contracts registered by Providers and Adapters, and Core
    /// never inspects what any of them mean.
    registry: Registry,
    /// Held the same way as providers and adapters: a trait object, so
    /// Core can hand CardSpecs to a Frontend without ever naming which
    /// one it is holding.
    frontend: Box<dyn Frontend>,
}

impl Core {
    /// Populates the registry from every role's declared registrations
    /// before anything is matched (§3.2). A conflicting registration
    /// between two roles is the load-time failure the registry exists to
    /// produce, so construction is fallible rather than panicking — the
    /// caller decides how to report it.
    pub fn new(
        providers: Vec<Box<dyn Provider>>,
        adapters: Vec<Box<dyn Adapter>>,
        frontend: Box<dyn Frontend>,
    ) -> Result<Self, RegistryError> {
        let mut registry = Registry::new();

        for provider in &providers {
            let declared = provider.registrations();
            for (facet, contract) in declared.facets {
                registry.register_facet(facet, contract)?;
            }
            for (name, shape) in declared.attribute_names {
                registry.register_attribute_name(name, shape)?;
            }
        }

        for adapter in &adapters {
            let declared = adapter.registrations();
            for (facet, contract) in declared.facets {
                registry.register_facet(facet, contract)?;
            }
            for (name, shape) in declared.attribute_names {
                registry.register_attribute_name(name, shape)?;
            }
        }

        Ok(Self {
            providers,
            adapters,
            registry,
            frontend,
        })
    }

    /// Runs as much of §7's pipeline as this slice implements:
    ///
    /// content arrives (every Provider is asked to search) → a trivial
    /// case-insensitive substring match stands in for §10.6's
    /// weight-based ranking, deciding membership but not order → render
    /// (the resulting CardSpecs are handed to the Frontend).
    ///
    /// Sectioning and capability bidding — §7's other two stages — do not
    /// happen here. There is one unlabelled result set, and no Adapter is
    /// ever asked to bid. Both are missing, not merged into what remains.
    pub fn query(&self, query: &str) {
        let specs: Vec<CardSpec> = self
            .providers
            .iter()
            .flat_map(|provider| provider.search(query).items)
            .map(|item| card_spec(&item))
            .filter(|spec| matches_query(spec, query))
            .collect();

        self.frontend.present(&specs);
    }
}

/// Core's Item → CardSpec conversion (§10.2), built only from an Item's
/// presentation hints — nothing else on Item is presentation, so nothing
/// else is read here.
fn card_spec(item: &Item) -> CardSpec {
    CardSpec {
        glyph: item.presentation_hints.glyph.clone(),
        primary: item.presentation_hints.primary.clone(),
    }
}

/// A trivial case-insensitive substring match standing in for §10.6's
/// weight-based ranking. It is a placeholder for that stage, not an
/// implementation of it: real ranking orders a result set, this only
/// decides whether a card is in it, and an empty query is in it
/// unconditionally.
fn matches_query(spec: &CardSpec, query: &str) -> bool {
    query.is_empty() || spec.primary.to_lowercase().contains(&query.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::SearchResult;
    use manifold_vocab::{Action, AttributeName, AttributeShape, Facet, FacetContract, Item};

    struct SilentProvider;
    impl Provider for SilentProvider {
        fn search(&self, _query: &str) -> SearchResult {
            SearchResult::default()
        }
    }

    struct SilentAdapter;
    impl Adapter for SilentAdapter {
        fn actions(&self, _subject: &[Item]) -> Vec<Action> {
            Vec::new()
        }
    }

    struct NullFrontend;
    impl Frontend for NullFrontend {
        fn present(&self, _cards: &[CardSpec]) {}
    }

    struct ContainerProvider;
    impl Provider for ContainerProvider {
        fn search(&self, _query: &str) -> SearchResult {
            SearchResult::default()
        }

        fn registrations(&self) -> manifold_vocab::Registrations {
            manifold_vocab::Registrations {
                facets: vec![(Facet("container".into()), FacetContract::None)],
                attribute_names: Vec::new(),
            }
        }
    }

    struct PathProvider;
    impl Provider for PathProvider {
        fn search(&self, _query: &str) -> SearchResult {
            SearchResult::default()
        }

        fn registrations(&self) -> manifold_vocab::Registrations {
            manifold_vocab::Registrations {
                facets: vec![(
                    Facet("path".into()),
                    FacetContract::RequiresAttribute {
                        name: AttributeName::new("path"),
                        shape: AttributeShape::Text,
                    },
                )],
                attribute_names: Vec::new(),
            }
        }
    }

    struct BarePathAdapter;
    impl Adapter for BarePathAdapter {
        fn actions(&self, _subject: &[Item]) -> Vec<Action> {
            Vec::new()
        }

        fn registrations(&self) -> manifold_vocab::Registrations {
            manifold_vocab::Registrations {
                facets: vec![(Facet("path".into()), FacetContract::None)],
                attribute_names: Vec::new(),
            }
        }
    }

    #[test]
    fn roles_that_register_nothing_leave_the_registry_empty() {
        let core = Core::new(
            vec![Box::new(SilentProvider)],
            vec![Box::new(SilentAdapter)],
            Box::new(NullFrontend),
        )
        .expect("construction with no registrations must succeed");
        assert!(core.registry.lookup_facet(&Facet("container".into())).is_err());
    }

    #[test]
    fn one_role_registering_a_facet_makes_it_look_up() {
        let core = Core::new(vec![Box::new(ContainerProvider)], vec![], Box::new(NullFrontend))
            .expect("a single registration must succeed");
        assert_eq!(
            core.registry.lookup_facet(&Facet("container".into())),
            Ok(&FacetContract::None)
        );
    }

    #[test]
    fn two_roles_registering_the_same_facet_identically_succeeds() {
        let core = Core::new(
            vec![Box::new(ContainerProvider), Box::new(ContainerProvider)],
            vec![],
            Box::new(NullFrontend),
        )
        .expect("an identical re-registration must not conflict");
        assert_eq!(
            core.registry.lookup_facet(&Facet("container".into())),
            Ok(&FacetContract::None)
        );
    }

    #[test]
    fn conflicting_registrations_fail_and_name_the_facet() {
        let result = Core::new(
            vec![Box::new(PathProvider)],
            vec![Box::new(BarePathAdapter)],
            Box::new(NullFrontend),
        );
        match result {
            Err(RegistryError::ConflictingFacet { facet, .. }) => {
                assert_eq!(facet, Facet("path".into()));
            }
            Err(other) => panic!("expected a conflicting facet error, got {other:?}"),
            Ok(_) => panic!("expected a conflicting facet error, got Ok"),
        }
    }

    fn item_with_hints(glyph: &str, primary: &str) -> Item {
        Item {
            identity: primary.to_string(),
            kind: "Line".to_string(),
            facets: Default::default(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints {
                glyph: glyph.to_string(),
                primary: primary.to_string(),
            },
        }
    }

    #[test]
    fn card_spec_carries_the_items_glyph_and_primary() {
        let item = item_with_hints(">", "hello world");
        let spec = card_spec(&item);
        assert_eq!(spec.glyph, ">");
        assert_eq!(spec.primary, "hello world");
    }

    #[test]
    fn query_matches_expected_subset_case_insensitively() {
        let matching = card_spec(&item_with_hints(">", "Documentation.md"));
        let non_matching = card_spec(&item_with_hints(">", "readme.txt"));
        assert!(matches_query(&matching, "doc"));
        assert!(!matches_query(&non_matching, "doc"));
    }

    #[test]
    fn empty_query_matches_everything() {
        let spec = card_spec(&item_with_hints(">", "anything at all"));
        assert!(matches_query(&spec, ""));
    }
}
