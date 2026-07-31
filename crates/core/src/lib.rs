//! The Core role (§4). Orchestration. The only role that knows both
//! Provider and Adapter exist (§5.2).

use std::time::Instant;

use manifold_adapter::Adapter;
use manifold_frontend::{Frontend, PresentedCard};
use manifold_provider::Provider;
use manifold_vocab::{Action, CardSpec, Identity, Item, Registry, RegistryError};

mod bindings;
mod interaction;
pub use bindings::{Bindings, Key, KeyCode, Modifiers, NamedKey};
pub use interaction::{Cursor, Entry, Intent, Interaction, Selection, subject};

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
    /// Where the user is, what they have marked, and what they have
    /// typed (§2, §4). Core owns all three; a Frontend only ever sends
    /// an `Intent` naming what happened.
    interaction: Interaction,
    /// The binding table (§9.5): what a `Key` means, and what each
    /// Frontend has reserved for itself. Starts with no reservations —
    /// a Frontend declares its own after construction, via `reserve_key`.
    bindings: Bindings,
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
            interaction: Interaction::new(),
            bindings: Bindings::new(),
        })
    }

    /// When construction finished, including registration (§1.2).
    pub fn constructed_at(&self) -> Instant {
        self.constructed_at
    }

    /// Applies one `Intent` (§4) to the interaction state Core owns.
    /// `results` is the current result set, in display order — the list
    /// `query` produced most recently. Threading it in here rather than
    /// storing it on `Core` is this slice's gap, not a design decision:
    /// `query` does not yet retain its own output between calls, so there
    /// is nothing yet for this method to read on its own. See `query`'s
    /// doc comment for the matching gap in the other direction (typing
    /// does not currently trigger a re-query).
    pub fn handle_intent(&mut self, intent: Intent, results: &[Identity]) {
        self.interaction.handle(intent, results);
    }

    /// Declares a key this session's Frontend needs for itself (§9.5) —
    /// an escape hatch, not an action. Called once per key, after
    /// construction; a Frontend that reserves nothing need never call
    /// this.
    pub fn reserve_key(&mut self, key: Key) {
        self.bindings.reserve(key);
    }

    /// What `key` means (§9.5, §1.1): the fixed table, minus whatever
    /// the Frontend has reserved for itself. `None` is a legitimate
    /// answer — an unbound key, or one the Frontend reserved, is not an
    /// error — and the caller decides what to do with it (a reserved key
    /// is the Frontend's own to handle; an unbound one is ignored).
    pub fn resolve_key(&self, key: Key) -> Option<Intent> {
        self.bindings.resolve(key)
    }

    /// Where the user is (§2).
    pub fn cursor(&self) -> &Cursor {
        &self.interaction.cursor
    }

    /// What the user has marked (§2).
    pub fn selection(&self) -> &Selection {
        &self.interaction.selection
    }

    /// The text input region's current buffer and text-cursor position
    /// (§2, §12.3).
    pub fn entry(&self) -> &Entry {
        &self.interaction.entry
    }

    /// The Subject (§2, §4.4): the Selection if non-empty, otherwise the
    /// Cursor's card. Computed on every call, never stored.
    pub fn subject(&self) -> Vec<&Identity> {
        self.interaction.subject()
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
    ///
    /// A fourth gap belongs to interaction rather than to §7 itself:
    /// this method neither retains its result set nor is triggered by
    /// `handle_intent` — typing into the Entry changes the buffer but
    /// does not re-run this pipeline. Once the Entry is the source of
    /// query text, the wiring point is here: `query` would read
    /// `self.entry().buffer()` instead of taking `query: &str`, and
    /// would be re-invoked whenever `handle_intent` changes that buffer.
    pub fn query(&self, query: &str) -> QueryTimings {
        let items = self.search_all(query);
        let providers_searched = Instant::now();

        // Cursor and Selection are computed here, by identity, and handed
        // across as bools rather than requiring the Frontend to do the
        // same comparison itself (see `PresentedCard`'s doc comment) —
        // Core owns both (§2) and this is the one place they are read
        // for presentation.
        let cursor = self.interaction.cursor.current();
        let presented: Vec<PresentedCard> = items
            .iter()
            .map(|item| PresentedCard {
                spec: card_spec(item),
                cursor: cursor == Some(&item.identity),
                selected: self.interaction.selection.contains(&item.identity),
            })
            .collect();
        let cardspecs_built = Instant::now();

        self.frontend.present(&presented);
        let frontend_finished = Instant::now();

        QueryTimings {
            providers_searched,
            cardspecs_built,
            frontend_finished,
        }
    }

    /// Every Provider's matching Items, concatenated (see `query`'s own
    /// doc comment for the merge/ordering gap this still has). Exposed
    /// beyond `query` only so the CLI's `--actions` scaffolding can look
    /// an item up by name without duplicating this loop; it carries no
    /// timing and does not render.
    pub fn find_items(&self, query: &str) -> Vec<Item> {
        self.search_all(query)
    }

    fn search_all(&self, query: &str) -> Vec<Item> {
        self.providers
            .iter()
            .flat_map(|provider| provider.search(query).items)
            .collect()
    }

    /// Which actions are offered on a single Item (§4.3, and §11's first
    /// two action states — declared, offered; nothing here invokes
    /// anything). Every Adapter is consulted independently with the same
    /// one-item subject and decides for itself whether it bids; Core
    /// does not order Adapters, does not prioritise one over another,
    /// and does not let one Adapter's result influence another's — it
    /// only merges what came back, deduplicating by `Action::id` and
    /// keeping the first Action seen for a given id.
    ///
    /// The default action (§4.3: derived from the Item's kind) is not
    /// implemented here. Kind is still a placeholder string in the files
    /// Provider (see its own doc comment), so there is nothing real yet
    /// to derive a default from — this is a gap, noted rather than faked
    /// with a guess at what "the" default should be.
    ///
    /// Only ever passes a one-item subject: §4.4's facet intersection
    /// over a set is for multi-select, which does not exist yet.
    pub fn actions_for(&self, item: &Item) -> Vec<Action> {
        let subject = std::slice::from_ref(item);
        let mut seen_ids = std::collections::BTreeSet::new();
        let mut merged = Vec::new();

        for adapter in &self.adapters {
            for action in adapter.actions(subject) {
                if seen_ids.insert(action.id.clone()) {
                    merged.push(action);
                }
            }
        }

        merged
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
        fn present(&self, _cards: &[PresentedCard]) {}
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

    fn core_with_both_capabilities() -> Core {
        Core::new(
            Vec::new(),
            vec![
                Box::new(manifold_adapter_file::FileAdapter),
                Box::new(manifold_adapter_container::ContainerAdapter),
            ],
            Box::new(NullFrontend),
        )
        .expect("the file and container capabilities must register without conflict")
    }

    fn item_with_facets(facets: &[&str]) -> Item {
        Item {
            identity: manifold_vocab::Identity::from_str("test"),
            kind: "Item".to_string(),
            facets: facets.iter().map(|f| Facet(f.to_string())).collect(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints::default(),
        }
    }

    #[test]
    fn a_file_item_receives_bids_from_the_file_capability_only() {
        let core = core_with_both_capabilities();
        let file_item = item_with_facets(&["path"]);

        let actions = core.actions_for(&file_item);
        let ids: Vec<_> = actions.iter().map(|action| action.id.as_str()).collect();

        assert_eq!(ids, ["copy", "delete"]);
    }

    #[test]
    fn a_directory_item_receives_bids_from_both_capabilities() {
        let core = core_with_both_capabilities();
        let dir_item = item_with_facets(&["path", "container"]);

        let actions = core.actions_for(&dir_item);
        let mut ids: Vec<_> = actions.iter().map(|action| action.id.as_str()).collect();
        ids.sort();

        // copy (file), delete (file), open (container) — copy is also
        // offered by the container capability, and must appear once.
        assert_eq!(ids, ["copy", "delete", "open"]);
    }

    #[test]
    fn an_action_id_offered_by_both_capabilities_appears_exactly_once() {
        let core = core_with_both_capabilities();
        let dir_item = item_with_facets(&["path", "container"]);

        let actions = core.actions_for(&dir_item);
        let copy_bids: Vec<_> = actions.iter().filter(|action| action.id == "copy").collect();

        assert_eq!(copy_bids.len(), 1, "expected exactly one copy action, got {copy_bids:?}");
    }

    #[test]
    fn an_item_with_no_matching_facets_receives_no_bids_without_erroring() {
        let core = core_with_both_capabilities();
        let bare_item = item_with_facets(&[]);

        let actions = core.actions_for(&bare_item);

        assert!(actions.is_empty());
    }

    #[test]
    fn both_capabilities_registering_alongside_the_files_provider_succeeds() {
        let dir = std::env::temp_dir().join(format!(
            "manifold-core-bidding-registration-check-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let files_provider = manifold_provider_files::FilesProvider::from_dir(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        let result = Core::new(
            vec![Box::new(files_provider)],
            vec![
                Box::new(manifold_adapter_file::FileAdapter),
                Box::new(manifold_adapter_container::ContainerAdapter),
            ],
            Box::new(NullFrontend),
        );

        assert!(
            result.is_ok(),
            "expected the files Provider and both capabilities to register without conflict, got {:?}",
            result.err()
        );
    }
}
