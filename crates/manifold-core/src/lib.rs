//! The Core role (§4). Orchestration. The only role that knows both
//! Provider and Adapter exist (§5.2).

use std::time::Instant;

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
    /// When construction — including registration — finished (§1.2).
    /// Recorded because Core owns this phase of the query lifecycle, not
    /// because Core has any opinion on whether it should be reported;
    /// that decision belongs to whoever calls it.
    constructed_at: Instant,
}

/// Interval timestamps taken during `query` (§1.2). Core records these
/// because it already owns the stages they mark — provider search,
/// CardSpec conversion, render — not because timing is domain knowledge.
/// Core does not interpret these values, gate on them, or decide whether
/// they are reported; it only hands them back.
pub struct QueryTimings {
    pub providers_searched: Instant,
    pub cardspecs_built: Instant,
    pub frontend_finished: Instant,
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

        let constructed_at = Instant::now();

        Ok(Self {
            providers,
            adapters,
            registry,
            frontend,
            constructed_at,
        })
    }

    /// When construction finished, including registration (§1.2).
    pub fn constructed_at(&self) -> Instant {
        self.constructed_at
    }

    /// Runs as much of §7's pipeline as this slice implements:
    ///
    /// content arrives — every Provider is asked to search, and each
    /// decides for itself which of its own items match the query (§10.6:
    /// "A Provider supplies weight. Match quality is its own business")
    /// — then render (the resulting CardSpecs are handed to the
    /// Frontend). Core does not match and does not rank; it only
    /// converts and hands off what Providers already decided to return.
    ///
    /// Three gaps, marked rather than hidden. Sectioning and capability
    /// bidding — §7's other two stages — do not happen here: there is
    /// one unlabelled result set, and no Adapter is ever asked to bid.
    /// Nor does §10.6's actual ranking exist yet: with more than one
    /// Provider, Core would need to merge and order their results
    /// (§10.6: "Core owns final ordering and placement"), and right now
    /// it just concatenates them in provider order. Invisible today,
    /// because there is exactly one Provider.
    pub fn query(&self, query: &str) -> QueryTimings {
        let items: Vec<Item> = self
            .providers
            .iter()
            .flat_map(|provider| provider.search(query).items)
            .collect();
        let providers_searched = Instant::now();

        let specs: Vec<CardSpec> = items.iter().map(card_spec).collect();
        let cardspecs_built = Instant::now();

        self.frontend.present(&specs);
        let frontend_finished = Instant::now();

        QueryTimings {
            providers_searched,
            cardspecs_built,
            frontend_finished,
        }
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
            identity: manifold_vocab::Identity::from_str(primary),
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
}
