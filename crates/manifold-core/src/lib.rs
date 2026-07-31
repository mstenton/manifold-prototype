//! The Core role (§4). Orchestration. The only role that knows both
//! Provider and Adapter exist (§5.2).

use manifold_adapter::Adapter;
use manifold_provider::Provider;
use manifold_vocab::{Registry, RegistryError};

pub struct Core {
    providers: Vec<Box<dyn Provider>>,
    adapters: Vec<Box<dyn Adapter>>,
    /// Core holds the registry and owns nothing in it (§3.2) — this field
    /// stores contracts registered by Providers and Adapters, and Core
    /// never inspects what any of them mean.
    registry: Registry,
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
        })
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
        let core = Core::new(vec![Box::new(SilentProvider)], vec![Box::new(SilentAdapter)])
            .expect("construction with no registrations must succeed");
        assert!(core.registry.lookup_facet(&Facet("container".into())).is_err());
    }

    #[test]
    fn one_role_registering_a_facet_makes_it_look_up() {
        let core = Core::new(vec![Box::new(ContainerProvider)], vec![])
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
        )
        .expect("an identical re-registration must not conflict");
        assert_eq!(
            core.registry.lookup_facet(&Facet("container".into())),
            Ok(&FacetContract::None)
        );
    }

    #[test]
    fn conflicting_registrations_fail_and_name_the_facet() {
        let result = Core::new(vec![Box::new(PathProvider)], vec![Box::new(BarePathAdapter)]);
        match result {
            Err(RegistryError::ConflictingFacet { facet, .. }) => {
                assert_eq!(facet, Facet("path".into()));
            }
            Err(other) => panic!("expected a conflicting facet error, got {other:?}"),
            Ok(_) => panic!("expected a conflicting facet error, got Ok"),
        }
    }
}
