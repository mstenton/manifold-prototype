//! The Core role (§4). Orchestration. The only role that knows both
//! Provider and Adapter exist (§5.2).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    Arc,
    mpsc::{self, Receiver},
};
use std::time::{Duration, Instant};

use manifold_adapter::Adapter;
use manifold_integrator::Integrator;
use manifold_provider::{Provider, SourceAccess, score::Used};
use manifold_vocab::{
    Action, ActionId, Argument, ArgumentRequirement, Attachment, AttachmentRequest, Attribute,
    AttributeName, BindValue, CardKey, CardSlot, CardSpec, CommittedToken, CommittedTokenKind,
    Conditions, Control, ControlEmphasis, ControlId, CoreEffect, Detail, Disposition, EntryView,
    Exposure, IdentityKey, IntegratorEvent, InvocationRequest, Item, ItemId, Lease, LeaseElement,
    LiveOrdering, LiveResultSet, Meaning, Modifier, ModifierId, Order, Outcome, PanelField,
    PanelSpec, PanelValue, PanelVisual, Performer, Predicate, PremiseFailure, PremiseRequest,
    PresentationHints, PresentedCard, PresentedHint, PresentedPanel, PresentedSection,
    RaiseApplicationRequest, Registry, RegistryError, RelationName, RelationOffer, RequestKind,
    SecretPrompt, Section, SectionId, Sighting, SourceRequest, SourceResponse, SubscriptionName,
    Superseded, Unavailable, VisualProminence,
};

/// Core's ordinary result budget (§1.2). A Provider receives this limit so it
/// can stop before constructing results that no frontend may present.
const RESULT_BUDGET: usize = 50;

mod bindings;
mod interaction;
mod layer;
mod sigil;
mod usage;
pub use bindings::Bindings;
pub use interaction::{Cursor, Entry, Intent, Interaction, PendingCompletion, Selection, subject};
pub use layer::{Layer, LayerKind, LayerStack, PendingArgument, PopOutcome};
pub use manifold_vocab::{Key, KeyCode, Modifiers, NamedKey};

pub struct Core {
    /// Where choices are recorded and remembered (§10.6); none records nothing.
    usage: Option<usage::Usage>,
    /// Whether the Providers have been told what was chosen from them.
    reminded: bool,
    /// Each Provider's scope name, which the record files its things under.
    domains: Vec<Option<String>>,
    /// The window this session was invoked from, if it attached (§8.3).
    attachment: Option<Attachment>,
    /// The Provider that claimed that window: the root Layer's scope.
    rooted: Option<usize>,
    providers: Vec<Box<dyn Provider>>,
    /// Sightings folded into another card by the last root search, by the
    /// identity of the card that stands for them.
    folded: BTreeMap<ItemId, Vec<Item>>,
    /// The open action Layer's cards that act on a folded sighting.
    borrowed: BTreeMap<ActionId, Borrowed>,
    adapters: Vec<Box<dyn Adapter>>,
    /// Held the same way as `providers` and `adapters` — trait objects
    /// Core routes to without ever naming which one it holds (§4.2). Core
    /// depends on `manifold-integrator`, the trait crate, and never on an
    /// implementation (`docs/notes/repository-layout.md`'s external
    /// dependency rule) — the concrete Integrators a deployment binds are
    /// the wiring binary's choice, not Core's.
    integrators: Arc<Vec<Arc<dyn Integrator>>>,
    /// Core holds the registry and owns nothing in it (§3.2) — this field
    /// stores contracts registered by Providers and Adapters, and Core
    /// never inspects what any of them mean.
    registry: Registry,
    /// The current cards are retained so `render` can return a borrowed
    /// presentation. The borrow prevents another Core operation before the
    /// loop owner has presented this frame (§4, §9.1).
    presented_cards: Vec<PresentedCard>,
    presented_sections: Vec<PresentedSection>,
    /// Parallel to `presented_cards`: a Provider assignment for scope cards,
    /// or `None` for Core cards and the implicit default section (§9.2).
    presented_card_sections: Vec<Option<SectionId>>,
    /// Whether the last scope render answered typed text.
    searching: bool,
    /// Provider index and declaration, preserving the only section order a
    /// Provider can author (§9.2). Provider construction order resolves the
    /// otherwise-unspecified cross-Provider case (§10.6).
    declared_sections: Vec<(usize, Section)>,
    presented_panel: Option<PresentedPanel>,
    presented_hints: Vec<PresentedHint>,
    presented_placeholder: Option<String>,
    presented_tokens: Vec<CommittedToken>,
    /// The Layer depth the session began on, and how many tokens that took:
    /// a start expression (`begin`) is the floor, not a commitment to undo.
    /// One, and none, for a session that began plain.
    floor: usize,
    pinned: usize,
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
    /// What the last invocation reported (§11's last paragraph, §11.5): a
    /// resolved default action Core could not carry out, or a bid action
    /// invoked from an action Layer. `None` until `invoke_action` runs for
    /// the first time; nothing clears this on other intents — it is
    /// overwritten the next time `invoke_action` runs, success or not,
    /// which is the only place it is ever set. `Ok` is the structural fact
    /// an Integrator reported (§11's last paragraph); `Err` is one of
    /// §11.5's closed reasons. Typed state only, deliberately — no message
    /// string, no notify call (§13.2: where this is shown is undecided,
    /// and a string built now would be replaced rather than extended).
    last_outcome: Option<Result<Outcome, Unavailable>>,
    /// What is shown in place of a secret being typed.
    masked_tail: String,
    invocation_unavailable: BTreeMap<(usize, ActionId), Unavailable>,
    invocation_subject_unavailable: BTreeMap<ItemId, Unavailable>,
    search_unavailable: Vec<(Option<SectionId>, Unavailable)>,
    /// Which Providers are still waiting for an answer to the query they were
    /// last asked, and what each calls it (§7.1). Kept by author because an
    /// answer that lands re-runs only its own Provider, which must be able to
    /// clear its own entry and no one else's.
    awaiting: BTreeMap<usize, String>,
    /// What the entry shows trailing the query: `awaiting`, as text. `None`
    /// when everything has arrived.
    busy: Option<String>,
    /// Answered premises (§6.1, §6.2), keyed by the exact `PremiseRequest`
    /// an Adapter produced — not by Layer, not by item identity, so two
    /// different cards whose Adapter happens to produce an identical
    /// request share one cached answer (see `manifold-adapter-repository`'s
    /// own doc comment on why that sharing falls out of the request's
    /// shape rather than needing a grouping rule here). Keying and
    /// eviction are separate concerns: this map is never pruned by key,
    /// only cleared wholesale, and only when a Layer pops (`handle_intent`,
    /// `activate_control`) — a Layer is where a probe answer stops being
    /// likely to matter, not where it stops being valid.
    probe_cache: BTreeMap<PremiseRequest, (bool, Instant)>,
    relation_cache: BTreeMap<RelationCacheKey, RelationResolution>,
    attribute_cache: BTreeMap<AttributeCacheKey, AttributeResolution>,
    /// Subscriptions held by their declaring surface element (§6.2), never by
    /// a Layer or Scope. A Frontend that sends no report leaves this empty.
    leases: BTreeMap<LeaseElement, BTreeSet<SubscriptionName>>,
    bound_values: BTreeMap<(Lease, String), Result<String, Unavailable>>,
    event_receiver: Option<Receiver<IntegratorEvent>>,
    visibility: VisibilityReport,
    live_result_sets: Vec<(usize, LiveResultSet)>,
    live_rerun_due: BTreeMap<Lease, Instant>,
    live_rerun_last: BTreeMap<Lease, Instant>,
    live_rerun_authors: BTreeSet<usize>,
    /// What each Provider said of an Item's picture (see `picture_for`).
    picture_cache: BTreeMap<ItemId, Option<std::path::PathBuf>>,
    /// The subject of the open item Layer whose picture a source could not
    /// give in time, with the depth of that Layer. While it is the top Layer,
    /// the panel holds a lease for the picture's arrival (§6.2).
    pending_picture: Option<(usize, Item)>,
    query_changed: bool,
    sigils: Vec<sigil::Sigil>,
    /// Core-authored Provider-selection Modifiers (§4.2, §9.1, §10.1).
    /// The index is Core routing metadata and never reaches Provider search.
    scope_modifiers: Vec<(usize, Modifier)>,
    /// How each scope's card reads and looks, by its Modifier.
    scope_cards: BTreeMap<ModifierId, manifold_vocab::ScopeCard>,
    /// Parallel to `providers`: which sit out the global scope (§8.5).
    addressed_only: Vec<bool>,
    /// The user's `!` names and the scope each expands to (§12). Supplied by
    /// the session, so Core names no scope.
    bangs: Vec<(String, String)>,
    /// Providers consulted only to complete a typed value (§11.3). Kept apart
    /// from `providers` because they find no Items, and everything that counts
    /// Providers (a sole scope, section headings) must not count them.
    value_providers: Vec<Box<dyn Provider>>,
    /// Which Provider authored each Modifier identity it was offered (§10.1).
    /// Filled as candidates are generated, always before one can be committed,
    /// and never contradicted: an identity has one author.
    modifier_authors: std::cell::RefCell<BTreeMap<ModifierId, usize>>,
    /// What each declarative Modifier means, by the identity its Provider
    /// declared it with (its value, if it takes one, is not part of the key).
    /// Filled alongside `modifier_authors`. Core composes and evaluates these
    /// itself; the Provider that declared one is never handed it (§4.2).
    modifier_meanings: std::cell::RefCell<BTreeMap<ModifierId, Meaning>>,
    /// Scopes a global search can be carried into, and what each card says.
    fallbacks: Vec<(String, String, String)>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct RelationCacheKey {
    author: usize,
    item: ItemId,
    relation: RelationName,
    offering: usize,
}

#[derive(Clone)]
enum RelationResolution {
    Unresolved,
    Items(Vec<Item>),
    Nothing,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct AttributeCacheKey {
    author: usize,
    item: ItemId,
    name: AttributeName,
}

#[derive(Clone)]
enum AttributeResolution {
    Unresolved,
    Value(Attribute),
    Nothing,
}

/// What happened in response to an `Intent` that a caller needs to react
/// to, beyond the state mutation itself (§9.1). Only `Back` at the root
/// currently produces anything other than `Continue` — Core signals the
/// exit rather than deciding how a Frontend shuts down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntentOutcome {
    Continue,
    Exited,
}

/// Interval timestamps taken during `query` (§1.2). Core records these
/// because it already owns the stages they mark — provider search,
/// CardSpec conversion, render — not because timing is domain knowledge.
/// Core does not interpret these values, gate on them, or decide whether
/// they are reported; it only hands them back.
pub struct QueryTimings {
    pub providers_searched: Instant,
    pub cardspecs_built: Instant,
}

/// One frame of Core-owned presentation data. The loop owner presents it
/// before it may next mutate Core (§4, §9.1).
pub struct Presentation<'a> {
    pub entry: EntryView<'a>,
    pub panel: Option<&'a PresentedPanel>,
    pub cards: &'a [PresentedCard],
    /// Empty when every card belongs to the implicit default section, preserving
    /// the flat presentation for Providers that declare no sections (§9.2).
    pub sections: &'a [PresentedSection],
    /// The hint bar: a projection of the binding table (§9.5).
    pub hints: &'a [PresentedHint],
    pub timings: QueryTimings,
}

/// An action offered on a card that is really another sighting's (§5.13): its
/// own subject travels with it.
struct Borrowed {
    adapter: usize,
    action: Action,
    subject: Item,
}

/// The loop owner's advisory report of what it presented (§9.1). It carries
/// no semantic action and therefore cannot cause a render.
#[derive(Debug, Clone, Default)]
pub struct VisibilityReport {
    pub cards: BTreeSet<CardKey>,
    pub context_panel: bool,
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
        integrators: Vec<Box<dyn Integrator>>,
    ) -> Result<Self, RegistryError> {
        let mut registry = Registry::new();
        let (event_sender, event_receiver) = mpsc::channel();

        for provider in &providers {
            let declared = provider.registrations();
            for (facet, contract) in declared.facets {
                registry.register_facet(facet, contract)?;
            }
            for (name, shape) in declared.attribute_names {
                registry.register_attribute_name(name, shape)?;
            }
            for name in declared.lazy_attribute_names {
                registry.register_lazy_attribute_name(name)?;
            }
            for name in declared.relation_names {
                registry.register_relation_name(name)?;
            }
            if let Some(scope) = declared.scope {
                registry.register_scope_name(scope)?;
            }
        }

        let domains = providers
            .iter()
            .map(|provider| provider.registrations().scope.map(|scope| scope.0))
            .collect();

        // A session of one Provider is already addressed to it.
        let addressed_only = providers
            .iter()
            .map(|provider| providers.len() > 1 && provider.registrations().addressed_only)
            .collect();

        let scope_cards = providers
            .iter()
            .filter_map(|provider| {
                let declared = provider.registrations();
                let scope = declared.scope?;
                Some((
                    ModifierId::from_str(&format!("core:scope:{}", scope.0)),
                    declared.scope_card?,
                ))
            })
            .collect();
        let scope_modifiers = providers
            .iter()
            .enumerate()
            .filter_map(|(author, provider)| {
                provider.registrations().scope.map(|scope| {
                    (
                        author,
                        Modifier::new(
                            ModifierId::from_str(&format!("core:scope:{}", scope.0)),
                            &format!("@{}", scope.0),
                            "@",
                        ),
                    )
                })
            })
            .collect();

        for adapter in &adapters {
            let declared = adapter.registrations();
            for (facet, contract) in declared.facets {
                registry.register_facet(facet, contract)?;
            }
            for (name, shape) in declared.attribute_names {
                registry.register_attribute_name(name, shape)?;
            }
            for name in declared.lazy_attribute_names {
                registry.register_lazy_attribute_name(name)?;
            }
            for name in declared.relation_names {
                registry.register_relation_name(name)?;
            }
            for (kind, action_id) in adapter.default_for_kinds() {
                registry.register_default_action(kind, action_id)?;
            }
        }

        for integrator in &integrators {
            for kind in integrator.serves() {
                registry.register_request_kind(kind)?;
            }
            for kind in integrator.probes() {
                registry.register_request_kind(kind)?;
            }
            for name in integrator.subscriptions() {
                registry.register_subscription_name(name);
            }
            integrator.set_event_sender(event_sender.clone());
        }

        let integrators: Arc<Vec<Arc<dyn Integrator>>> =
            Arc::new(integrators.into_iter().map(Arc::from).collect());
        let source: Arc<dyn SourceAccess> = Arc::new(SourceRouter {
            integrators: Arc::clone(&integrators),
        });
        for provider in &providers {
            provider.initialize(Arc::clone(&source));
        }
        let live_result_sets: Vec<_> = providers
            .iter()
            .enumerate()
            .flat_map(|(author, provider)| {
                provider
                    .live_result_sets()
                    .into_iter()
                    .map(move |live| (author, live))
            })
            .collect();
        for (_, live) in &live_result_sets {
            registry.lookup_subscription_name(&live.subscription)?;
        }
        let constructed_at = Instant::now();

        Ok(Self {
            providers,
            adapters,
            integrators,
            registry,
            presented_cards: Vec::new(),
            presented_sections: Vec::new(),
            presented_card_sections: Vec::new(),
            searching: false,
            declared_sections: Vec::new(),
            presented_panel: None,
            presented_hints: Vec::new(),
            folded: BTreeMap::new(),
            borrowed: BTreeMap::new(),
            presented_placeholder: None,
            presented_tokens: Vec::new(),
            floor: 1,
            pinned: 0,
            constructed_at,
            interaction: Interaction::new(),
            bindings: Bindings::new(),
            last_outcome: None,
            masked_tail: String::new(),
            invocation_unavailable: BTreeMap::new(),
            invocation_subject_unavailable: BTreeMap::new(),
            search_unavailable: Vec::new(),
            awaiting: BTreeMap::new(),
            busy: None,
            probe_cache: BTreeMap::new(),
            relation_cache: BTreeMap::new(),
            attribute_cache: BTreeMap::new(),
            leases: BTreeMap::new(),
            bound_values: BTreeMap::new(),
            event_receiver: Some(event_receiver),
            visibility: VisibilityReport::default(),
            live_result_sets,
            live_rerun_due: BTreeMap::new(),
            live_rerun_last: BTreeMap::new(),
            live_rerun_authors: BTreeSet::new(),
            picture_cache: BTreeMap::new(),
            pending_picture: None,
            query_changed: false,
            sigils: vec![
                sigil::Sigil::new(
                    ':',
                    vec![sigil::SigilAuthority::Core(core_control_candidates)],
                ),
                sigil::Sigil::new('#', vec![sigil::SigilAuthority::Providers]),
                sigil::Sigil::new('@', vec![sigil::SigilAuthority::Scopes]),
            ],
            scope_modifiers,
            scope_cards,
            addressed_only,
            usage: None,
            reminded: false,
            domains,
            attachment: None,
            rooted: None,
            bangs: Vec::new(),
            value_providers: Vec::new(),
            modifier_authors: Default::default(),
            modifier_meanings: Default::default(),
            fallbacks: Vec::new(),
        })
    }

    /// Attaches the session to the window it was invoked from (§8.3). Called
    /// before the first render by an invocation that asks for it. With no
    /// window, or no window manager to say, the session is unattached.
    pub fn attach(&mut self) {
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        let request = SourceRequest {
            kind: RequestKind("attachment".into()),
            payload: Box::new(AttachmentRequest),
        };
        self.attachment = source
            .source(&request)
            .ok()
            .and_then(|response| response.payload.downcast::<Option<Attachment>>().ok())
            .and_then(|window| *window);
        if let Some(window) = &self.attachment {
            self.rooted = self
                .providers
                .iter()
                .position(|provider| provider.attach(window, &source));
        }
    }

    /// The `@name` that addresses the one Provider this session has, if it
    /// has exactly one and that Provider has a scope: what it is a mode of.
    pub fn sole_scope(&self) -> Option<String> {
        match (self.providers.len(), self.scope_modifiers.as_slice()) {
            (1, [(_, modifier)]) => Some(modifier.label.clone()),
            _ => None,
        }
    }

    /// Starts the session with an expression already committed, as if each
    /// of its tokens were typed and completed (`@files #hidden`). A token
    /// that does not commit (nothing offers it, or its Provider is not
    /// loaded) ends it there and is dropped, so a stale invocation opens
    /// plainly and never activates whatever the Cursor happens to be on.
    ///
    /// What it commits is pinned: this is the mode the session was opened
    /// as, so Escape beneath it exits and Backspace does not take it off.
    pub fn begin(&mut self, expression: &str) {
        for token in expression.split_whitespace() {
            let before = self.committed_tokens().len();
            let _ = self.set_buffer(token);
            self.handle_intent(Intent::Complete);
            if self.committed_tokens().len() == before {
                let _ = self.set_buffer("");
                break;
            }
        }
        self.floor = self.interaction.layers.depth();
        self.pinned = self.committed_tokens().len();
    }

    pub fn attachment(&self) -> Option<&Attachment> {
        self.attachment.as_ref()
    }

    /// Keeps the usage record at `path` (§10.6).
    pub fn record_usage_in(&mut self, path: std::path::PathBuf) {
        self.usage = Some(usage::Usage::new(path));
    }

    /// Records a choice of things a result list offered, with what had been
    /// typed to reach them.
    fn record_choice(&self, subject: &[Item]) {
        let Some(usage) = &self.usage else { return };
        for item in subject {
            let Some((author, typed)) = self.interaction.layers.listing_of(&item.identity) else {
                continue;
            };
            if let Some(domain) = &self.domains[author]
                && let Some(key) = self.providers[author].usage_key(item)
            {
                // Words that narrow the request name nothing.
                let typed: Vec<&str> = typed
                    .split_whitespace()
                    .filter(|word| !word.starts_with(['@', '#', '!', ':']))
                    .collect();
                usage.record(domain, &key, &typed.join(" ").to_lowercase());
            }
        }
    }

    fn used(&self, author: usize, item: &Item, typed: &str) -> Used {
        match (&self.usage, &self.domains[author]) {
            // With nothing typed there is nothing to refine, and the record
            // is not read.
            (Some(usage), Some(domain)) if !typed.is_empty() => self.providers[author]
                .usage_key(item)
                .map(|key| usage.used(domain, &key, typed))
                .unwrap_or_default(),
            _ => Used::default(),
        }
    }

    fn remind_providers(&mut self) {
        let Some(usage) = &self.usage else { return };
        if std::mem::replace(&mut self.reminded, true) {
            return;
        }
        for (provider, domain) in self.providers.iter().zip(&self.domains) {
            if let Some(domain) = domain {
                provider.remember(&usage.keys(domain));
            }
        }
    }

    /// When construction finished, including registration (§1.2).
    pub fn constructed_at(&self) -> Instant {
        self.constructed_at
    }

    /// Diffs the loop owner's post-present visibility report against held
    /// leases (§6.2, §9.1). This deliberately neither renders nor marks the
    /// query dirty: visibility is advisory realization state, not an Intent.
    pub fn report_visibility(&mut self, report: VisibilityReport) {
        self.visibility = report;
        self.refresh_leases();
    }

    fn refresh_leases(&mut self) {
        let mut wanted = BTreeMap::<LeaseElement, BTreeSet<SubscriptionName>>::new();
        for card in &self.presented_cards {
            if self.visibility.cards.contains(&card.key) {
                let subscriptions = card
                    .spec
                    .bound_slots
                    .iter()
                    .map(|slot| slot.subscription.clone())
                    .collect::<BTreeSet<_>>();
                if !subscriptions.is_empty() {
                    wanted.insert(LeaseElement::Card(card.key.clone()), subscriptions);
                }
            }
        }

        if self.visibility.context_panel
            && let Some(panel) = &self.presented_panel
        {
            let subscriptions = panel
                .spec
                .fields
                .iter()
                .flat_map(|field| std::iter::once(&field.value).chain(&field.progress))
                .filter_map(|value| value.binding.as_ref())
                .map(|binding| binding.subscription.clone())
                .chain(
                    panel
                        .spec
                        .heading
                        .binding
                        .as_ref()
                        .map(|binding| binding.subscription.clone()),
                )
                .chain(
                    panel
                        .spec
                        .visual
                        .as_ref()
                        .and_then(|visual| visual.image.binding.as_ref())
                        .map(|binding| binding.subscription.clone()),
                )
                .collect::<BTreeSet<_>>();
            if !subscriptions.is_empty() {
                wanted.insert(LeaseElement::ContextPanel, subscriptions);
            }
        }
        // A picture still outstanding for the open item Layer's panel: the
        // panel waits on it, so the panel holds the lease (§6.2).
        if self.visibility.context_panel && self.picture_is_awaited() {
            wanted
                .entry(LeaseElement::ContextPanel)
                .or_default()
                .extend(
                    self.providers
                        .iter()
                        .filter_map(|p| p.presents()?.picture_subscription()),
                );
        }
        for (author, live) in &self.live_result_sets {
            let element = match &live.section {
                // A section holds its lease while it has cards on screen.
                Some(section) => self
                    .presented_card_sections
                    .iter()
                    .any(|shown| shown.as_ref() == Some(section))
                    .then(|| LeaseElement::Section(section.clone())),
                // A whole listing holds it on the Selection View for as long
                // as the Provider contributes to what is listed. Nothing
                // needs to be shown yet, so it can wake from empty (§7.1).
                None => self
                    .listing_includes(*author)
                    .then_some(LeaseElement::SelectionView),
            };
            if let Some(element) = element {
                wanted
                    .entry(element)
                    .or_default()
                    .insert(live.subscription.clone());
            }
        }
        let held: BTreeSet<_> = self
            .leases
            .iter()
            .flat_map(|(element, subscriptions)| {
                subscriptions.iter().cloned().map(|subscription| Lease {
                    element: element.clone(),
                    subscription,
                })
            })
            .collect();
        let desired: BTreeSet<_> = wanted
            .iter()
            .flat_map(|(element, subscriptions)| {
                subscriptions.iter().cloned().map(|subscription| Lease {
                    element: element.clone(),
                    subscription,
                })
            })
            .collect();

        // Who serves a name is asked of each Integrator as the lease changes,
        // not read from what they listed when Core loaded: a family's members
        // come and go (§6.2), and a card for a device that was plugged in since
        // is bound to a name nothing listed. A name no one serves is a card
        // with nothing to bind, which shows its declared fallback; it is not a
        // reason to stop.
        for lease in desired.difference(&held) {
            for integrator in self
                .integrators
                .iter()
                .filter(|integrator| integrator.serves_subscription(&lease.subscription))
            {
                integrator.grant_lease(lease);
            }
        }
        for lease in held.difference(&desired) {
            for integrator in self
                .integrators
                .iter()
                .filter(|integrator| integrator.serves_subscription(&lease.subscription))
            {
                integrator.release_lease(lease);
            }
        }
        self.leases = wanted;
        // The context panel's last values outlive its lease. Leaving a Layer
        // releases them, and coming back would otherwise show the declared
        // fallback ("Nothing playing") until the Integrator answers again; the
        // old value is closer to the truth than that, and is replaced the
        // moment a fresh one arrives (§6.2, §10.5). Cards' values are not kept:
        // there are as many as there are cards ever shown.
        self.bound_values.retain(|(lease, _), _| {
            desired.contains(lease) || lease.element == LeaseElement::ContextPanel
        });
    }

    /// Whether the Provider at `author` contributes to the listing the top
    /// Layer shows: the same question `render_scope` answers when it fans a
    /// query out, asked without searching.
    fn listing_includes(&self, author: usize) -> bool {
        let top = self.interaction.layers.top();
        if !matches!(top.kind(), LayerKind::Scope { .. })
            || top.container().is_some()
            || top.pending_argument().is_some()
        {
            return false;
        }
        let buffer = top.tail().buffer().to_string();
        let (_, mut modifiers) = self.modifier_request(&buffer);
        modifiers.extend(self.interaction.layers.committed_modifiers());
        let scope_authors = self.scope_authors(&modifiers);
        Self::scope_allows(&self.addressed_only, author, &scope_authors)
    }

    pub fn take_event_receiver(&mut self) -> Option<Receiver<IntegratorEvent>> {
        self.event_receiver.take()
    }

    /// Returns false for an event already in flight after its lease released.
    pub fn bind_value(&mut self, event: BindValue) -> bool {
        if !self
            .leases
            .get(&event.lease.element)
            .is_some_and(|subscriptions| subscriptions.contains(&event.lease.subscription))
        {
            return false;
        }
        self.bound_values
            .insert((event.lease, event.field), event.value);
        true
    }

    /// Accepts the one Integrator event vocabulary (§6.2). Invalidation is a
    /// trigger only: Core later repeats the Provider question it already knows.
    pub fn handle_event(&mut self, event: IntegratorEvent) -> bool {
        match event {
            IntegratorEvent::BindValue(value) => self.bind_value(value),
            IntegratorEvent::Invalidate(lease) => self.invalidate(lease),
        }
    }

    /// Whether the top Layer is the item Layer a picture is outstanding for.
    fn picture_is_awaited(&self) -> bool {
        self.pending_picture
            .as_ref()
            .is_some_and(|(depth, _)| *depth == self.interaction.layers.depth())
    }

    /// A late picture: ask again, which the Integrator now answers from what
    /// it fetched, and put it in the open panel (§6.2, §9.4). The panel is
    /// the only thing changed; nothing is searched again.
    fn picture_arrived(&mut self, lease: &Lease) -> bool {
        if !self.picture_is_awaited()
            || !self
                .leases
                .get(&LeaseElement::ContextPanel)
                .is_some_and(|held| held.contains(&lease.subscription))
        {
            return false;
        }
        let Some((_, item)) = self.pending_picture.clone() else {
            return false;
        };
        let Some(path) = self.picture_for(&item) else {
            // Settled as none, or still outstanding: nothing to show either
            // way, but a settled answer ends the wait.
            if self.picture_cache.contains_key(&item.identity) {
                self.pending_picture = None;
            } else if let Some((depth, _)) = &mut self.pending_picture {
                *depth = self.interaction.layers.depth();
            }
            return false;
        };
        self.pending_picture = None;
        self.interaction.layers.top_mut().set_panel_picture(&path)
    }

    fn invalidate(&mut self, lease: Lease) -> bool {
        if lease.element == LeaseElement::ContextPanel {
            return self.picture_arrived(&lease);
        }
        if !matches!(
            lease.element,
            LeaseElement::Section(_) | LeaseElement::SelectionView
        ) || !self
            .leases
            .get(&lease.element)
            .is_some_and(|subscriptions| subscriptions.contains(&lease.subscription))
        {
            return false;
        }
        let now = Instant::now();
        let floor = Duration::from_millis(100);
        let due = self
            .live_rerun_last
            .get(&lease)
            .map_or(now + floor, |last| (*last + floor).max(now));
        self.live_rerun_due.entry(lease).or_insert(due);
        true
    }

    pub fn next_live_rerun(&self) -> Option<Instant> {
        self.live_rerun_due.values().min().copied()
    }

    pub fn run_due_live_reruns(&mut self) -> bool {
        let now = Instant::now();
        let due: Vec<_> = self
            .live_rerun_due
            .iter()
            .filter(|(_, due)| **due <= now)
            .map(|(lease, _)| lease.clone())
            .collect();
        if due.is_empty() {
            return false;
        }
        for lease in due {
            self.live_rerun_due.remove(&lease);
            self.live_rerun_last.insert(lease.clone(), now);
            let held_on = match &lease.element {
                LeaseElement::Section(section) => Some(Some(section)),
                LeaseElement::SelectionView => Some(None),
                _ => None,
            };
            if let Some(held_on) = held_on {
                self.live_rerun_authors.extend(
                    self.live_result_sets
                        .iter()
                        .filter(|(_, live)| {
                            live.section.as_ref() == held_on
                                && live.subscription == lease.subscription
                        })
                        .map(|(author, _)| *author),
                );
            }
        }
        true
    }

    /// Applies one `Intent` (§4) to the interaction state Core owns. The
    /// loop owner decides when to render and present the resulting state
    /// (§9.1).
    ///
    /// `Activate`, `ShowActions`, `Back`, `CursorDown`, `CursorUp`,
    /// `TextCursorRight`, `TextCursorLeft` and `Complete` are
    /// special-cased here rather than inside `Interaction::handle`,
    /// because each needs something that type does not have: `Activate`
    /// needs the Adapters, to bid actions for a pushed action Layer
    /// (§4.3), and now also needs to read a Control's own declaration
    /// when the Cursor is on one (§3.3, §4.2); `ShowActions` needs the
    /// same bidding, to push the same kind of action Layer directly
    /// (§4.4, §9.1, §11.2) rather than only as `Activate`'s fallback;
    /// `Back` needs to report exit-at-root to its caller (§9.1) rather
    /// than silently doing nothing; `CursorDown` and `CursorUp` need the
    /// Controls Core authors (§4.2, §9.1) prepended ahead of the Layer's
    /// own cards before the Cursor moves, and only Core can ask a
    /// Provider whether it owns the destination Back would return to;
    /// `TextCursorRight` and `TextCursorLeft` need the Adapters and
    /// Providers `advance` and `retreat` read at the tail's boundary
    /// (§1.1, amended — see their own doc comments), the same dependency
    /// `Activate`'s container-entering arm already has; `Complete` is
    /// listed here on the same footing, even though `complete` itself
    /// needs nothing beyond `Entry::commit_pending_completion` — every
    /// other key that crosses this boundary is decided here, not split
    /// between the two places by how much each one happens to need.
    /// Every other `Intent` is unaffected by any of this, so it still
    /// goes straight through to `Interaction::handle`.
    pub fn handle_intent(&mut self, intent: Intent) -> IntentOutcome {
        let query_before = matches!(
            intent,
            Intent::Insert(_) | Intent::DeleteBackward | Intent::Complete
        )
        .then(|| {
            let layers = &self.interaction.layers;
            (layers.depth(), layers.top().tail().buffer().to_string())
        });
        let outcome = match intent {
            Intent::PointAt(key) => {
                if self.presented_cards.iter().any(|card| card.key == key) {
                    self.interaction.layers.top_mut().cursor_mut().place(key);
                }
                IntentOutcome::Continue
            }
            Intent::Activate => self.activate(),
            Intent::Shortcut(key) => self.invoke_shortcut(key),
            Intent::ShowActions => self.show_actions(),
            // The floor is the root of this session: Escape there leaves.
            Intent::Back if self.interaction.layers.depth() <= self.floor && self.floor > 1 => {
                IntentOutcome::Exited
            }
            Intent::Back => match self.interaction.layers.pop() {
                PopOutcome::Popped => {
                    self.evict_probe_cache();
                    IntentOutcome::Continue
                }
                PopOutcome::ExitedAtRoot => IntentOutcome::Exited,
            },
            Intent::CursorDown => {
                match self.suggestion_keys() {
                    Some(keys) => self
                        .interaction
                        .layers
                        .top_mut()
                        .cursor_mut()
                        .move_down(&keys),
                    None => {
                        let leading = self.control_keys();
                        let trailing = self.fallback_keys();
                        self.interaction
                            .layers
                            .move_down_between(&leading, &trailing);
                    }
                }
                IntentOutcome::Continue
            }
            Intent::CursorUp => {
                match self.suggestion_keys() {
                    Some(keys) => self
                        .interaction
                        .layers
                        .top_mut()
                        .cursor_mut()
                        .move_up(&keys),
                    None => {
                        let leading = self.control_keys();
                        let trailing = self.fallback_keys();
                        self.interaction.layers.move_up_between(&leading, &trailing);
                    }
                }
                IntentOutcome::Continue
            }
            Intent::TextCursorRight => self.advance(),
            Intent::TextCursorLeft => self.retreat(),
            Intent::Complete => self.complete(),
            Intent::Insert(character) => {
                self.forget_refusal();
                self.insert(character)
            }
            Intent::DeleteBackward => {
                self.forget_refusal();
                self.delete_backward()
            }
            _ => {
                self.interaction.handle(intent);
                IntentOutcome::Continue
            }
        };

        // Returning to a Layer is not editing it: the one beneath keeps the
        // Cursor it was left with, as it does after Escape.
        self.query_changed |= query_before.is_some_and(|(depth, before)| {
            let layers = &self.interaction.layers;
            layers.depth() >= depth && before != layers.top().tail().buffer()
        });

        outcome
    }

    /// Typing, plus the way it commits without Tab (§12): a space closing an
    /// expression that already denotes exactly one Modifier.
    fn insert(&mut self, character: char) -> IntentOutcome {
        if character == ' '
            && matches!(
                self.interaction.layers.top().kind(),
                LayerKind::Scope { .. }
            )
            && let Some((modifier, rest)) = self.closed_modifier()
        {
            let awaiting = Self::awaits_value(&modifier);
            let outcome = self.commit_modifier(modifier);
            // Search text typed before the expression is still wanted.
            if !awaiting && !rest.is_empty() {
                self.interaction
                    .layers
                    .top_mut()
                    .tail_mut()
                    .set_buffer(&format!("{rest} "));
            }
            return outcome;
        }
        self.interaction.handle(Intent::Insert(character));
        IntentOutcome::Continue
    }

    /// The Modifier a space typed now would close, with the rest of the tail.
    /// Only at the end of the tail, and only when the token is a full label
    /// naming one card: ambiguous text stays a candidate (§12.3).
    fn closed_modifier(&self) -> Option<(Modifier, String)> {
        let tail = self.interaction.layers.top().tail();
        let buffer = tail.buffer();
        if tail.text_cursor() != buffer.len() || buffer.ends_with(char::is_whitespace) {
            return None;
        }
        let (range, token) = sigil::token_ranges(buffer).last()?;
        let expansion = self.expansion(token);
        let label = expansion.as_deref().unwrap_or(token);
        let mut exact: Vec<_> = self
            .modifier_candidates(token)
            .or_else(|| self.scope_candidates(token))?
            .into_iter()
            .filter(|candidate| candidate.label == label)
            .collect();
        exact.dedup_by(|a, b| a.id == b.id);
        match exact.as_slice() {
            [modifier] => Some((modifier.clone(), buffer[..range.start].trim().to_string())),
            _ => None,
        }
    }

    /// Backspace deletes what is behind the text cursor. With an empty tail
    /// that is the last commitment, whether a Modifier, a container or an
    /// action menu, so the Layer beneath returns as it was left (§1, §12).
    /// At the root there is none, and Backspace never exits.
    fn delete_backward(&mut self) -> IntentOutcome {
        let layers = &self.interaction.layers;
        let behind_is_a_layer =
            layers.top().tail().buffer().is_empty() && layers.depth() > self.floor.max(1);
        if !behind_is_a_layer {
            self.interaction.handle(Intent::DeleteBackward);
        } else if matches!(self.interaction.layers.pop(), PopOutcome::Popped) {
            self.evict_probe_cache();
        }
        IntentOutcome::Continue
    }

    /// Dispatches `Activate` by what kind of Layer is on top (§9.1):
    /// a Scope layer resolves the Subject's default action or opens an
    /// action Layer (§4.3, §4.4); an Action layer invokes whichever bid
    /// card the Cursor is on (§4.2, §11). Confirmation and Inspection are
    /// not constructed in this slice (argument resolution and inspection
    /// do not exist yet), so there is nothing for `Activate` to mean
    /// there either.
    fn activate(&mut self) -> IntentOutcome {
        match self.interaction.layers.top().kind() {
            LayerKind::Scope { .. } => self.activate_in_scope(),
            LayerKind::Item { .. } => self.activate_bid_action(),
            LayerKind::Confirmation { .. } => self.activate_control(),
            LayerKind::Inspection { .. } => IntentOutcome::Continue,
        }
    }

    /// The Scope-layer half of `activate` (§4.3, §4.4): resolves the
    /// Subject's default action if its kind has one, or pushes an action
    /// Layer if it does not.
    ///
    /// The Subject is read from the Scope layer *before* either branch
    /// (§5.13: an action Layer's subject is fixed at the moment it is
    /// pushed, from the Layer beneath), and the `Item`s a Subject's
    /// `ItemId`s name come from that same Scope layer's own result set
    /// (§9.1) — never re-searched and never handed in by a caller.
    fn activate_in_scope(&mut self) -> IntentOutcome {
        // Activation is uniform across Items, Actions and Controls
        // (§3.3, §4.2): whatever the Cursor is on declares what
        // activating it does, and Core dispatches on that declaration
        // rather than on which role produced the card. A Control card
        // takes this branch instead of falling into the Item-subject
        // logic below, which only ever knows how to read `ItemId`s.
        if matches!(
            self.interaction.layers.top().cursor().current(),
            Some(CardKey::Control(_))
        ) {
            return self.activate_control();
        }

        if let Some(modifier) = self.modifier_under_cursor() {
            return self.commit_modifier(modifier);
        }
        if self.commit_fallback() {
            return IntentOutcome::Continue;
        }

        if let Some(CardKey::Action(action_id)) = self.interaction.layers.top().cursor().current() {
            let Some(promoted) = self
                .interaction
                .layers
                .top()
                .promoted_actions()
                .iter()
                .find(|promoted| &promoted.action.id == action_id)
                .cloned()
            else {
                return IntentOutcome::Continue;
            };
            return self.dispatch_action(&promoted.action, promoted.adapter, &[promoted.subject]);
        }

        // §11.3, §1.1: on a Layer pushed to resolve a pending action's
        // requirement, this is what Enter resolves to — not a new
        // meaning, the same "act on the thing under the cursor" Enter
        // always means, applied to a context where the thing to do with
        // a candidate is supply it as the argument. This is checked
        // before the default-action logic below, so a candidate's own
        // kind (e.g. a directory affording Enter-to-drill-in) never gets
        // a say here: picking is the only thing Enter does on this kind
        // of Layer until Left/Right gain stack semantics (a separate,
        // not-yet-built task) give drilling in its own binding.
        if let Some(pending) = self.interaction.layers.top().pending_argument().cloned() {
            return self.pick_argument(&pending);
        }

        self.activate_item_card()
    }

    /// Enter on an Item card, wherever it is shown: its default action if its
    /// kind has one, else its own Layer (§4.4). One rule for a listing's card
    /// and for a card among another Item's related ones, so neither is special.
    fn activate_item_card(&mut self) -> IntentOutcome {
        let Some((subject_ids, subject_items)) = self.item_subject_on_top() else {
            return IntentOutcome::Continue;
        };

        if let Some((adapter, action)) = self.default_action_for(&subject_items) {
            return self.dispatch_action(&action, adapter, &subject_items);
        }

        self.push_item_layer_for(subject_ids, &subject_items);
        IntentOutcome::Continue
    }

    /// Right (§1.1, amended): moves the text cursor if there is text to
    /// its right, exactly as before. At the end of the tail it commits
    /// the card under the cursor and advances to whatever comes next —
    /// the movement §12.3 describes as "the Entry and the Layer stack are
    /// two renderings of one state" made literal: advancing through text
    /// and advancing through the stack are the same act, so this is the
    /// one place both are decided, on the same terms `activate_in_scope`
    /// already decides them for Enter.
    ///
    /// Meaningful only on a Scope layer with the Cursor on an Item — a
    /// Control has nothing to drill into, an Action layer's cards are not
    /// containers, and Confirmation/Inspection are not built. **Reached
    /// the same way regardless of a pending argument resolution (§11.3):**
    /// unlike `activate_in_scope`, this does not check
    /// `pending_argument` first, because Right's meaning does not change
    /// on that kind of Layer — only Enter's does (it picks there instead
    /// of drilling). This is what restores drilling on an
    /// argument-resolution Layer without giving Right a second meaning.
    ///
    /// On a container the Subject's default action supplies
    /// (`enter_container`, shared with `activate_in_scope`'s Enter path).
    /// On a leaf — no default action, or one that is not
    /// `CoreEffect::EnterContainer` — §12.3's next position would be the
    /// action position, which is not built (task constraint), so this
    /// commits nothing and simply stops: the key press is consumed, nothing
    /// about the Layer stack or the tail changes. Left undoes exactly the
    /// container case (`retreat`); there is nothing for it to undo in the
    /// leaf case because nothing happened.
    #[allow(clippy::collapsible_if)]
    fn advance(&mut self) -> IntentOutcome {
        let tail = self.interaction.layers.top().tail();
        if tail.text_cursor() < tail.buffer().len() {
            self.interaction.layers.top_mut().tail_mut().move_right();
            return IntentOutcome::Continue;
        }

        if !matches!(
            self.interaction.layers.top().kind(),
            LayerKind::Scope { .. }
        ) {
            return IntentOutcome::Continue;
        }
        if matches!(
            self.interaction.layers.top().cursor().current(),
            Some(CardKey::Control(_))
        ) {
            return IntentOutcome::Continue;
        }
        if self.commit_fallback() {
            return IntentOutcome::Continue;
        }

        let Some((_, subject_items)) = self.item_subject_on_top() else {
            return IntentOutcome::Continue;
        };

        if let Some((_, action)) = self.default_action_for(&subject_items) {
            if let (Performer::Core(CoreEffect::EnterContainer), [container]) =
                (action.performer, subject_items.as_slice())
            {
                self.enter_container(container);
            }
            // A leaf whose default action is something other than
            // `EnterContainer` has nowhere for this to attach either
            // (see the doc comment above) — falls through with nothing
            // changed, the same as no default action at all.
        }

        IntentOutcome::Continue
    }

    /// Left (§1.1, amended): moves the text cursor if there is text to
    /// its left, exactly as before. At the start of the tail it retreats
    /// — the exact inverse of `advance`'s container arm, in one press
    /// rather than an uncommit-then-delete pair (§1.1: "a half-committed
    /// token is a state §12.3's one-state claim has no room for"). What
    /// makes this the inverse rather than a second, separate pop:
    /// `LayerStack::pop` already discards the popped Layer's own tail and
    /// `committed_token` together with the rest of it, so popping is
    /// simultaneously "remove the last committed token" and "restore the
    /// Layer beneath exactly as it was left" — nothing here has to
    /// reconstruct either half.
    ///
    /// A Layer with nothing committed onto it — the root, an Action
    /// layer, a Layer pushed to resolve a pending argument via
    /// `dispatch_action` rather than by drilling — has no token to
    /// retreat through (`Layer::committed_token` reads `None` for all of
    /// these), so this is an honest no-op there, the same honesty
    /// `Entry::delete_backward` already has at an empty tail. Escape
    /// still pops any of these unconditionally (§9.1) — this is a second,
    /// narrower route to the same pop, not a replacement for it.
    fn retreat(&mut self) -> IntentOutcome {
        let tail = self.interaction.layers.top().tail();
        if tail.text_cursor() > 0 {
            self.interaction.layers.top_mut().tail_mut().move_left();
            return IntentOutcome::Continue;
        }

        if self.interaction.layers.top().committed_token().is_none() {
            return IntentOutcome::Continue;
        }

        match self.interaction.layers.pop() {
            PopOutcome::Popped => self.evict_probe_cache(),
            // Unreachable: a Layer carrying a committed token is never
            // the root (§9.1 — the root has no container binding, so
            // `committed_token` reads `None` there too, which the check
            // above already returned on). Handled rather than assumed,
            // since `pop`'s own contract already allows for it.
            PopOutcome::ExitedAtRoot => {}
        }
        IntentOutcome::Continue
    }

    /// Tab (§12): accepts the pending completion and commits the Cursor's
    /// card in one press. Its activation path is the same one Enter uses,
    /// so a container drills in while a leaf advances to its action
    /// position; completion is assisted entry to the same resolved state,
    /// not a second route to it. Right deliberately remains separate:
    /// §1.1 gives it text-cursor movement before its tail-boundary
    /// behavior, while Tab's one meaning is completion.
    fn complete(&mut self) -> IntentOutcome {
        if self.awaits_text() {
            return IntentOutcome::Continue;
        }
        let modifier = self
            .modifier_under_cursor()
            .or_else(|| self.current_modifier_candidate())
            .or_else(|| self.current_scope_candidate());
        if let Some(modifier) = modifier {
            return self.commit_modifier(modifier);
        }
        let tail_before = self.interaction.layers.top().tail().buffer().to_string();
        let depth_before = self.interaction.layers.depth();
        self.interaction
            .layers
            .top_mut()
            .tail_mut()
            .commit_pending_completion();
        let outcome = if self.tab_commits_item_subject() {
            self.commit_item_subject()
        } else {
            self.activate()
        };
        if self.interaction.layers.depth() > depth_before {
            self.interaction
                .layers
                .beneath_top_mut()
                .expect("a deeper stack always has a Layer beneath the top")
                .tail_mut()
                .set_buffer(&tail_before);
        }
        outcome
    }

    /// Whether Tab on the Cursor's card commits an Item as the subject (§12.4)
    /// rather than doing what Enter does. Any Layer showing Items, wherever they
    /// came from — a listing or another Item's related cards alike. Choosing an
    /// argument (§11.3) is still Enter's act, and a Control or Modifier card has
    /// no item identity to commit.
    fn tab_commits_item_subject(&self) -> bool {
        let top = self.interaction.layers.top();
        matches!(top.kind(), LayerKind::Scope { .. } | LayerKind::Item { .. })
            && top.pending_argument().is_none()
            && matches!(top.cursor().current(), Some(CardKey::Item(_)))
    }

    /// Tab on an Item (§12.4): commit it as a chip and open its Layer, the
    /// same flow §11.3 reaches from the Entry — a subject, then its actions.
    /// Unlike Enter this never runs the default action: committing a subject
    /// is choosing *what*, and the default action is a shortcut past choosing
    /// *how*. A container is the exception, since entering it is its own
    /// commitment (§8.2) and has a chip of its own.
    fn commit_item_subject(&mut self) -> IntentOutcome {
        let Some((subject_ids, subject_items)) = self.item_subject_on_top() else {
            return IntentOutcome::Continue;
        };
        if let Some((_, action)) = self.default_action_for(&subject_items)
            && let (Performer::Core(CoreEffect::EnterContainer), [container]) =
                (action.performer, subject_items.as_slice())
        {
            self.enter_container(container);
            return IntentOutcome::Continue;
        }
        self.push_item_layer_for(subject_ids, &subject_items);
        IntentOutcome::Continue
    }

    /// Commits either a request or Core scope Modifier through the single
    /// Modifier Layer push (§10.1, §12.3). Both Tab and activation reach
    /// here so the card's activation cannot diverge from completion.
    fn commit_modifier(&mut self, modifier: Modifier) -> IntentOutcome {
        // Choosing `#size` is choosing to give it a value: open the parenthesis
        // and keep typing, as an Entry would be typed. Nothing is committed
        // until there is a value to commit (§12, §11.3).
        if Self::awaits_value(&modifier) {
            let tail = self.interaction.layers.top().tail().buffer().to_string();
            let cursor = self.interaction.layers.top().tail().text_cursor();
            if let Some((range, _)) = sigil::token_ranges(&tail)
                .find(|(range, _)| range.contains(&cursor) || range.end == cursor)
            {
                let opened = format!("{}{}(", &tail[..range.start], modifier.label);
                self.interaction
                    .layers
                    .top_mut()
                    .tail_mut()
                    .set_buffer(&format!("{opened}{}", &tail[range.end..]));
            }
            return IntentOutcome::Continue;
        }
        // The chip stands for what was committed; the text is what was typed.
        // Completing the tail before the push would leave the completed word
        // behind it, so going back would show `#history` where `#h` was typed.
        // Popping must return the Layer exactly as it was left (§12), so the
        // typed text is kept and put back beneath the new Layer.
        let typed = self.interaction.layers.top().tail().buffer().to_string();
        let pending = self.interaction.layers.top().pending_argument().cloned();
        // A scope is its domain's own glyph and name, as its card shows it,
        // not the `@` it is typed with; anything else says what it declared.
        let (glyph, label, kind) = match self.scope_cards.get(&modifier.id) {
            Some(card) => (
                card.glyph.clone(),
                card.name.clone(),
                CommittedTokenKind::Scope,
            ),
            None => (
                modifier.glyph.clone(),
                modifier.name().to_string(),
                CommittedTokenKind::Modifier,
            ),
        };
        self.interaction.layers.push_scope_with_token(
            CommittedToken {
                key: CardKey::Modifier(modifier.id),
                label,
                glyph,
                kind,
            },
            pending,
        );
        self.interaction
            .layers
            .beneath_top_mut()
            .expect("a push leaves the Layer it came from beneath the top")
            .tail_mut()
            .set_buffer(&typed);
        IntentOutcome::Continue
    }

    /// Enters `container` (§8.2, §9.1's `CoreEffect::EnterContainer`):
    /// commits its token and pushes a Scope layer bound to it, carrying
    /// forward whatever pending argument resolution (§11.3) the Layer
    /// being left was carrying. Shared by `activate_in_scope`'s
    /// Enter-driven path and `advance`'s Right-driven path so drilling
    /// has exactly one implementation regardless of which key reached it
    /// (§12.3: the Entry and the Layer stack are one state).
    fn enter_container(&mut self, container: &Item) {
        // §12.3, §12.4: entering a container commits a token, in
        // lockstep with the push below — never one without the other.
        // Asked here, at the moment of the push, not precomputed for
        // every item a search returns (§1.2, and the Provider trait's
        // own doc comment on `commit`).
        let committed_token = self.commit_token_for(container);
        let pending = self.interaction.layers.top().pending_argument().cloned();
        self.interaction
            .layers
            .push_scope(container.clone(), committed_token, pending);
    }

    /// Shows the actions available on the current Subject (§4.4, §9.1,
    /// §11.2), bound to the intent of the same name: pushes the same kind
    /// of action Layer `activate_in_scope` falls back to when a Subject's
    /// kind supplies no default — same bidding (`push_item_layer_for`),
    /// same subject rules (`item_subject_on_top`), same Layer — reached
    /// directly rather than only as a consequence of that fallback. Only
    /// meaningful on a Scope layer, the one place §4.4's Subject is read
    /// from; a no-op on any other Layer kind, and a no-op when the Cursor
    /// is on a Control (§3.3, §4.2), which has no actions of its own to
    /// show.
    ///
    /// §1.1: this key means show-actions everywhere, including on a Layer
    /// pushed to resolve a pending argument (§11.3) — it opens the action
    /// Layer for whichever candidate the Cursor is on, exactly as it
    /// would on any other Scope layer. Picking a candidate as the
    /// argument is Enter's job (`activate_in_scope`), not this one.
    fn show_actions(&mut self) -> IntentOutcome {
        if !matches!(
            self.interaction.layers.top().kind(),
            LayerKind::Scope { .. } | LayerKind::Item { .. }
        ) {
            return IntentOutcome::Continue;
        }
        if matches!(
            self.interaction.layers.top().cursor().current(),
            Some(CardKey::Control(_))
        ) {
            return IntentOutcome::Continue;
        }

        let Some((subject_ids, subject_items)) = self.item_subject_on_top() else {
            return IntentOutcome::Continue;
        };

        self.push_item_layer_for(subject_ids, &subject_items);
        IntentOutcome::Continue
    }

    /// Picks the cursor's item as `pending`'s argument (§11.3) and
    /// invokes the action it belongs to, against `pending`'s own fixed
    /// subject — never the Subject of whichever Layer happens to be on
    /// top, which is the destination candidates, not what is being
    /// copied (§5.13). A no-op if the cursor is not on an Item (a Back
    /// Control, say) or names something not in this Layer's own result
    /// set — neither should happen given `own_keys`/`items` agree, but
    /// this does not assume it. Every candidate already carries
    /// `pending.required` by construction (`Core::render_scope`'s
    /// filtering step), so there is nothing left to re-check here.
    fn pick_argument(&mut self, pending: &PendingArgument) -> IntentOutcome {
        let Some(CardKey::Item(item_id)) =
            self.interaction.layers.top().cursor().current().cloned()
        else {
            return IntentOutcome::Continue;
        };
        let Some(argument) = self
            .interaction
            .layers
            .top()
            .items()
            .iter()
            .find(|item| item.identity == item_id)
            .cloned()
        else {
            return IntentOutcome::Continue;
        };

        self.invoke_action(
            &pending.action,
            pending.adapter,
            &pending.subject,
            Some(Argument::Item(&argument)),
        )
    }

    /// Activates `action` against `subject` (§11.3): invokes directly if
    /// it needs nothing beyond its subject, or pushes a Layer to resolve
    /// what it needs first — the one place either `activate_in_scope`'s
    /// non-`EnterContainer` fallthrough or `activate_bid_action` decides
    /// which, so an action with an argument requirement is handled
    /// identically regardless of which Layer it was activated from.
    fn dispatch_action(
        &mut self,
        action: &Action,
        adapter: usize,
        subject: &[Item],
    ) -> IntentOutcome {
        if let Performer::Core(effect) = action.performer {
            return self.dispatch_core_effect(effect, action, adapter, subject);
        }
        match &action.argument {
            None => self.invoke_action(action, adapter, subject, None),
            Some(requirement) => {
                let pending = PendingArgument {
                    action: action.clone(),
                    adapter,
                    subject: subject.to_vec(),
                    requirement: requirement.clone(),
                };
                match requirement {
                    ArgumentRequirement::Selection { .. } => {
                        self.interaction.layers.push_scope_for_pending(pending);
                    }
                    ArgumentRequirement::Confirmation => {
                        self.interaction
                            .layers
                            .push_confirmation(pending, confirmation_prompt(action, subject));
                    }
                    // Asked for by an outcome, never declared up front.
                    ArgumentRequirement::Secret(_) => {
                        return self.invoke_action(action, adapter, subject, None);
                    }
                    ArgumentRequirement::Text { initial } => {
                        self.invocation_unavailable
                            .remove(&(adapter, action.id.clone()));
                        self.interaction
                            .layers
                            .push_confirmation(pending, text_prompt(action, subject));
                        self.interaction
                            .layers
                            .top_mut()
                            .tail_mut()
                            .set_buffer(initial);
                    }
                }
                IntentOutcome::Continue
            }
        }
    }

    fn ask_for_secret(
        &mut self,
        prompt: SecretPrompt,
        action: &Action,
        adapter: usize,
        subject: &[Item],
    ) {
        self.invocation_unavailable
            .remove(&(adapter, action.id.clone()));
        let pending = PendingArgument {
            action: action.clone(),
            adapter,
            subject: subject.to_vec(),
            requirement: ArgumentRequirement::Secret(prompt),
        };
        self.interaction
            .layers
            .push_confirmation(pending, prompt.purpose.to_string());
    }

    /// What the top Layer is asking to be unlocked with, if it is.
    fn secret_prompt(&self) -> Option<SecretPrompt> {
        match self.interaction.layers.top().confirmation()?.0.requirement {
            ArgumentRequirement::Secret(prompt) => Some(prompt),
            _ => None,
        }
    }

    /// A refusal was of the text as it stood, so editing it clears the mark.
    fn forget_refusal(&mut self) {
        if let Some((pending, _)) = self.interaction.layers.top().confirmation()
            && self.awaits_text()
        {
            let key = (pending.adapter, pending.action.id.clone());
            self.invocation_unavailable.remove(&key);
        }
    }

    /// Invokes the action a requirement Layer holds, with what filled it.
    /// Typed text left blank fills nothing, so the action stays pending.
    fn invoke_pending(&mut self, pending: &PendingArgument) -> IntentOutcome {
        let typed = self
            .awaits_text()
            .then(|| self.interaction.layers.top().tail().buffer().to_string());
        let secret = matches!(pending.requirement, ArgumentRequirement::Secret(_));
        // Spaces alone are a blank name but may be a passphrase.
        if typed
            .as_ref()
            .is_some_and(|text| text.is_empty() || (!secret && text.trim().is_empty()))
        {
            return IntentOutcome::Continue;
        }
        let argument = typed.as_deref().map(|text| {
            if secret {
                Argument::Secret(text)
            } else {
                Argument::Text(text)
            }
        });
        self.invoke_action(&pending.action, pending.adapter, &pending.subject, argument)
    }

    /// Carries out an Action's declared Core effect (§11.1). Both a scope
    /// default and an action-layer card reach this one dispatch; Core reads
    /// the declaration, never the action id.
    fn dispatch_core_effect(
        &mut self,
        effect: CoreEffect,
        action: &Action,
        adapter: usize,
        subject: &[Item],
    ) -> IntentOutcome {
        match (effect, subject) {
            (CoreEffect::EnterContainer, [container]) => {
                self.record_choice(subject);
                self.enter_container(container);
                IntentOutcome::Continue
            }
            (CoreEffect::EnterContainer, _) => self.invoke_action(action, adapter, subject, None),
            (CoreEffect::PopLayer, _) => match self.interaction.layers.pop() {
                PopOutcome::Popped => {
                    self.evict_probe_cache();
                    IntentOutcome::Continue
                }
                PopOutcome::ExitedAtRoot => IntentOutcome::Exited,
            },
            (CoreEffect::Dismiss, _) => IntentOutcome::Exited,
            (CoreEffect::InvokePending, _) => {
                let Some((pending, _)) = self.interaction.layers.top().confirmation() else {
                    return self.invoke_action(action, adapter, subject, None);
                };
                let pending = pending.clone();
                self.invoke_pending(&pending)
            }
        }
    }

    /// Reads the Subject off the top Layer (§2, §4.4): its `ItemId`s and
    /// the `Item`s they name, both from that same Layer's own result set
    /// (§9.1) — never re-searched. `None` when there is nothing to be a
    /// Subject of, which `activate_in_scope` and `show_actions` both treat
    /// as "nothing to do" rather than an error.
    fn item_subject_on_top(&self) -> Option<(Vec<ItemId>, Vec<Item>)> {
        let subject_ids: Vec<ItemId> = self
            .interaction
            .layers
            .top()
            .item_subject()
            .into_iter()
            .cloned()
            .collect();
        if subject_ids.is_empty() {
            return None;
        }

        let subject_items: Vec<Item> = self
            .interaction
            .layers
            .top()
            .shown_items()
            .iter()
            .filter(|item| subject_ids.contains(&item.identity))
            .cloned()
            .collect();
        if subject_items.is_empty() {
            return None;
        }

        Some((subject_ids, subject_items))
    }

    /// Pushes an action Layer for `subject_items` (§4.3, §9.1): the one
    /// place bids are collected and the Layer pushed, shared by
    /// `activate_in_scope`'s §4.4 fallback and `show_actions` so opening
    /// an action Layer has exactly one implementation regardless of which
    /// intent reached it.
    fn push_item_layer_for(&mut self, subject_ids: Vec<ItemId>, subject_items: &[Item]) {
        let offered = self.offered_actions_for(subject_items);
        let mut action_authors: BTreeMap<_, _> = offered
            .iter()
            .map(|(adapter, action)| (action.id.clone(), *adapter))
            .collect();
        let mut actions: Vec<_> = offered.into_iter().map(|(_, action)| action).collect();
        for card in self.borrow_actions(subject_items) {
            action_authors.insert(card.id.clone(), self.borrowed[&card.id].adapter);
            actions.push(card);
        }
        // Which Provider listed an Item only keys the relation cache. An Item
        // reached from another item Layer was listed by none, and every
        // Provider is asked about it either way (`relation_items`), so it
        // takes the first key and nothing else about it changes.
        let authors: Vec<_> = subject_items
            .iter()
            .map(|item| {
                let author = self.author_for_visible_item(item).map_or(0, |(a, _)| a);
                (author, item.clone())
            })
            .collect();
        let related = authors
            .iter()
            .flat_map(|(author, item)| self.related_items_for(*author, item))
            .collect();
        self.pending_picture = None;
        let picture = match subject_items {
            [item] => self.picture_for(item),
            _ => None,
        };
        if let Some((depth, _)) = &mut self.pending_picture {
            // This Layer is about to be pushed on top of the current ones.
            *depth = self.interaction.layers.depth() + 1;
        }
        // One subject has facts to say; several have only a count (§13.1).
        let details = match subject_items {
            [item] => self.details_for(item, authors.first().map(|(author, _)| *author)),
            _ => Vec::new(),
        };
        // Whether the subject is its glyph (§9.4): asked of every Provider, as
        // `details` is, since it is what the Item is that decides.
        let lead = match subject_items {
            [item] => self
                .providers
                .iter()
                .find_map(|provider| provider.presents()?.panel_lead(item)),
            _ => None,
        };
        self.interaction.layers.push_item_layer_with_relations(
            subject_ids,
            actions,
            action_authors,
            related,
            action_panel(subject_items, details, picture, lead),
            item_token(subject_items),
        );
    }

    /// What every Provider says of `item`, joined (§13.1). Contributions are
    /// independent and Core does not read them; the one that listed the Item
    /// goes first, since it is what the Item most is, and the rest follow in
    /// the order the Providers were given.
    fn details_for(&self, item: &Item, listed_by: Option<usize>) -> Vec<Detail> {
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        let first = listed_by.filter(|author| *author < self.providers.len());
        first
            .into_iter()
            .chain((0..self.providers.len()).filter(|index| Some(*index) != first))
            .flat_map(|index| {
                self.providers[index]
                    .presents()
                    .map_or_else(Vec::new, |presents| presents.details(item, &source))
            })
            .collect()
    }

    /// The subject's picture, asked of every Provider once per Item while Core
    /// lives. A found picture is kept, and so is a definite "none", so a song
    /// without art does not cost a request every time its Layer opens. A
    /// source that could not answer is not remembered.
    fn picture_for(&mut self, item: &Item) -> Option<std::path::PathBuf> {
        if let Some(known) = self.picture_cache.get(&item.identity) {
            return known.clone();
        }
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        let mut answered = true;
        let mut found = None;
        for provider in &self.providers {
            match provider
                .presents()
                .map_or(Ok(None), |presents| presents.picture(item, &source))
            {
                Ok(Some(path)) => {
                    found = Some(path);
                    break;
                }
                Ok(None) => {}
                Err(_) => answered = false,
            }
        }
        if found.is_some() || answered {
            self.picture_cache
                .insert(item.identity.clone(), found.clone());
        } else {
            // Not remembered as "none": it may still arrive. The caller
            // knows the Layer's depth, so it records what is outstanding.
            self.pending_picture = Some((0, item.clone()));
        }
        found
    }

    fn author_for_visible_item(&self, item: &Item) -> Option<(usize, &Item)> {
        self.interaction
            .layers
            .top()
            .items()
            .iter()
            .zip(self.interaction.layers.top().item_authors())
            .find(|(candidate, _)| candidate.identity == item.identity)
            .map(|(item, author)| (*author, item))
    }

    /// The Action-layer half of `activate` (§4.2, §11): invokes whichever
    /// bid card the Cursor is on, against the fixed subject the Layer was
    /// pushed with (§4.4, §5.13) — never re-read from wherever the Layer
    /// beneath has since moved its own cursor to. An Action layer carries
    /// no Controls (§9.1), so unlike `activate_in_scope` there is no
    /// Control branch here — every card on this Layer is a bid Action.
    fn activate_bid_action(&mut self) -> IntentOutcome {
        let LayerKind::Item {
            subject,
            actions,
            action_authors,
            cursor,
            ..
        } = self.interaction.layers.top().kind()
        else {
            unreachable!(
                "activate_bid_action is only reached when the top Layer is an Action layer"
            );
        };

        if matches!(cursor.current(), Some(CardKey::Item(_))) {
            return self.activate_item_card();
        }
        let Some(CardKey::Action(action_id)) = cursor.current() else {
            return IntentOutcome::Continue;
        };
        let Some(action) = actions
            .iter()
            .find(|action| &action.id == action_id)
            .cloned()
        else {
            return IntentOutcome::Continue;
        };
        let subject_ids = subject.clone();
        let Some(adapter) = action_authors.get(&action.id).copied() else {
            return IntentOutcome::Continue;
        };
        if let Some(borrowed) = self.borrowed.get(&action.id) {
            let (action, subject) = (borrowed.action.clone(), borrowed.subject.clone());
            return self.dispatch_action(&action, adapter, &[subject]);
        }

        // The fixed subject is a set of `ItemId`s (§4.4, §5.13); the
        // `Item`s themselves live on the Scope layer beneath, which is
        // the same Layer this action Layer's subject was read from when
        // it was pushed (§9.1) — resolved fresh here rather than stored
        // on the Action layer a second time.
        let subject_items: Vec<Item> = self
            .interaction
            .layers
            .beneath_top()
            .map(|layer| {
                layer
                    .items()
                    .iter()
                    .filter(|item| subject_ids.contains(&item.identity))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        self.dispatch_action(&action, adapter, &subject_items)
    }

    /// Carries out `action` on `subject` (§4.2, §4.3, §11): reads
    /// `performer`, never `action.id`, to decide who can — Core's own
    /// state, or an Integrator reached outside the process. No
    /// `Performer::Core` effect reaches here today (`activate_in_scope`
    /// carries out `EnterContainer` directly, the one effect that
    /// exists, and it never falls through to this function for that
    /// case) — every other `Performer::Core` effect and every
    /// `Performer::Integrator` action lands here, and either way
    /// `last_outcome` is overwritten with what happened, success or not
    /// (§11.5: "availability is never silent").
    ///
    /// §6.1's second checkpoint lives here, immediately before
    /// `invoke_via_integrator` — the same premise `actions_for` already
    /// checked to offer this action in the first place, asked again
    /// rather than trusted from that first answer. A premise that no
    /// longer holds is reported as `Unavailable::NotApplicable` — the
    /// same reason a premise that never held at all would produce — and
    /// `invoke_via_integrator` is never reached, so this is distinct from
    /// whatever that function's own `Err` would mean: one says the
    /// action's precondition is gone, the other says carrying it out
    /// itself did not work.
    ///
    /// `invoke_via_integrator` now answers with one outcome *per request*
    /// (multi-item-subject task brief: "Adapters produce a list of
    /// requests") — `aggregate_outcome` folds that batch down to the
    /// single value `last_outcome` holds, deliberately without
    /// partial-failure semantics (see its own doc comment). `Ok(Outcome::SubjectGone)`
    /// is the one aggregate outcome Core reacts to structurally (§11's
    /// last paragraph, §5.13) — handed to `pop_layers_for_vanished_subject`
    /// with the whole original `subject`, unchanged: a batch that reaches
    /// `Ok` at all reached it because every request in it succeeded (see
    /// `aggregate_outcome`), so treating the whole fixed Subject as gone
    /// is correct here, not a guess. Core never learns *why* the subject
    /// is gone, only that it is.
    fn invoke_action(
        &mut self,
        action: &Action,
        adapter: usize,
        subject: &[Item],
        argument: Option<Argument<'_>>,
    ) -> IntentOutcome {
        let outcomes = match action.performer {
            // No second `Performer::Core` effect exists yet (§9.1's
            // `CoreEffect` is a closed set of one variant, carried out
            // directly above), so this is unreachable today rather than
            // a case this slice builds for — kept rather than `unwrap`,
            // since `performer` is a value this function receives, not
            // one it controls.
            Performer::Core(_) => vec![Err(Unavailable::NotApplicable)],
            Performer::Integrator => match self.premises_hold(action) {
                true => self.invoke_via_integrator(adapter, &action.id, subject, argument),
                false => vec![Err(Unavailable::NotApplicable)],
            },
        };

        let outcome = aggregate_outcome(outcomes);
        // Before the Layers unwind, while the listing it came from is there.
        if matches!(outcome, Ok(Outcome::Succeeded)) {
            self.record_choice(subject);
        }
        // The invocation may have changed what the premises asked about.
        self.evict_probe_cache();

        // The unwind rule: Layers pushed to construct this invocation —
        // an action Layer, and any Scope layers pushed above it while
        // resolving an argument (§11.3), including drill-in done while
        // browsing for one — pop once the invocation they exist to build
        // has completed successfully. Run *before* the `SubjectGone`
        // check below, on purpose: `unwind_invocation_layers` already
        // pops the action Layer whenever one was pushed (every path that
        // can produce `SubjectGone` goes through one), so by the time
        // `pop_layers_for_vanished_subject` looks at the top of the
        // stack, the Layer it exists to pop is usually already gone —
        // that call becomes a no-op rather than a second pop of the same
        // Layer. It still runs unconditionally on `SubjectGone`, because
        // it answers a different question than unwind does (see its own
        // doc comment): a Layer whose subject vanished but that was never
        // part of building *this* invocation is not something unwind
        // would ever remove.
        //
        // No unwind on `Err`: a failed invocation pops nothing, so the
        // Layers where it failed — the argument Layer, any drill-in done
        // while browsing for one — stay exactly as they were, in view,
        // ready to retry without being rebuilt from scratch. This matters
        // most for a destructive action: a failed delete must not read as
        // though it succeeded by dropping the person back to a listing.
        if outcome.is_ok() {
            self.unwind_invocation_layers();
        }

        if let Ok(Outcome::SubjectGone) = &outcome {
            self.evict_relations_for(subject);
            self.pop_layers_for_vanished_subject(subject);
        }

        // An action that already took an argument has nowhere to keep it
        // while a secret is asked for, and neither does a secret that did not
        // open anything: both are failures.
        let outcome = match outcome {
            Ok(Outcome::NeedsSecret(_)) if argument.is_some() => Err(Unavailable::Failed),
            other => other,
        };
        if let Ok(Outcome::NeedsSecret(prompt)) = outcome {
            self.ask_for_secret(prompt, action, adapter, subject);
            self.last_outcome = Some(outcome);
            return IntentOutcome::Continue;
        }

        self.last_outcome = Some(outcome);
        if let Some(Err(reason)) = &self.last_outcome {
            self.invocation_unavailable
                .insert((adapter, action.id.clone()), reason.clone());
            for item in subject {
                self.invocation_subject_unavailable
                    .insert(item.identity.clone(), reason.clone());
            }
        }
        match action.disposition {
            Disposition::Stay => IntentOutcome::Continue,
            Disposition::Dismiss => IntentOutcome::Exited,
            Disposition::DismissOnSuccess
                if self.last_outcome.as_ref().is_some_and(Result::is_ok) =>
            {
                IntentOutcome::Exited
            }
            Disposition::DismissOnSuccess => IntentOutcome::Continue,
        }
    }

    /// Pops every Layer pushed to construct the invocation that just
    /// completed successfully (`invoke_action`'s own doc comment states
    /// the rule). Structural, not declared: no action opts in or out, and
    /// this never reads `action.id` or an Integrator's identity — it
    /// walks down from the top of the stack while a Layer is an action
    /// Layer, a confirmation Layer, or a Scope layer still carrying an
    /// argument resolution in progress (`Layer::pending_argument`, §11.3),
    /// and stops at the first Layer that is neither. That first Layer is,
    /// structurally, always the Layer the action was invoked from: an
    /// action Layer's subject is fixed at push time from the Layer
    /// beneath it (§4.4, §5.13), and every Scope layer pushed above it
    /// while resolving an argument carries the same fixed `pending`
    /// forward unchanged (`LayerStack::push_scope`'s own doc comment),
    /// so the chain from the action Layer to wherever browsing for the
    /// argument stopped is contiguous — nothing outside it ever carries a
    /// `pending`, and nothing inside it is ever anything but one of these
    /// construction kinds.
    ///
    /// A no-op when nothing was pushed to build this invocation — an
    /// action with no argument requirement, invoked directly from a Scope
    /// layer with no action Layer ever pushed for it — because the first
    /// Layer checked already fails the walk's own condition, matching
    /// "unwind to the Layer the action was invoked from" when that Layer
    /// is already the one on top.
    ///
    /// Evicts the probe cache and marks every Scope layer's captured
    /// result set stale (§6.2, §7.1) exactly when something actually
    /// popped — the same two side effects every other pop in this file
    /// carries out together, and needed here for the same reason as
    /// `pop_layers_for_vanished_subject`: the Layer landed on may have
    /// been the one a destructive action's subject was selected from, and
    /// its captured result set is what still shows the now-gone item
    /// until the next search replaces it.
    fn unwind_invocation_layers(&mut self) {
        let mut popped_any = false;
        loop {
            let top = self.interaction.layers.top();
            let is_invocation_construction = match top.kind() {
                LayerKind::Item { .. } => true,
                LayerKind::Scope { .. } => top.pending_argument().is_some(),
                LayerKind::Confirmation { .. } => true,
                LayerKind::Inspection { .. } => false,
            };
            if !is_invocation_construction {
                break;
            }
            match self.interaction.layers.pop() {
                PopOutcome::Popped => popped_any = true,
                // Unreachable: the root is always a Scope layer with no
                // argument resolution in progress (nothing ever assigns
                // one to it), so the walk's own condition above already
                // stops before `pop` could ever be asked to remove it.
                // Handled rather than assumed, since `pop`'s contract
                // already allows for it.
                PopOutcome::ExitedAtRoot => break,
            }
        }
        if popped_any {
            self.evict_probe_cache();
            self.interaction.layers.mark_scope_layers_stale();
        }
    }

    /// Reacts to an outcome reporting `subject` gone (§11's last
    /// paragraph, §5.13): pops every Layer whose fixed subject is that
    /// thing (`LayerStack::pop_layers_with_subject`) — the existing
    /// `pop`, never a second path to the same effect — then, only if
    /// something actually popped, marks every Scope layer's own captured
    /// set stale (`LayerStack::mark_scope_layers_stale`). The Layer
    /// `handle_intent` lands back on picks that up on the render it
    /// already takes next (§7.1's uncaused re-run: the Cursor reanchors
    /// by identity, the same machinery a live event already drives, not
    /// the typing case that resets to the top) — this function does not
    /// render or search anything itself, only marks what a Layer already
    /// holds as no longer trustworthy. A deeper Layer gets the same mark
    /// without being asked to re-query yet, since re-running the whole
    /// stack here would consult a Provider for Layers nobody has reached.
    ///
    /// Core reads only `subject`'s identities here — never the action
    /// that produced this outcome, and never anything Integrator-specific
    /// — which is what keeps this ignorant of *why* the subject vanished.
    ///
    /// **Answers a different question than `unwind_invocation_layers`,
    /// even though `invoke_action` calls both on the same `SubjectGone`
    /// outcome.** Unwind removes Layers that existed to build this
    /// invocation, by walking down from the top; this removes Layers
    /// *anywhere in the stack* whose fixed subject no longer exists, by
    /// checking each one's own recorded subject, regardless of whether it
    /// had anything to do with the invocation that just ran. In every
    /// case reachable today the two overlap — the only kind of Layer this
    /// function ever pops is an action Layer, and every path that can
    /// produce `SubjectGone` pushes one, so `unwind_invocation_layers`
    /// (called first, unconditionally on success) has already popped it
    /// by the time this runs. `pop_layers_with_subject` then finds no
    /// action Layer left on top whose subject matches and returns
    /// `false`, so this is a real no-op, not a second pop of the same
    /// Layer — kept anyway, because unwind's own walk stops at the first
    /// Layer that is not part of building the invocation, and nothing
    /// prevents a *different*, unrelated action Layer from sitting lower
    /// in the stack with the same subject once more than one can exist at
    /// once.
    fn pop_layers_for_vanished_subject(&mut self, subject: &[Item]) {
        let gone: BTreeSet<ItemId> = subject.iter().map(|item| item.identity.clone()).collect();
        if self.interaction.layers.pop_layers_with_subject(&gone) {
            self.evict_probe_cache();
            self.interaction.layers.mark_scope_layers_stale();
        }
    }

    /// Resolves an Integrator for `action_id` and carries out every
    /// request it produces (§4.2): asks every Adapter, in turn, whether
    /// it recognises `action_id` and can produce a (possibly empty) list
    /// of requests for it — the same "ask everyone, take the first
    /// answer" routing `commit_token_for` and `back_presentation_for`
    /// already use, because no Adapter names another role, and
    /// `actions_for`'s merge has already thrown away which Adapter's bid
    /// produced which `Action` (§4.3 dedicates that choice to the first
    /// Adapter seen, by design, and does not keep a second map back to
    /// it). The first Adapter whose list is *non-empty* wins, the same
    /// way `Option::find_map` chose the first `Some` before this took a
    /// list instead of one request.
    ///
    /// **How many requests come back is the answering Adapter's own
    /// decision, never Core's** (multi-item-subject task brief): deleting
    /// four files is four requests, zipping four files is one. Core does
    /// not ask why there are that many — it simply routes each one to
    /// whichever Integrator serves its kind and collects one outcome per
    /// request, in the same order, for `invoke_action`'s
    /// `aggregate_outcome` to fold.
    ///
    /// No Adapter answering with anything, or no Integrator declaring it
    /// serves a given request's kind, is `Unavailable::NotApplicable`
    /// either way (§11.5) — "no Integrator is bound for this" is a
    /// legitimate, permanent answer for a deployment that never binds one
    /// (§4.1), not a development-time placeholder. No Adapter answering
    /// at all is reported as one such outcome, not zero — `invoke_action`
    /// always has at least one outcome to fold, whether or not any
    /// request was ever produced.
    fn invoke_via_integrator(
        &self,
        adapter: usize,
        action_id: &ActionId,
        subject: &[Item],
        argument: Option<Argument<'_>>,
    ) -> Vec<Result<Outcome, Unavailable>> {
        let requests = self
            .adapters
            .get(adapter)
            .map(|adapter| adapter.invoke(action_id, subject, argument));

        let Some(requests) = requests.filter(|requests| !requests.is_empty()) else {
            return vec![Err(Unavailable::NotApplicable)];
        };

        requests
            .iter()
            .map(|request| {
                if self.registry.lookup_request_kind(&request.kind).is_err() {
                    return Err(Unavailable::NotApplicable);
                }
                let Some(integrator) = self
                    .integrators
                    .iter()
                    .find(|integrator| integrator.serves().contains(&request.kind))
                else {
                    return Err(Unavailable::NotApplicable);
                };
                match integrator.invoke(request) {
                    Ok(Outcome::ShownIn(applications)) => {
                        self.raise(applications);
                        Ok(Outcome::Succeeded)
                    }
                    outcome => outcome,
                }
            })
            .collect()
    }

    /// Brings forward the window an action's effect landed in (§11). Whether
    /// that works says nothing about whether the action did, so a session
    /// with nothing that manages windows, or none found, is left as it is.
    fn raise(&self, applications: Vec<String>) {
        let kind = RequestKind("application-raise".into());
        if let Some(integrator) = self
            .integrators
            .iter()
            .find(|integrator| integrator.serves().contains(&kind))
        {
            let _ = integrator.invoke(&InvocationRequest {
                kind,
                payload: Box::new(RaiseApplicationRequest { applications }),
            });
        }
    }

    /// Whether `action` may be offered or invoked right now (§6.1,
    /// §11.1): trivially `true` for an action with no premise —
    /// `FileAdapter`'s copy and delete, whose only condition is the facet
    /// match already performed to bid at all — and otherwise whatever
    /// `probe` answers, with a probe error folded into "does not hold"
    /// rather than propagated: at both checkpoints, an unanswerable
    /// premise and a premise that answered false mean the same thing to
    /// the caller — this action is not available — even though `probe`
    /// itself keeps the two distinguishable via `Result` for whoever
    /// wants the reason.
    fn premises_hold(&mut self, action: &Action) -> bool {
        self.check_premises(action)
            .iter()
            .all(|(_, result)| matches!(result, Ok(true)))
    }

    fn check_premises(
        &mut self,
        action: &Action,
    ) -> Vec<(PremiseFailure, Result<bool, Unavailable>)> {
        action
            .premises
            .iter()
            .map(|request| (request.failure, self.probe(request)))
            .collect()
    }

    /// Answers `request` (§6.1, §6.2): a cached answer, if one exists and
    /// is still fresh under the serving Integrator's own declared policy,
    /// or a fresh probe — routed to whichever Integrator declares it in
    /// `probes()`, the same "ask every Integrator, take the first match"
    /// routing `invoke_via_integrator` uses for invocation. Never called
    /// except from a checkpoint that is actually deciding whether to
    /// offer or invoke something (§6.2: "nothing runs that has not been
    /// asked for") — there is no timer, no background task, and no other
    /// call site.
    ///
    /// `Err(Unavailable::NotApplicable)` when no Integrator declares this
    /// request at all — the same permanent, legitimate answer
    /// `invoke_via_integrator` gives for a deployment that never bound
    /// one (§4.1) — nothing is cached for that case, since there is
    /// nothing that could ever become fresh or stale about an Integrator
    /// that does not exist.
    fn probe(&mut self, request: &PremiseRequest) -> Result<bool, Unavailable> {
        if self.registry.lookup_request_kind(&request.kind).is_err() {
            return Err(Unavailable::NotApplicable);
        }
        let Some(index) = self
            .integrators
            .iter()
            .position(|integrator| integrator.probes().contains(&request.kind))
        else {
            return Err(Unavailable::NotApplicable);
        };

        let fresh_cached_answer = self.probe_cache.get(request).filter(|(_, checked_at)| {
            checked_at.elapsed() < self.integrators[index].probe_freshness(request.kind.clone())
        });
        if let Some((answer, _)) = fresh_cached_answer {
            return Ok(*answer);
        }

        let answer = self.integrators[index].probe(request)?;
        self.probe_cache
            .insert(request.clone(), (answer, Instant::now()));
        Ok(answer)
    }

    /// Drops every cached probe answer (§6.2): called whenever a Layer
    /// pops (`handle_intent`'s `Back` arm, `activate_control`'s
    /// `PopLayer` arm — the only two places `LayerStack::pop` is ever
    /// called), on the reasoning §6.2 states directly — a Layer is a
    /// reasonable point to consider its probe answers unlikely to be
    /// needed again. Keyed answers and this eviction are deliberately
    /// separate mechanisms: eviction here is wholesale, by pop event, not
    /// a lookup keyed on which Layer asked for which answer, because
    /// nothing about `probe_cache`'s key (the request itself) records
    /// which Layer produced it.
    fn evict_probe_cache(&mut self) {
        self.probe_cache.clear();
    }

    fn evict_relations_for(&mut self, subject: &[Item]) {
        let gone: BTreeSet<_> = subject.iter().map(|item| &item.identity).collect();
        self.relation_cache
            .retain(|key, _| !gone.contains(&key.item));
    }

    /// Activating the Control the Cursor is on (§3.3, §4.2, §9.1). Reads
    /// `self.controls()` — the same authoring Core does at render time —
    /// and the Cursor's `CardKey`, rather than assuming which Control it
    /// must be. Dispatch reads the Control's declared effect, never its id.
    fn activate_control(&mut self) -> IntentOutcome {
        let Some(CardKey::Control(id)) = self.interaction.layers.top().cursor().current().cloned()
        else {
            return IntentOutcome::Continue;
        };
        let Some(control) = self
            .visible_controls()
            .into_iter()
            .find(|control| control.id == id)
        else {
            return IntentOutcome::Continue;
        };

        match control.performer {
            Performer::Core(CoreEffect::PopLayer) => match self.interaction.layers.pop() {
                PopOutcome::Popped => {
                    self.evict_probe_cache();
                    IntentOutcome::Continue
                }
                // Unreachable in practice: Back is never authored onto
                // the root (§9.1), so popping the Layer it is on never
                // pops the root. Handled rather than assumed anyway,
                // since `pop`'s contract already allows for it.
                PopOutcome::ExitedAtRoot => IntentOutcome::Exited,
            },
            Performer::Core(CoreEffect::InvokePending) => {
                let Some((pending, _)) = self.interaction.layers.top().confirmation() else {
                    return IntentOutcome::Continue;
                };
                let pending = pending.clone();
                self.invoke_pending(&pending)
            }
            Performer::Core(CoreEffect::Dismiss) => IntentOutcome::Exited,
            _ => IntentOutcome::Continue,
        }
    }

    /// The Controls Core authors onto the current top Layer (§3.3, §4.2,
    /// §9.1): a container-bound Scope layer's Back Control, or a
    /// confirmation Layer's Cancel and Confirm (§11.4) — its flow shape
    /// deliberately gets no Back Control. Completion authors nothing here
    /// (§12.2): ghost text is a read of the Cursor's own item, not a
    /// Control.
    ///
    /// Asked fresh here rather than stored on the Layer: Back's label and
    /// glyph depend on whoever owns the Layer it would return to, and
    /// that answer is only ever needed at the point a Control is
    /// authored (render, or an `Activate` that lands on one) — not
    /// precomputed for a Layer nothing has looked at yet.
    fn controls(&self) -> Vec<Control> {
        if let Some((pending, _)) = self.interaction.layers.top().confirmation()
            && self.awaits_text()
        {
            // Enter in the entry means "use what I typed", so submitting is
            // where the Cursor starts, the reverse of a confirmation.
            let (label, glyph) = match pending.requirement {
                ArgumentRequirement::Secret(_) => ("Unlock".to_string(), "\u{f09c}".to_string()),
                _ => (pending.action.label.clone(), pending.action.glyph.clone()),
            };
            return vec![
                Control {
                    id: confirm_control_id(),
                    label,
                    glyph,
                    performer: Performer::Core(CoreEffect::InvokePending),
                    emphasis: ControlEmphasis::Normal,
                    default_cursor_eligible: true,
                    sigil_addressable: false,
                },
                Control {
                    id: cancel_control_id(),
                    label: "Cancel".to_string(),
                    glyph: "\u{f060}".to_string(),
                    performer: Performer::Core(CoreEffect::PopLayer),
                    emphasis: ControlEmphasis::Normal,
                    default_cursor_eligible: false,
                    sigil_addressable: false,
                },
            ];
        }
        if matches!(
            self.interaction.layers.top().kind(),
            LayerKind::Confirmation { .. }
        ) {
            return vec![
                Control {
                    id: cancel_control_id(),
                    label: "Cancel".to_string(),
                    glyph: "\u{f060}".to_string(),
                    performer: Performer::Core(CoreEffect::PopLayer),
                    emphasis: ControlEmphasis::Normal,
                    default_cursor_eligible: true,
                    sigil_addressable: false,
                },
                Control {
                    id: confirm_control_id(),
                    label: "Confirm".to_string(),
                    glyph: "\u{f071}".to_string(),
                    performer: Performer::Core(CoreEffect::InvokePending),
                    emphasis: ControlEmphasis::Destructive,
                    default_cursor_eligible: false,
                    sigil_addressable: false,
                },
            ];
        }

        if self.interaction.layers.top().container().is_none() {
            return Vec::new();
        }

        let destination = self.interaction.layers.beneath_top().expect(
            "a container-bound Layer is never the root, so a Layer beneath it always exists",
        );
        let presentation = self.back_presentation_for(destination);

        vec![Control {
            id: back_control_id(),
            label: presentation.primary,
            glyph: presentation.glyph,
            performer: Performer::Core(CoreEffect::PopLayer),
            emphasis: ControlEmphasis::Normal,
            // §7.1, §10.6: Back is always available and never what was
            // being looked for, so it declares itself ineligible to be
            // where a fresh Cursor lands — the same property `establish`
            // reads to keep a first-time landing from being a null
            // gesture.
            default_cursor_eligible: false,
            sigil_addressable: false,
        }]
    }

    /// The Controls currently occupying the ordinary result list. A parsed
    /// sigil replaces the scope query's source; otherwise this is the Layer's
    /// own authored set.
    fn visible_controls(&self) -> Vec<Control> {
        self.sigil_controls().unwrap_or_else(|| self.controls())
    }

    /// What to type, what happens next, and whether the last try failed.
    fn secret_fields(&self) -> Vec<PanelField> {
        let (Some((pending, _)), Some(prompt)) = (
            self.interaction.layers.top().confirmation(),
            self.secret_prompt(),
        ) else {
            return Vec::new();
        };
        let field = |label: &str, value: String| PanelField {
            label: label.to_string(),
            value: PanelValue {
                value,
                binding: None,
            },
            progress: None,
        };
        let then = match &pending.subject[..] {
            [item] => format!(
                "{} for {}",
                pending.action.label, item.presentation_hints.primary
            ),
            _ => pending.action.label.clone(),
        };
        let mut fields = vec![
            field("Type", prompt.secret.to_string()),
            field("Then", then),
        ];
        if self.refusal() == Some(&Unavailable::Failed) {
            fields.push(field("Last try", "That did not unlock it".to_string()));
        }
        fields
    }

    /// Why the last attempt at the pending action was refused.
    fn refusal(&self) -> Option<&Unavailable> {
        let (pending, _) = self.interaction.layers.top().confirmation()?;
        self.invocation_unavailable
            .get(&(pending.adapter, pending.action.id.clone()))
    }

    /// Whether the entry is currently the argument of a pending action (§11.3).
    fn awaits_text(&self) -> bool {
        matches!(
            self.interaction.layers.top().confirmation(),
            Some((
                PendingArgument {
                    requirement: ArgumentRequirement::Text { .. } | ArgumentRequirement::Secret(_),
                    ..
                },
                _
            ))
        )
    }

    /// Controls offered by a sigil expression. They are deliberately distinct
    /// from `controls`: that function authors a current Layer's spatial or flow
    /// controls, while this vocabulary addresses Manifold (§9.1, §12).
    fn sigil_controls(&self) -> Option<Vec<Control>> {
        // Typed text is a value, so nothing in it is read as a sigil.
        if self.awaits_text() {
            return None;
        }
        let tail = self.interaction.layers.top().tail().buffer();
        if tail.ends_with(' ') && sigil::tokens(tail).count() == 1 {
            return None;
        }
        let token = sigil::tokens(tail).last()?;
        if token.starts_with('#') || token.starts_with('@') {
            return None;
        }
        let (partial, answerers) = sigil::lex(token, &self.sigils)?;
        Some(
            answerers
                .iter()
                .flat_map(|answerer| match answerer {
                    sigil::SigilAuthority::Core(answer) => answer(partial),
                    sigil::SigilAuthority::Providers => self
                        .providers
                        .iter()
                        .flat_map(|provider| provider.modifier_candidates(partial))
                        .collect(),
                    sigil::SigilAuthority::Scopes => self.scope_sigil_candidates(partial),
                })
                .filter_map(|candidate| match candidate {
                    manifold_provider::SigilCandidate::Control(control) => Some(control),
                    manifold_provider::SigilCandidate::Modifier(_)
                    | manifold_provider::SigilCandidate::Scope(_) => None,
                })
                .collect(),
        )
    }

    fn modifier_candidates(&self, token: &str) -> Option<Vec<Modifier>> {
        let (partial, answerers) = sigil::lex(token, &self.sigils)?;
        if !token.starts_with('#') {
            return None;
        }
        let committed = self.interaction.layers.committed_modifiers();
        let scope_authors = self.scope_authors(&committed);
        // `#size(>10M`: a Modifier that takes a value, being given one (§12).
        if let Some((name, argument)) = partial.split_once('(') {
            return Some(self.valued_modifier_candidates(
                name,
                argument.strip_suffix(')').unwrap_or(argument),
                &scope_authors,
                &committed,
            ));
        }
        let offered: Vec<(Option<usize>, Modifier)> = answerers
            .iter()
            .flat_map(
                |answerer| -> Vec<(Option<usize>, manifold_provider::SigilCandidate)> {
                    match answerer {
                        sigil::SigilAuthority::Core(answer) => {
                            answer(partial).into_iter().map(|c| (None, c)).collect()
                        }
                        sigil::SigilAuthority::Providers => self
                            .providers
                            .iter()
                            .enumerate()
                            .filter(|(author, _)| {
                                Self::scope_allows(&self.addressed_only, *author, &scope_authors)
                            // Only those that could still answer what is already
                            // asked offer anything further (§10.1).
                            && self.modifiers_for(*author, &committed).is_some()
                            })
                            .flat_map(|(author, provider)| {
                                provider
                                    .modifier_candidates(partial)
                                    .into_iter()
                                    .map(move |candidate| (Some(author), candidate))
                            })
                            .collect(),
                        sigil::SigilAuthority::Scopes => self
                            .scope_sigil_candidates(partial)
                            .into_iter()
                            .map(|c| (None, c))
                            .collect(),
                    }
                },
            )
            .filter_map(|(author, candidate)| match candidate {
                manifold_provider::SigilCandidate::Modifier(modifier) => Some((author, modifier)),
                manifold_provider::SigilCandidate::Control(_)
                | manifold_provider::SigilCandidate::Scope(_) => None,
            })
            .collect();
        Some(self.fold_by_name(offered))
    }

    /// One card for one request, however many Providers offer it (§10.1). A
    /// Modifier is the request being asked, so two Providers offering `#running`
    /// are two answerers of one request, as two sightings of one thing are one
    /// card (§13.3). Folded, it commits as one token and its identity names every
    /// author, so each is later handed only what it declared. A Provider whose
    /// meaning differs must take a different name: the grammar is Core's, and a
    /// name means one thing (§12).
    fn fold_by_name(&self, offered: Vec<(Option<usize>, Modifier)>) -> Vec<Modifier> {
        enum Slot {
            Folded(Vec<(usize, ModifierId)>, Modifier),
            Alone(Modifier),
        }
        let mut registry = self.modifier_authors.borrow_mut();
        let mut slots: Vec<Slot> = Vec::new();
        let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
        for (author, modifier) in offered {
            let Some(author) = author else {
                // Core's own cards keep the place they were offered.
                slots.push(Slot::Alone(modifier));
                continue;
            };
            registry.insert(modifier.id.clone(), author);
            if let Some(meaning) = &modifier.means {
                let base = modifier
                    .id
                    .split_value()
                    .map_or_else(|| modifier.id.clone(), |(base, _)| base);
                self.modifier_meanings
                    .borrow_mut()
                    .insert(base, meaning.clone());
            }
            match by_name.get(&modifier.label) {
                Some(at) => {
                    if let Slot::Folded(members, _) = &mut slots[*at]
                        && !members.iter().any(|(who, _)| *who == author)
                    {
                        members.push((author, modifier.id));
                    }
                }
                None => {
                    by_name.insert(modifier.label.clone(), slots.len());
                    slots.push(Slot::Folded(vec![(author, modifier.id.clone())], modifier));
                }
            }
        }
        slots
            .into_iter()
            .map(|slot| match slot {
                Slot::Alone(modifier) => modifier,
                Slot::Folded(members, mut modifier) => {
                    if members.len() > 1 {
                        modifier.id = ModifierId::joint(&members);
                    }
                    modifier
                }
            })
            .collect()
    }

    /// What `author` is handed of the Modifiers in `active`: its own identities,
    /// unwrapped from any joint one. `None` when any of them was offered without
    /// it, which is how a Provider that cannot honour a Modifier is left out of
    /// the result (§10.1). Core decides this from who authored what, instead of
    /// each Provider recognising identities that are not its own.
    fn modifiers_for(&self, author: usize, active: &[ModifierId]) -> Option<Vec<ModifierId>> {
        let registry = self.modifier_authors.borrow();
        let mut mine = Vec::new();
        for id in active {
            let members = match id.members() {
                Some(members) => members,
                None => match registry.get(id) {
                    Some(owner) => vec![(*owner, id.clone())],
                    // Core's own (a scope): nothing to narrow by.
                    None => {
                        mine.push(id.clone());
                        continue;
                    }
                },
            };
            let (_, own) = members.into_iter().find(|(who, _)| *who == author)?;
            // A declarative Modifier is Core's to evaluate. It still had to be
            // offered by this Provider for it to stay in the result, but what
            // it means is not forwarded: the Provider reads it as `Conditions`.
            if self.meaning_of(&own).is_none() {
                mine.push(own);
            }
        }
        Some(mine)
    }

    /// What `id` means, if its Provider declared it as data (`Meaning`).
    fn meaning_of(&self, id: &ModifierId) -> Option<Meaning> {
        let base = id
            .split_value()
            .map_or_else(|| id.clone(), |(base, _)| base);
        self.modifier_meanings.borrow().get(&base).cloned()
    }

    /// Everything the declarative Modifiers in `active` ask, composed once for
    /// every Provider (§4.2). Two that cannot both hold are resolved here, by
    /// the rule in `Conditions::compose`, so no Provider has a rule of its own;
    /// which subjects were resolved is returned so that a caller can say so.
    ///
    /// The clock is read here, once per search, and nowhere else: an Age is
    /// relative until this turns it into a moment.
    fn conditions_for(&self, active: &[ModifierId]) -> (Conditions, Vec<Superseded>) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
            });
        let mut predicates = Vec::new();
        let mut order = None;
        for id in active {
            // Every author of a joint Modifier declared the same request.
            let own = id
                .members()
                .and_then(|members| members.into_iter().next().map(|(_, own)| own))
                .unwrap_or_else(|| id.clone());
            let Some(meaning) = self.meaning_of(&own) else {
                continue;
            };
            match meaning {
                Meaning::Facet { facet, present } => {
                    predicates.push(Predicate::Facet { facet, present });
                }
                Meaning::Within { attribute, unit } => {
                    if let Some((_, value)) = own.split_value() {
                        predicates.push(Predicate::Integer {
                            attribute,
                            unit,
                            within: value.integers_at(now),
                        });
                    }
                }
                Meaning::Is { attribute, word } => {
                    predicates.push(Predicate::Is { attribute, word });
                }
                Meaning::Order { by, descending } => order = Some(Order { by, descending }),
            }
        }
        Conditions::compose(predicates, order)
    }

    /// The Modifiers a `#name(argument` could complete to (§11.3). Whoever
    /// declares `#name` says only what kind of value it takes; Core asks every
    /// Provider for that kind and does not learn which one answers, so the
    /// declaring Provider never names its source of values (§4.1, §5.2).
    fn valued_modifier_candidates(
        &self,
        name: &str,
        argument: &str,
        scope_authors: &[usize],
        committed: &[ModifierId],
    ) -> Vec<Modifier> {
        let templates: Vec<(usize, Modifier)> = self
            .providers
            .iter()
            .enumerate()
            .filter(|(author, _)| {
                Self::scope_allows(&self.addressed_only, *author, scope_authors)
                    && self.modifiers_for(*author, committed).is_some()
            })
            .flat_map(|(author, provider)| {
                provider
                    .modifier_candidates(name)
                    .into_iter()
                    .map(move |candidate| (author, candidate))
            })
            .filter_map(|(author, candidate)| match candidate {
                manifold_provider::SigilCandidate::Modifier(modifier)
                    if modifier.argument.is_some() && modifier.label[1..] == *name =>
                {
                    Some((author, modifier))
                }
                _ => None,
            })
            .collect();
        let mut found = Vec::new();
        for (author, template) in templates {
            let Some(kind) = template.argument else {
                continue;
            };
            for provider in self.providers.iter().chain(&self.value_providers) {
                for value in provider.value_candidates(kind, argument) {
                    let mut modifier = Modifier::new(
                        template.id.with_value(&value.value),
                        &format!("#{name}({})", value.text),
                        &template.glyph,
                    );
                    // The chip and the line beneath the typed form say what it
                    // means, never the plumbing it is typed as.
                    modifier.title = Some(format!("{} {}", template.name(), value.meaning));
                    // What it means is the template's. Without it a value typed
                    // in one go, never having offered its bare name, would be
                    // forwarded as an identity nothing could read.
                    modifier.means = template.means.clone();
                    found.push((Some(author), modifier));
                }
            }
        }
        self.fold_by_name(found)
    }

    /// A Modifier that takes a value but has not been given one. It can be
    /// offered, never committed or forwarded: a Provider handed it would have
    /// nothing to filter by.
    fn awaits_value(modifier: &Modifier) -> bool {
        modifier.argument.is_some() && modifier.id.split_value().is_none()
    }

    fn scope_sigil_candidates(&self, partial: &str) -> Vec<manifold_provider::SigilCandidate> {
        self.scope_modifiers
            .iter()
            .filter(|(_, modifier)| modifier.label[1..].starts_with(partial))
            .map(|(_, modifier)| {
                manifold_provider::SigilCandidate::Scope(manifold_vocab::ScopeName(
                    modifier.label[1..].to_string(),
                ))
            })
            .collect()
    }

    /// The scopes a `!` token could expand to. `None` where no name of the
    /// user's starts that way, so that the token stays ordinary text.
    fn bang_candidates(&self, partial: &str) -> Option<Vec<Modifier>> {
        let candidates: Vec<_> = self
            .bangs
            .iter()
            .filter(|(name, _)| name.starts_with(partial))
            .filter_map(|(_, scope)| self.scope_modifier(scope))
            .collect();
        (!candidates.is_empty()).then_some(candidates)
    }

    fn scope_modifier(&self, scope: &str) -> Option<Modifier> {
        self.scope_modifiers
            .iter()
            .find(|(_, modifier)| modifier.label[1..] == *scope)
            .map(|(_, modifier)| modifier.clone())
    }

    /// The canonical Entry syntax a user's `!name` stands for (§12).
    fn expansion(&self, token: &str) -> Option<String> {
        let wanted = token.strip_prefix('!')?;
        self.bangs
            .iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, scope)| format!("@{scope}"))
    }

    fn scope_candidates(&self, token: &str) -> Option<Vec<Modifier>> {
        if let Some(partial) = token.strip_prefix('!') {
            return self.bang_candidates(partial);
        }
        let (partial, answerers) = sigil::lex(token, &self.sigils)?;
        if !token.starts_with('@') {
            return None;
        }
        Some(
            answerers
                .iter()
                .flat_map(|answerer| match answerer {
                    sigil::SigilAuthority::Scopes => self.scope_sigil_candidates(partial),
                    sigil::SigilAuthority::Core(answer) => answer(partial),
                    sigil::SigilAuthority::Providers => self
                        .providers
                        .iter()
                        .flat_map(|provider| provider.modifier_candidates(partial))
                        .collect(),
                })
                .filter_map(|candidate| match candidate {
                    manifold_provider::SigilCandidate::Scope(scope) => self
                        .scope_modifiers
                        .iter()
                        .find(|(_, modifier)| modifier.label == format!("@{}", scope.0))
                        .map(|(_, modifier)| modifier.clone()),
                    manifold_provider::SigilCandidate::Control(_)
                    | manifold_provider::SigilCandidate::Modifier(_) => None,
                })
                .collect(),
        )
    }

    /// The Cursor-movement keys for the Controls Core authors onto the
    /// current top Layer (§4.2, §9.1) — enough to move the Cursor onto
    /// Back, Cancel or Confirm, without asking any Provider or Adapter
    /// the label/glyph question `controls` exists to answer, which pure
    /// movement never needs.
    fn control_keys(&self) -> Vec<CardKey> {
        self.visible_controls()
            .into_iter()
            .map(|control| CardKey::Control(control.id))
            .collect()
    }

    /// What a Back Control looks like when returning to `destination`
    /// (§9.1): asked of whoever owns `destination`, the same lazy routing
    /// `children_of` and `commit_token_for` already use — Core hands the
    /// question to the owner and does not interpret the answer. A
    /// container-bound destination is routed by provenance, exactly like
    /// those two; an unbound destination (the root, or a Layer reached by
    /// typing a prefix) has a single owner only when exactly one Provider
    /// is registered at all, since with more than one there is no way to
    /// say which of them the listing belongs to (§9.1: "a scope Layer
    /// with several Providers contributing has no idiom to inherit").
    /// Core's own default fills in wherever the owner declines, or there
    /// is no single owner to ask.
    fn back_presentation_for(&self, destination: &Layer) -> PresentationHints {
        let answered = match destination.container() {
            Some(container) => self
                .providers
                .iter()
                .find_map(|provider| provider.back_presentation(Some(container))),
            None => match self.providers.as_slice() {
                [only] => only.back_presentation(None),
                _ => None,
            },
        };

        answered.unwrap_or_else(|| PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: DEFAULT_BACK_GLYPH.to_string(),
            primary: DEFAULT_BACK_LABEL.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        })
    }

    /// The Subject's default action, if its kind has one (§4.3, §4.4).
    /// `None` either because the Subject's kinds are not uniform (§4.4:
    /// "mixed kinds have no common kind, so there is no default") or
    /// because the one uniform kind has no Adapter claiming a default for
    /// it — both cases fall back to the action Layer the same way.
    ///
    /// Looked up from `actions_for`'s own merged, deduplicated bids
    /// rather than re-deriving the Action from the claiming Adapter
    /// directly: the default must be an action actually offered on this
    /// Subject, not merely one some Adapter would offer in isolation.
    fn default_action_for(&mut self, subject: &[Item]) -> Option<(usize, Action)> {
        let mut kinds = subject.iter().map(|item| item.kind.as_str());
        let first_kind = kinds.next()?;
        if kinds.any(|kind| kind != first_kind) {
            return None;
        }

        // Cloned rather than held as a borrow of `self.registry`: the
        // lookup's `&ActionId` would otherwise still be borrowed from
        // `self` across the `&mut self` call below, which premise
        // checking inside `actions_for` now needs (§6.1).
        let default_id = self.registry.lookup_default_action(first_kind)?.clone();
        self.offered_actions_for(subject)
            .into_iter()
            .find(|(_, action)| action.id == default_id)
    }

    /// What the last invocation reported (§11's last paragraph, §11.5) —
    /// `None` if nothing has been invoked yet, or if the last `Activate`
    /// opened an action Layer or entered a container instead of invoking
    /// anything. `Ok` is the structural fact an Integrator reported;
    /// `Err` is one of §11.5's closed reasons.
    pub fn last_outcome(&self) -> Option<&Result<Outcome, Unavailable>> {
        self.last_outcome.as_ref()
    }

    /// Declares a key this session's Frontend needs for itself (§9.5) —
    /// an escape hatch, not an action. Called once per key, after
    /// construction; a Frontend that reserves nothing need never call
    /// this.
    pub fn reserve_key(&mut self, key: Key) {
        self.bindings.reserve(key);
    }

    /// Makes `!name` expand to `@scope` (§12).
    /// Names a Provider that serves typed values and nothing else (§11.3).
    pub fn add_value_provider(&mut self, provider: Box<dyn Provider>) {
        self.value_providers.push(provider);
    }

    pub fn add_bang(&mut self, name: &str, scope: &str) {
        self.bangs.push((name.to_string(), scope.to_string()));
    }

    /// Offers, after a global search's results, to ask `scope` for the same
    /// text (§12). `label` completes as "label for text".
    pub fn add_fallback(&mut self, scope: &str, label: &str, glyph: &str) {
        self.fallbacks
            .push((scope.to_string(), label.to_string(), glyph.to_string()));
    }

    /// The offers a global search ends with, each with the scope Modifier it
    /// commits. Core authors these cards; they are never ranked against
    /// results and never cut by the result budget.
    fn fallback_cards(&self) -> Vec<(Modifier, Modifier)> {
        let layers = &self.interaction.layers;
        let query = layers.top().tail().buffer().trim();
        if layers.depth() > 1
            || self.providers.len() < 2
            || self.rooted.is_some()
            || query.is_empty()
            || !matches!(layers.top().kind(), LayerKind::Scope { .. })
            || layers.top().pending_argument().is_some()
            || self.suggestions().is_some()
            || self.sigil_controls().is_some()
        {
            return Vec::new();
        }
        self.fallbacks
            .iter()
            .filter_map(|(scope, label, glyph)| {
                let card = Modifier::new(
                    ModifierId::from_str(&format!("core:fallback:{scope}")),
                    &format!("{label} for {query}"),
                    glyph,
                );
                Some((card, self.scope_modifier(scope)?))
            })
            .collect()
    }

    fn fallback_keys(&self) -> Vec<CardKey> {
        self.fallback_cards()
            .into_iter()
            .map(|(card, _)| CardKey::Modifier(card.id))
            .collect()
    }

    /// Carries the typed text into the scope of the offer under the Cursor, as
    /// typing that scope's name and the text would (§12.3).
    fn commit_fallback(&mut self) -> bool {
        let Some(CardKey::Modifier(id)) = self.interaction.layers.top().cursor().current() else {
            return false;
        };
        let Some((_, scope)) = self
            .fallback_cards()
            .into_iter()
            .find(|(card, _)| card.id == *id)
        else {
            return false;
        };
        let query = self
            .interaction
            .layers
            .top()
            .tail()
            .buffer()
            .trim()
            .to_string();
        self.commit_modifier(scope);
        self.interaction
            .layers
            .top_mut()
            .tail_mut()
            .set_buffer(&query);
        true
    }

    /// What `key` means (§9.5, §1.1): the fixed table, followed by
    /// suggested bindings resolved around Frontend reservations. `None`
    /// is a legitimate answer — an unbound key, or a non-fixed key the
    /// Frontend reserved, is not an error — and the caller decides what
    /// to do with it (a reserved key is the Frontend's own to handle; an
    /// unbound one is ignored).
    pub fn resolve_key(&self, key: Key) -> Option<Intent> {
        self.bindings.resolve(key)
    }

    /// Where the user is (§2), on the Layer currently on top of the stack
    /// — each Layer owns its own Cursor now (§9.1), so this always reads
    /// the top one, never a Layer beneath it. Always answers, never
    /// `Option`: §2 says the Cursor is always exactly one card, and that
    /// must hold on every Layer kind, not only a Scope layer — an Action
    /// layer's Cursor moves over its own bid cards (`CardKey::Action`)
    /// rather than over Items, but it is still a Cursor.
    pub fn cursor(&self) -> &Cursor {
        self.interaction.layers.top().cursor()
    }

    /// What the user has marked (§2), on the Layer currently on top. Same
    /// reasoning as `cursor`: every Layer kind has a Selection.
    pub fn selection(&self) -> &Selection {
        self.interaction.layers.top().selection()
    }

    /// The current Layer's own editable tail — its buffer and text-cursor
    /// position (§2, §12.3). Per-Layer now, not a single buffer shared
    /// across the stack: entering a Layer starts a fresh tail, and
    /// popping restores the one beneath exactly (see `Layer::tail`'s own
    /// doc comment). The grammar's scope/subject/action positions
    /// (§12.3's other structure) still do not exist; this answers only
    /// the tail half of the Entry, not the full parse state.
    pub fn entry(&self) -> &Entry {
        self.interaction.layers.top().tail()
    }

    /// Every committed token currently visible in the Entry (§12.3,
    /// §12.4), root to top. The other half of the parse state `entry`
    /// does not carry — see `LayerStack::committed_tokens`.
    pub fn committed_tokens(&self) -> Vec<CommittedToken> {
        self.interaction.layers.committed_tokens()
    }

    /// The Subject (§2, §4.4): the Selection if non-empty, otherwise the
    /// Cursor's card — read from the top of the Layer stack. Computed on
    /// every call, never stored. §4.4's Subject is what an action
    /// targets, and that is always items, so this is `interaction::subject`
    /// (the Selection-or-Cursor rule over whatever `CardKey`s a Layer's
    /// Cursor/Selection hold) filtered down to the `Item` variant, not a
    /// Subject computed only when the top Layer happens to be a Scope
    /// layer. Still empty on an Action layer today, because that Layer's
    /// own Cursor/Selection move over its bid cards (`CardKey::Action`),
    /// none of which are `Item`s — but that is the filter doing its job,
    /// not a special case for the Layer kind (see `Layer::item_subject`).
    pub fn subject(&self) -> Vec<&ItemId> {
        self.interaction.layers.top().item_subject()
    }

    /// The Layer currently on top of the stack (§9.1) — how a caller
    /// (a test, or eventually a Frontend building the context panel per
    /// §9.4) reads what kind of Layer is active and, for an action
    /// Layer, its fixed subject and bid cards.
    pub fn top_layer(&self) -> &Layer {
        self.interaction.layers.top()
    }

    /// Runs as much of §7's pipeline as this slice implements and returns
    /// the resulting frame for the loop owner to present (§4, §9.1).
    ///
    /// content arrives — every Provider is asked to search, and each
    /// decides for itself which of its own items match the query (§10.6:
    /// "A Provider supplies weight. Match quality is its own business")
    /// — then render (the resulting CardSpecs are handed to the
    /// Frontend). Core does not match and does not rank; it only converts
    /// what Providers already decided to return into the frame its caller
    /// presents.
    /// A search only happens when the top Scope layer's own result set
    /// was not already searched for the current buffer (§7.1, and
    /// `Layer::needs_search`) — moving the cursor, toggling a selection,
    /// or popping back to a Scope layer whose buffer has not changed all
    /// redraw from what that Layer already holds, without consulting a
    /// Provider again.
    ///
    /// Capability bidding — §7's remaining stage — does not happen here:
    /// no Adapter is asked to bid except at `Activate`.
    ///
    pub fn render(&mut self) -> Presentation<'_> {
        self.run_due_live_reruns();
        let timings = self.render_for_query_change(self.query_changed);
        self.query_changed = false;
        self.refresh_pending_completion();
        self.presentation(timings)
    }

    fn presentation(&mut self, timings: QueryTimings) -> Presentation<'_> {
        self.presented_panel = self.context_panel();
        self.apply_bound_values();
        self.presented_sections = self.section_presentation();
        self.refresh_leases();
        self.presented_hints = self
            .shortcuts()
            .into_iter()
            .map(|(key, (_, action, _))| PresentedHint {
                key,
                label: action.label,
                glyph: action.glyph,
                unavailable: action.unavailable,
            })
            .collect();
        self.presented_tokens = self.interaction.layers.committed_tokens();
        let secret = self.secret_prompt();
        // The chips narrowed a search, and this is no longer one.
        if secret.is_some() {
            self.presented_tokens.clear();
        }
        self.presented_placeholder = self.placeholder();
        let tail_entry = self.interaction.layers.top().tail();
        // Masked here, so that no Frontend is ever handed a secret.
        let (tail, text_cursor) = if secret.is_some() {
            let masked = |text: &str| MASK.to_string().repeat(text.chars().count());
            let buffer = tail_entry.buffer();
            self.masked_tail = masked(buffer);
            (
                self.masked_tail.as_str(),
                masked(&buffer[..tail_entry.text_cursor()]).len(),
            )
        } else {
            (tail_entry.buffer(), tail_entry.text_cursor())
        };
        Presentation {
            entry: EntryView {
                tokens: &self.presented_tokens,
                pinned: self.pinned,
                tail,
                text_cursor,
                placeholder: self.presented_placeholder.as_deref(),
                busy: self.busy.as_deref(),
                ghost: tail_entry
                    .pending_completion()
                    .map(PendingCompletion::remainder),
            },
            panel: self.presented_panel.as_ref(),
            hints: &self.presented_hints,
            cards: &self.presented_cards,
            sections: &self.presented_sections,
            timings,
        }
    }

    /// What an empty tail is waiting for. Core words it from the Layer and
    /// from names roles already declared, so every Frontend says the same
    /// thing (§5.3).
    fn placeholder(&self) -> Option<String> {
        match self.interaction.layers.top().kind() {
            LayerKind::Scope {
                container, pending, ..
            } => match (pending, container) {
                (Some(pending), _) => Some(format!("Pick a target for {}", pending.action.label)),
                (None, Some(container)) => {
                    Some(format!("Filter {}", container.presentation_hints.primary))
                }
                (None, None) => self.domain_placeholder(),
            },
            LayerKind::Item { .. } => Some("Choose an action".to_string()),
            LayerKind::Confirmation { .. } => match self.secret_prompt() {
                Some(prompt) => Some(prompt.secret.to_string()),
                None => self.awaits_text().then(|| "Type, then Enter".to_string()),
            },
            LayerKind::Inspection { .. } => None,
        }
    }

    /// Names the domains an unbound Scope Layer is answering from.
    fn domain_placeholder(&self) -> Option<String> {
        const NAMED: usize = 3;
        let addressed = self.scope_authors(&self.interaction.layers.committed_modifiers());
        let domains: Vec<&str> = self
            .scope_modifiers
            .iter()
            .filter(|(author, _)| Self::scope_allows(&self.addressed_only, *author, &addressed))
            .map(|(_, modifier)| &modifier.label[1..])
            .collect();
        match domains[..] {
            [] => None,
            [only] => Some(format!("Filter {only}")),
            _ => {
                let more = if domains.len() > NAMED { "…" } else { "" };
                let named = domains[..domains.len().min(NAMED)].join(", ");
                Some(format!("{named}{more}   @ narrows"))
            }
        }
    }

    /// Core preserves each Provider's section declaration order (§9.2). The
    /// provider list order is the stable fallback across Providers (§10.6).
    /// The implicit default section comes first and has no heading, so the
    /// all-default case remains flat.
    fn section_presentation(&self) -> Vec<PresentedSection> {
        if matches!(self.interaction.layers.top().kind(), LayerKind::Item { .. }) {
            return self.item_layer_sections();
        }
        if self.declared_sections.is_empty() {
            return Vec::new();
        }

        let mut sections: Vec<_> = self
            .declared_sections
            .iter()
            .map(|(_, section)| {
                (
                    section.id.clone(),
                    Some(section.heading.clone()),
                    Vec::new(),
                    self.search_unavailable
                        .iter()
                        .find(|(id, _)| id.as_ref() == Some(&section.id))
                        .map(|(_, reason)| reason.clone()),
                )
            })
            .collect();
        let mut default = Vec::new();
        for index in self.ordered_card_indices() {
            let card = self.presented_cards[index].clone();
            match self
                .shown_section(index)
                .and_then(|id| sections.iter_mut().find(|section| &section.0 == id))
            {
                Some(section) => section.2.push(card),
                None => default.push(card),
            }
        }

        let mut presented = Vec::new();
        if !default.is_empty() {
            presented.push(PresentedSection {
                heading: None,
                cards: default,
                unavailable: self
                    .search_unavailable
                    .iter()
                    .find(|(id, _)| id.is_none())
                    .map(|(_, reason)| reason.clone()),
            });
        }
        presented.extend(
            sections
                .into_iter()
                .filter(|(_, _, cards, unavailable)| !cards.is_empty() || unavailable.is_some())
                .map(|(_, heading, cards, unavailable)| PresentedSection {
                    heading,
                    cards,
                    unavailable,
                }),
        );
        presented
    }

    /// The item Layer's cards in the two groups they come in: what can be done
    /// to the subject, and what is related to it (§13.3). Headings say what a
    /// group is, so the panel can name the subject alone.
    fn item_layer_sections(&self) -> Vec<PresentedSection> {
        let (actions, related): (Vec<_>, Vec<_>) = self
            .presented_cards
            .iter()
            .cloned()
            .partition(|card| matches!(card.key, CardKey::Action(_)));
        // Each relation is a section under its own label: "Skin tones" and
        // "Similar" are different things to a person, and one heading over
        // both reads as a list. The cards are already in the order the cursor
        // walks, which groups them by relation, so each group is a run.
        let relations = self.interaction.layers.top().relations();
        let mut groups: Vec<(String, Vec<PresentedCard>)> = Vec::new();
        for card in related {
            let label = match (&card.key, relations) {
                (CardKey::Item(id), Some(relations)) => relations
                    .label(relations.of_item(id))
                    .unwrap_or("Related")
                    .to_string(),
                _ => "Related".to_string(),
            };
            match groups.last_mut() {
                Some((last, cards)) if *last == label => cards.push(card),
                _ => groups.push((label, vec![card])),
            }
        }
        [("Actions".to_string(), actions)]
            .into_iter()
            .chain(groups)
            .filter(|(_, cards)| !cards.is_empty())
            .map(|(heading, cards)| PresentedSection {
                heading: Some(heading),
                cards,
                unavailable: None,
            })
            .collect()
    }

    /// The section a card is shown under (§9.2). It belongs to its section
    /// either way, which is what keeps a live one updating during a search.
    fn shown_section(&self, index: usize) -> Option<&SectionId> {
        let id = self.presented_card_sections[index].as_ref()?;
        let holds = !self.searching
            || self
                .declared_sections
                .iter()
                .any(|(_, section)| section.id == *id && section.holds_in_search);
        holds.then_some(id)
    }

    /// Section assembly is also the Scope cursor's traversal order. Keeping
    /// the grouping here prevents rendered and addressable order drifting.
    fn ordered_card_indices(&self) -> Vec<usize> {
        let mut indices: Vec<_> = (0..self.presented_cards.len()).collect();
        indices.sort_by_key(|index| {
            // The only Modifiers among results are the closing offers.
            if matches!(self.presented_cards[*index].key, CardKey::Modifier(_)) {
                return usize::MAX;
            }
            self.shown_section(*index)
                .and_then(|id| {
                    self.declared_sections
                        .iter()
                        .position(|(_, section)| section.id == *id)
                })
                .map_or(0, |position| position + 1)
        });
        indices
    }

    fn apply_bound_values(&mut self) {
        for card in &mut self.presented_cards {
            for bound in card.spec.bound_slots.clone() {
                let lease = Lease {
                    element: LeaseElement::Card(card.key.clone()),
                    subscription: bound.subscription.clone(),
                };
                let Some(value) = self.bound_values.get(&(lease, bound.field.clone())) else {
                    continue;
                };
                match value {
                    Ok(value) => {
                        set_slot_value(&mut card.spec, &bound.slot, value);
                        card.spec.bound_unavailable.remove(&bound.slot);
                    }
                    Err(reason) => {
                        card.spec
                            .bound_unavailable
                            .insert(bound.slot, reason.clone());
                    }
                }
            }
        }
        if let Some(panel) = &mut self.presented_panel {
            let mut unavailable = BTreeMap::new();
            apply_panel_binding(
                &mut panel.spec.heading,
                "heading",
                &self.bound_values,
                &mut unavailable,
            );
            if let Some(visual) = &mut panel.spec.visual {
                apply_panel_binding(
                    &mut visual.image,
                    "visual",
                    &self.bound_values,
                    &mut unavailable,
                );
            }
            for field in &mut panel.spec.fields {
                apply_panel_binding(
                    &mut field.value,
                    &field.label,
                    &self.bound_values,
                    &mut unavailable,
                );
                if let Some(progress) = &mut field.progress {
                    apply_panel_binding(
                        progress,
                        &field.label,
                        &self.bound_values,
                        &mut unavailable,
                    );
                }
            }
            panel.bound_unavailable = unavailable;
        }
    }

    /// Asks whoever authors a scope Layer for what it declares about it
    /// (§9.4, §9.5): inside a container, the Provider that answers for it; at
    /// the root, the sole author, and nobody where several contribute.
    fn ask_author<T>(
        &self,
        container: Option<&Item>,
        ask: impl Fn(&dyn Provider, Option<&Item>) -> Option<T>,
    ) -> Option<T> {
        match container {
            Some(container) => self
                .providers
                .iter()
                .find_map(|provider| ask(provider.as_ref(), Some(container))),
            None => {
                let scope_authors =
                    self.scope_authors(&self.interaction.layers.committed_modifiers());
                let mut authors = (0..self.providers.len()).filter(|author| {
                    Self::scope_allows(&self.addressed_only, *author, &scope_authors)
                });
                match (authors.next(), authors.next()) {
                    (Some(only), None) => ask(self.providers[only].as_ref(), None),
                    _ => None,
                }
            }
        }
    }

    /// The top Layer's suggested bindings, resolved (§9.5). Premises are
    /// checked once for the one standing subject, never per visible item
    /// (§11.2).
    fn shortcuts(&mut self) -> Vec<(Key, (usize, Action, Item))> {
        let subject = match self.interaction.layers.top().kind() {
            LayerKind::Scope { container, .. } => self
                .ask_author(container.as_ref(), |provider, container| {
                    provider.standing_subject(container)
                }),
            _ => None,
        };
        let suggestions: Vec<_> = match subject {
            Some(subject) => self
                .offered_actions_for(std::slice::from_ref(&subject))
                .into_iter()
                .filter_map(|(adapter, action)| match action.exposure {
                    Exposure::Shortcut(key) => Some((key, (adapter, action, subject.clone()))),
                    _ => None,
                })
                .collect(),
            None => Vec::new(),
        };
        self.bindings.assign(suggestions)
    }

    fn invoke_shortcut(&mut self, key: Key) -> IntentOutcome {
        match self
            .shortcuts()
            .into_iter()
            .find(|(bound, _)| *bound == key)
        {
            Some((_, (adapter, action, subject))) if action.unavailable.is_none() => {
                self.dispatch_action(&action, adapter, &[subject])
            }
            _ => IntentOutcome::Continue,
        }
    }

    fn context_panel(&self) -> Option<PresentedPanel> {
        let spec = match self.interaction.layers.top().kind() {
            LayerKind::Scope { container, .. } => self
                .ask_author(container.as_ref(), |provider, container| {
                    provider.presents()?.context_panel(container)
                }),
            LayerKind::Item { panel, .. } => Some(panel.clone()),
            LayerKind::Confirmation { prompt, .. } => Some(PanelSpec {
                heading: PanelValue {
                    value: prompt.clone(),
                    binding: None,
                },
                visual: None,
                fields: if self.secret_prompt().is_some() {
                    self.secret_fields()
                } else if self.awaits_text() {
                    Vec::new()
                } else {
                    vec![PanelField {
                        label: "Consequence".to_string(),
                        value: PanelValue {
                            value: "This cannot be undone.".to_string(),
                            binding: None,
                        },
                        progress: None,
                    }]
                },
            }),
            LayerKind::Inspection { .. } => None,
        }?;
        Some(PresentedPanel {
            spec,
            bound_unavailable: BTreeMap::new(),
        })
    }

    fn render_for_query_change(&mut self, query_changed: bool) -> QueryTimings {
        self.presented_card_sections.clear();
        self.declared_sections.clear();
        if self.sigil_controls().is_some()
            && !matches!(
                self.interaction.layers.top().kind(),
                LayerKind::Scope { .. }
            )
        {
            return self.render_sigil_controls(query_changed);
        }
        match self.interaction.layers.top().kind() {
            LayerKind::Scope { .. } => self.render_scope(query_changed),
            LayerKind::Item { .. } => self.render_item_layer(),
            LayerKind::Confirmation { .. } => self.render_confirmation(),
            LayerKind::Inspection { .. } => {
                // Inspection is not constructed in this slice (see
                // `layer`'s module doc comment), so nothing exercises this
                // arm yet.
                let now = Instant::now();
                QueryTimings {
                    providers_searched: now,
                    cardspecs_built: now,
                }
            }
        }
    }

    /// Renders a registered sigil's candidates on a Layer whose normal source
    /// is not a provider query. Scope Layers use the same card path in
    /// `render_scope`; keeping the source switch here makes the lexer apply to
    /// every Entry tail rather than accidentally making it scope-only.
    fn render_sigil_controls(&mut self, query_changed: bool) -> QueryTimings {
        let providers_searched = Instant::now();
        let controls = self
            .sigil_controls()
            .expect("render_sigil_controls is reached only for a registered sigil");
        if query_changed {
            self.interaction.layers.top_mut().cursor_mut().clear();
        }
        let keys: Vec<CardKey> = controls
            .iter()
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        let ineligible: Vec<CardKey> = controls
            .iter()
            .filter(|control| !control.default_cursor_eligible)
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        self.interaction
            .layers
            .top_mut()
            .cursor_mut()
            .establish(&keys, &ineligible);

        let top = self.interaction.layers.top();
        let cursor = top.cursor().current();
        let selection = top.selection();
        self.presented_cards = controls
            .iter()
            .map(|control| {
                let key = CardKey::Control(control.id.clone());
                PresentedCard {
                    key: key.clone(),
                    spec: control_card_spec(control),
                    cursor: cursor == Some(&key),
                    selected: selection.contains(&key),
                    unavailable: None,
                }
            })
            .collect();
        self.presented_card_sections = vec![None; self.presented_cards.len()];
        let cardspecs_built = Instant::now();

        QueryTimings {
            providers_searched,
            cardspecs_built,
        }
    }

    /// Replaces the Entry buffer wholesale and takes one render (§7.2,
    /// the non-interactive path): a script handing over a whole line does
    /// not have to send one `Insert` per character to get the same
    /// result a person typing it would (§12.3's grammar is text, so a
    /// complete line is the natural non-interactive shape).
    pub fn set_buffer(&mut self, text: &str) -> Presentation<'_> {
        self.query_changed |= self.interaction.layers.top().tail().buffer() != text;
        self.interaction
            .layers
            .top_mut()
            .tail_mut()
            .set_buffer(text);
        self.render()
    }

    fn render_scope(&mut self, query_changed: bool) -> QueryTimings {
        let buffer = self.interaction.layers.top().tail().buffer().to_string();
        let (query, mut modifiers) = self.modifier_request(&buffer);
        self.searching = !query.is_empty();
        modifiers.extend(self.interaction.layers.committed_modifiers());
        if let Some(candidates) = self.suggestions() {
            return self.render_modifier_candidates(candidates, query_changed);
        }
        let scope_authors = self.scope_authors(&modifiers);
        modifiers.retain(|modifier| !self.is_scope_modifier(modifier));
        let needs_search = self.interaction.layers.top().needs_search(&buffer);
        let live_authors = std::mem::take(&mut self.live_rerun_authors);
        let live_asked = live_authors.clone();
        // The search itself only borrows `self.providers` (through
        // `search_all`/`children_of`) and `self.interaction.layers`
        // (through `top().container()`) — both shared borrows, so they
        // happen before the exclusive borrow of `self.interaction.layers`
        // below. A container-bound Layer (§8.2) re-queries within its
        // container via `children_of`; an unbound one searches every
        // Provider as before — the branch is the query-routing decision
        // §8.2 exists to keep out of the Provider itself.
        let sigil_controls = self.sigil_controls();
        let searched_items = (sigil_controls.is_none() && needs_search).then(|| {
            match self.interaction.layers.top().container() {
                Some(container) => {
                    // A container's listing is not waiting on a search.
                    self.awaiting.clear();
                    self.children_of(container, &query, &modifiers)
                }
                // Global is a prompt, not a landing page: at more than
                // one loaded Provider, the unbound, unscoped root has no
                // container to list and no Provider whose idle state is
                // more entitled to the surface than another's ("no
                // Provider's idle state is more entitled to the surface
                // than another's" only has force once there is more than
                // one), so a bare empty query shows nothing rather than
                // fanning out to every Provider's own idle state stacked
                // together. `scope_authors` is empty exactly when no `@`
                // Modifier is active; `modifiers` empty exactly when no
                // request Modifier (`#file`, say) is active either — a
                // Modifier already narrows the request on its own terms
                // (§10.1), so its presence, even with no query text, is
                // not the bare case this guards. A pending-argument
                // picker (§11.3) is excluded too: it is an unbound Layer
                // with no container of its own, but its very purpose is
                // presenting candidates to pick from, not a browsing
                // session someone opened blank — `committed_modifiers`
                // already draws this Layer's own boundary (modifiers
                // below it do not narrow it either).
                None if self.providers.len() > 1
                    && query.is_empty()
                    && scope_authors.is_empty()
                    && modifiers.is_empty()
                    && self.interaction.layers.top().pending_argument().is_none() =>
                {
                    Vec::new()
                }
                None => {
                    let found = self.search_all(&query, &modifiers, &scope_authors);
                    // A picker offers every candidate as itself (§11.3).
                    match self.interaction.layers.top().pending_argument() {
                        Some(_) => found
                            .into_iter()
                            .map(|found| (found.author, found.item))
                            .collect(),
                        None => {
                            let mut shown = self.join_sightings(found, !query.is_empty());
                            // Joining re-ranks by relevance; an asked-for
                            // order is applied again over it.
                            if let (conditions, _) = self.conditions_for(&modifiers)
                                && let Some(order) = conditions.order()
                            {
                                shown.sort_by(|(_, a), (_, b)| order.compare(a, b));
                            }
                            shown
                        }
                    }
                }
            }
        });
        let live_items = (sigil_controls.is_none() && !live_authors.is_empty()).then(|| {
            let source = SourceRouter {
                integrators: Arc::clone(&self.integrators),
            };
            let (conditions, _) = self.conditions_for(&modifiers);
            live_authors
                .into_iter()
                .filter(|author| Self::scope_allows(&self.addressed_only, *author, &scope_authors))
                .filter(|author| self.modifiers_for(*author, &modifiers).is_some())
                .map(|author| {
                    let ordering = self
                        .live_result_sets
                        .iter()
                        .find(|(candidate, _)| *candidate == author)
                        .map(|(_, live)| live.ordering)
                        .unwrap_or(LiveOrdering::Stable);
                    (
                        author,
                        self.within_conditions(
                            self.providers[author]
                                .search_under(
                                    &query,
                                    &self.modifiers_for(author, &modifiers).unwrap_or_default(),
                                    &conditions,
                                    &source,
                                    RESULT_BUDGET,
                                )
                                .items,
                            &conditions,
                        ),
                        ordering,
                    )
                })
                .collect::<Vec<_>>()
        });
        if live_items.is_some() {
            // An answer that landed re-ran its own Provider, which now says
            // whether more is still coming: its entry is replaced or removed,
            // and no other Provider's is touched.
            let source = SourceRouter {
                integrators: Arc::clone(&self.integrators),
            };
            for author in live_asked {
                match self.providers[author].awaiting(&query, &source) {
                    Some(waiting) => self.awaiting.insert(author, waiting),
                    None => self.awaiting.remove(&author),
                };
            }
            self.refresh_busy();
        }
        let live_previous_keys = live_items
            .as_ref()
            .map(|_| self.interaction.layers.top().own_keys());
        let providers_searched = Instant::now();

        if let Some(items) = searched_items {
            // §11.3: a Layer resolving a pending argument shows only
            // candidates carrying every required facet — filtered here,
            // after the ordinary search or container query above and
            // before anything is stored, so this Layer's own `items()`
            // never holds a card that could not be picked. Matching is
            // set containment over `Item::facets` (§3.2, §4.4), the same
            // rule capability bidding already uses, not a Provider name
            // or a kind: "not kind" is this task's own boundary — the
            // same directory can be `Directory` to one Provider and
            // something else to another, and a filter keyed on kind
            // would make one of those invisible as a destination despite
            // both carrying the facets that actually matter.
            let items = match self.interaction.layers.top().pending_argument() {
                Some(PendingArgument {
                    requirement: ArgumentRequirement::Selection { facets },
                    ..
                }) => items
                    .into_iter()
                    .filter(|(_, item)| facets.is_subset(&item.facets))
                    .collect(),
                Some(PendingArgument {
                    requirement:
                        ArgumentRequirement::Confirmation
                        | ArgumentRequirement::Text { .. }
                        | ArgumentRequirement::Secret(_),
                    ..
                }) => Vec::new(),
                None => items,
            };
            if query_changed {
                self.interaction
                    .layers
                    .top_mut()
                    .replace_authored_items(&buffer, items);
            } else {
                self.interaction
                    .layers
                    .top_mut()
                    .refresh_authored_items(&buffer, items);
            }
        }
        if let Some(items) = live_items {
            self.interaction
                .layers
                .top_mut()
                .refresh_live_authored_items(&buffer, items);
        }

        let promoted_actions = self.promoted_actions_for_visible_items();
        self.interaction
            .layers
            .top_mut()
            .replace_promoted_actions(promoted_actions);

        let sigil_active = sigil_controls.is_some();
        if sigil_active && query_changed {
            self.interaction.layers.top_mut().cursor_mut().clear();
        }
        let controls = sigil_controls.unwrap_or_else(|| self.controls());
        let leading_keys: Vec<CardKey> = controls
            .iter()
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        let ineligible_keys: Vec<CardKey> = controls
            .iter()
            .filter(|control| !control.default_cursor_eligible)
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        // Cursor and Selection are computed here, by identity, and handed
        // across as bools rather than requiring the Frontend to do the
        // same comparison itself (see `PresentedCard`'s doc comment) —
        // Core owns both (§2) and this is the one place they are read
        // for presentation.
        let (scope_items, promoted_actions, cursor, selection) = {
            let top = self.interaction.layers.top();
            let scope_items: Vec<_> = top
                .items()
                .iter()
                .zip(top.item_authors())
                .map(|(item, author)| {
                    let key = CardKey::Item(item.identity.clone());
                    (
                        item.clone(),
                        *author,
                        top.cursor().current() == Some(&key),
                        top.selection().contains(&key),
                    )
                })
                .collect();
            (
                scope_items,
                top.promoted_actions().to_vec(),
                top.cursor().current().cloned(),
                top.selection().clone(),
            )
        };
        self.presented_cards = controls
            .iter()
            .map(|control| {
                let key = CardKey::Control(control.id.clone());
                PresentedCard {
                    key: key.clone(),
                    spec: control_card_spec(control),
                    cursor: cursor.as_ref() == Some(&key),
                    selected: selection.contains(&key),
                    unavailable: None,
                }
            })
            .collect();
        // Sections apply to every presented card, including Core controls.
        // Controls have no declared section and therefore remain in default.
        self.presented_card_sections = vec![None; self.presented_cards.len()];
        let mut scope_cards = Vec::new();
        if !sigil_active {
            let typed = query.to_lowercase();
            let mixed = scope_items.windows(2).any(|pair| pair[0].1 != pair[1].1);
            for (item, author, cursor, selected) in &scope_items {
                let mut tags = self.domain_tag(*author, mixed);
                // A thing found in several places says how many; Core knows
                // because it folded them into this card (§10.6).
                if let Some(folded) = self.folded.get(&item.identity)
                    && !folded.is_empty()
                {
                    tags.push(format!("×{}", folded.len() + 1));
                }
                // Relations are contextual, not list-card decoration:
                // resolving every offered relation here would fan out
                // Provider work once per result (§1.2).
                let mut spec = self.item_card_spec(*author, item, tags);
                // Where the typed words are in the name, found the way
                // Providers weigh them (§10.6), for a Frontend to show.
                spec.primary_matches = manifold_provider::score::spans(&spec.primary, &typed);
                // A line that quotes what was found, from where the quotation
                // starts, so a line number is not mistaken for a match.
                if let Some(found) = item.presentation_hints.found_in
                    && let Some(quoted) = spec
                        .supporting
                        .get(found.line)
                        .and_then(|line| line.get(found.from..))
                {
                    spec.supporting_matches = manifold_provider::score::spans(quoted, &typed)
                        .into_iter()
                        .map(|range| (found.line, range.start + found.from..range.end + found.from))
                        .collect();
                }
                scope_cards.push(PresentedCard {
                    key: CardKey::Item(item.identity.clone()),
                    spec,
                    cursor: *cursor,
                    selected: *selected,
                    unavailable: self
                        .invocation_subject_unavailable
                        .get(&item.identity)
                        .cloned(),
                });
            }
        }
        if !sigil_active {
            self.declared_sections = self
                .providers
                .iter()
                .enumerate()
                .flat_map(|(author, provider)| {
                    provider
                        .sections()
                        .into_iter()
                        .map(move |section| (author, section))
                })
                .collect();
            self.presented_card_sections.extend(
                scope_items
                    .iter()
                    .map(|(item, author, _, _)| self.providers[*author].section_for(item)),
            );
            self.presented_card_sections.extend(
                promoted_actions
                    .iter()
                    .map(|promoted| Some(promoted.section.clone())),
            );
        }
        self.presented_cards.extend(scope_cards);
        if !sigil_active {
            self.presented_cards
                .extend(promoted_actions.iter().map(|promoted| {
                    let key = CardKey::Action(promoted.action.id.clone());
                    PresentedCard {
                        key: key.clone(),
                        spec: action_card_spec(&promoted.action),
                        cursor: cursor.as_ref() == Some(&key),
                        selected: selection.contains(&key),
                        unavailable: promoted.action.unavailable.clone().or_else(|| {
                            self.invocation_unavailable
                                .get(&(promoted.adapter, promoted.action.id.clone()))
                                .cloned()
                        }),
                    }
                }));
        }
        let fallbacks = if sigil_active {
            Vec::new()
        } else {
            self.fallback_cards()
        };
        for (card, _) in &fallbacks {
            self.presented_cards.push(PresentedCard {
                key: CardKey::Modifier(card.id.clone()),
                spec: self.modifier_card_spec(card),
                cursor: false,
                selected: false,
                unavailable: None,
            });
            self.presented_card_sections.push(None);
        }
        let display_order = self
            .ordered_card_indices()
            .into_iter()
            .filter_map(|index| match &self.presented_cards[index].key {
                CardKey::Item(_) | CardKey::Action(_) => {
                    Some(self.presented_cards[index].key.clone())
                }
                CardKey::Control(_) | CardKey::Modifier(_) => None,
            })
            .collect();
        self.interaction
            .layers
            .top_mut()
            .replace_display_order(display_order);
        let fallback_keys: Vec<CardKey> = fallbacks
            .iter()
            .map(|(card, _)| CardKey::Modifier(card.id.clone()))
            .collect();
        // A live update must not pull the Cursor off an offer it is on.
        if let Some(previous) = live_previous_keys
            && !self
                .interaction
                .layers
                .top()
                .cursor()
                .current()
                .is_some_and(|current| fallback_keys.contains(current))
        {
            self.interaction.layers.top_mut().reanchor_cursor(&previous);
        }
        // §2's Cursor invariant is established from the same section order
        // that assembled the cards above, rather than a second item/action
        // sequence. Core Controls remain leading cards of their default section.
        let mut all_keys = leading_keys;
        if !sigil_active {
            all_keys.extend(self.interaction.layers.top().own_keys());
        }
        all_keys.extend(fallback_keys);
        self.interaction
            .layers
            .top_mut()
            .cursor_mut()
            .establish(&all_keys, &ineligible_keys);
        let cursor = self.interaction.layers.top().cursor().current().cloned();
        let selection = self.interaction.layers.top().selection().clone();
        for card in &mut self.presented_cards {
            card.cursor = cursor.as_ref() == Some(&card.key);
            card.selected = selection.contains(&card.key);
        }
        let cardspecs_built = Instant::now();

        QueryTimings {
            providers_searched,
            cardspecs_built,
        }
    }

    /// Renders an action Layer's own bid cards (§9.1) rather than a fresh
    /// provider search — the actions were already decided at push time
    /// (§5.13) and are never re-queried. Compared by `ActionId` now
    /// rather than an `ItemId` built from the action's `id` string — the
    /// misuse that stand-in was (§3.3: an Action is not an Item, and has
    /// no provenance for §3.2's identity to apply to).
    fn render_item_layer(&mut self) -> QueryTimings {
        let providers_searched = Instant::now();

        // A changed tail replaces the visible set just as it does in a
        // Scope Layer (§7.1): clear the old anchor, then establish the
        // first matching action below.
        if self.query_changed {
            self.interaction.layers.top_mut().cursor_mut().clear();
        }
        let action_keys = self.interaction.layers.top().own_keys();
        self.interaction
            .layers
            .top_mut()
            .cursor_mut()
            .establish(&action_keys, &[]);

        let top = self.interaction.layers.top();
        let LayerKind::Item { .. } = top.kind() else {
            unreachable!("render dispatches here only when the top Layer is an Action layer");
        };
        let cursor = top.cursor().current();
        let selection = top.selection();
        self.presented_cards = top
            .cards()
            .iter()
            .map(|card| {
                let key = card.key();
                PresentedCard {
                    key: key.clone(),
                    spec: match card {
                        layer::ActionCard::Action(action) => action_card_spec(action),
                        layer::ActionCard::Item(item) => card_spec(item, Vec::new()),
                    },
                    cursor: cursor == Some(&key),
                    selected: selection.contains(&key),
                    unavailable: match card {
                        layer::ActionCard::Action(action) => {
                            action.unavailable.clone().or_else(|| {
                                // A failure is recorded under the real id.
                                let id = self
                                    .borrowed
                                    .get(&action.id)
                                    .map_or(&action.id, |borrowed| &borrowed.action.id);
                                top.action_author(&action.id).and_then(|adapter| {
                                    self.invocation_unavailable
                                        .get(&(adapter, id.clone()))
                                        .cloned()
                                })
                            })
                        }
                        layer::ActionCard::Item(_) => None,
                    },
                }
            })
            .collect();
        self.presented_card_sections = vec![None; self.presented_cards.len()];
        let cardspecs_built = Instant::now();

        QueryTimings {
            providers_searched,
            cardspecs_built,
        }
    }

    /// Renders the two Core-authored confirmation Controls (§11.4). The
    /// Layer owns its prompt until a context panel exists (§9.4); this
    /// frontend-neutral card interface cannot carry panel content, so this
    /// render intentionally contains only Cancel and Confirm.
    fn render_confirmation(&mut self) -> QueryTimings {
        let providers_searched = Instant::now();
        let controls = self.controls();
        let keys: Vec<CardKey> = controls
            .iter()
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        let ineligible: Vec<CardKey> = controls
            .iter()
            .filter(|control| !control.default_cursor_eligible)
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        self.interaction
            .layers
            .top_mut()
            .cursor_mut()
            .establish(&keys, &ineligible);

        let top = self.interaction.layers.top();
        let cursor = top.cursor().current();
        let selection = top.selection();
        // Why the last attempt was refused (§5.10), on the card that retries.
        let refused = self
            .refusal()
            .filter(|reason| self.secret_prompt().is_none() || **reason != Unavailable::Failed);
        self.presented_cards = controls
            .iter()
            .map(|control| {
                let key = CardKey::Control(control.id.clone());
                PresentedCard {
                    key: key.clone(),
                    spec: control_card_spec(control),
                    cursor: cursor == Some(&key),
                    selected: selection.contains(&key),
                    unavailable: refused
                        .filter(|_| control.id == confirm_control_id())
                        .cloned(),
                }
            })
            .collect();
        self.presented_card_sections = vec![None; self.presented_cards.len()];
        let cardspecs_built = Instant::now();

        QueryTimings {
            providers_searched,
            cardspecs_built,
        }
    }

    fn search_all(
        &mut self,
        query: &str,
        modifiers: &[ModifierId],
        scope_authors: &[usize],
    ) -> Vec<Found> {
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        self.search_unavailable.clear();
        if !query.is_empty() {
            self.remind_providers();
        }
        let typed = query.trim().to_lowercase();
        let (conditions, _) = self.conditions_for(modifiers);
        let mut searched_unavailable = Vec::new();
        let mut awaited: BTreeMap<usize, String> = BTreeMap::new();
        let mut items: Vec<_> = self
            .providers
            .iter()
            .enumerate()
            .filter(|(author, _)| Self::scope_allows(&self.addressed_only, *author, scope_authors))
            .filter_map(|(author, provider)| {
                Some((author, provider, self.modifiers_for(author, modifiers)?))
            })
            .flat_map(|(author, provider, own)| {
                let mut result =
                    provider.search_under(query, &own, &conditions, &source, RESULT_BUDGET);
                result.items = self.within_conditions(result.items, &conditions);
                // A Provider whose answer is still on its way says so, unless
                // its search has already failed: that is not also waiting.
                if result.reason.is_none()
                    && let Some(waiting) = provider.awaiting(query, &source)
                {
                    awaited.insert(author, waiting);
                }
                if let Some(reason) = result.reason {
                    searched_unavailable.push((
                        provider
                            .sections()
                            .first()
                            .map(|section| section.id.clone()),
                        reason,
                    ));
                }
                result
                    .items
                    .into_iter()
                    .map(|item| {
                        let used = self.used(author, &item, &typed);
                        Found {
                            author,
                            base: provider.weight(&item, query, used),
                            sources: provider.sources(&item),
                            item,
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        self.search_unavailable = searched_unavailable;
        self.awaiting = awaited;
        self.refresh_busy();
        // Stable sorting keeps a Provider's deterministic fallback intact when
        // weights tie, while Core remains the owner of the final sequence.
        let refining = !typed.is_empty();
        items.sort_by_key(|found| std::cmp::Reverse(found.weight(refining)));
        // An order the request asked for outranks relevance, and the stable
        // sort leaves relevance as the tie-break.
        if let Some(order) = conditions.order() {
            items.sort_by(|a, b| order.compare(&a.item, &b.item));
        }
        items.truncate(RESULT_BUDGET);
        items
    }

    /// `busy` from `awaiting`: the names of what is still coming, once each.
    fn refresh_busy(&mut self) {
        let mut names: Vec<&str> = Vec::new();
        for name in self.awaiting.values() {
            if !names.contains(&name.as_str()) {
                names.push(name);
            }
        }
        self.busy = (!names.is_empty()).then(|| format!("searching {}…", names.join(", ")));
    }

    /// Removes what the request's conditions show to be out, from whatever a
    /// Provider returned (§4.2). A Provider that pruned while it searched has
    /// nothing removed here; one that ignored them is still held to them. What
    /// cannot be read without forcing a lazy attribute is kept.
    fn within_conditions(&self, items: Vec<Item>, conditions: &Conditions) -> Vec<Item> {
        if conditions.is_empty() {
            return items;
        }
        let lazy: BTreeSet<&AttributeName> = self.registry.lazy_attribute_names().collect();
        items
            .into_iter()
            .filter(|item| !conditions.refutes(item, |attribute| lazy.contains(attribute)))
            .collect()
    }

    /// One card per thing: where exactly one result recognises a key, the raw
    /// sightings of that key fold into it. The card takes the best weight any
    /// of them had, and more for being found in more than one place (§10.6),
    /// which Core can count without knowing what the thing is. Two
    /// recognitions are left alone rather than guessed between.
    fn join_sightings(&mut self, found: Vec<Found>, refining: bool) -> Vec<(usize, Item)> {
        self.folded.clear();
        let seen: Vec<Option<Sighting>> = found
            .iter()
            .map(|found| self.providers[found.author].sighting(&found.item))
            .collect();
        let mut recognised = BTreeMap::<&IdentityKey, Vec<usize>>::new();
        for (index, sighting) in seen.iter().enumerate() {
            if let Some(Sighting::Recognised(key)) = sighting {
                recognised.entry(key).or_default().push(index);
            }
        }
        // Where each result goes: itself, or into the card that leads it.
        let leads: Vec<Option<usize>> = seen
            .iter()
            .map(|sighting| match sighting {
                Some(Sighting::Raw(key)) => match recognised.get(key)?.as_slice() {
                    [leader] => Some(*leader),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let mut shown = Vec::new();
        for (index, own) in found.iter().enumerate() {
            if let Some(leader) = leads[index] {
                self.folded
                    .entry(found[leader].item.identity.clone())
                    .or_default()
                    .push(own.item.clone());
                continue;
            }
            let mut joined = Found {
                base: own.base,
                sources: own.sources,
                ..own.clone()
            };
            for (other, lead) in leads.iter().enumerate() {
                if *lead == Some(index) {
                    joined.base = joined.base.max(found[other].base);
                    joined.sources += found[other].sources;
                }
            }
            shown.push((index, joined));
        }
        // Stable on where each began, as the Provider's order is the tie-break.
        shown.sort_by_key(|(index, joined)| (std::cmp::Reverse(joined.weight(refining)), *index));
        shown
            .into_iter()
            .map(
                |(
                    _,
                    Found {
                        author, mut item, ..
                    },
                )| {
                    // What a folded sighting matched on is why the card is here,
                    // so the card says so (§10.2).
                    let matched = AttributeName::new("matched-text");
                    if let Some(Attribute::Text(line)) = self
                        .folded
                        .get(&item.identity)
                        .and_then(|folded| folded.iter().find_map(|s| s.attributes.get(&matched)))
                    {
                        item.presentation_hints.supporting.insert(0, line.clone());
                    }
                    (author, item)
                },
            )
            .collect()
    }

    /// The actions of whatever folded into `subject`, each saying what it acts
    /// on. A sighting's default is left out: the card's own default stands for
    /// opening the thing.
    fn borrow_actions(&mut self, subject: &[Item]) -> Vec<Action> {
        self.borrowed.clear();
        let [leader] = subject else {
            return Vec::new();
        };
        let mut shown = Vec::new();
        // What the card already offers for itself is not offered again.
        let own: BTreeSet<ActionId> = self
            .offered_actions_for(subject)
            .into_iter()
            .map(|(_, action)| action.id)
            .collect();
        for sighting in self
            .folded
            .get(&leader.identity)
            .cloned()
            .unwrap_or_default()
        {
            let subject = std::slice::from_ref(&sighting);
            let default = self
                .default_action_for(subject)
                .map(|(_, action)| action.id);
            for (adapter, action) in self.offered_actions_for(subject) {
                if Some(&action.id) == default.as_ref() || own.contains(&action.id) {
                    continue;
                }
                let id = ActionId::from_str(&format!("sighting:{}", self.borrowed.len()));
                let mut card = action.clone();
                card.id = id.clone();
                card.label = format!("{} {}", card.label, sighting.kind.to_lowercase());
                shown.push(card);
                self.borrowed.insert(
                    id,
                    Borrowed {
                        adapter,
                        action,
                        subject: sighting.clone(),
                    },
                );
            }
        }
        shown
    }

    fn modifier_request(&self, tail: &str) -> (String, Vec<ModifierId>) {
        let cursor = self.interaction.layers.top().tail().text_cursor();
        let mut query = Vec::new();
        let mut modifiers = Vec::new();
        for (range, token) in sigil::token_ranges(tail) {
            if let Some(candidates) = self.modifier_candidates(token) {
                let resolved: Vec<_> = candidates
                    .into_iter()
                    .filter(|candidate| candidate.label == token)
                    .filter(|candidate| !Self::awaits_value(candidate))
                    .map(|candidate| candidate.id)
                    .collect();
                if !resolved.is_empty() {
                    if range.end < cursor {
                        modifiers.extend(resolved);
                    }
                    continue;
                }
            }
            query.push(token);
        }
        (query.join(" "), modifiers)
    }

    fn current_modifier_candidate(&self) -> Option<Modifier> {
        let tail = self.interaction.layers.top().tail().buffer();
        let token = sigil::tokens(tail).last()?;
        let candidates = self.modifier_candidates(token)?;
        candidates
            .iter()
            .find(|candidate| candidate.label == token)
            .cloned()
            .or_else(|| {
                candidates
                    .into_iter()
                    .find(|candidate| candidate.label != token)
            })
    }

    fn current_scope_candidate(&self) -> Option<Modifier> {
        let tail = self.interaction.layers.top().tail().buffer();
        let token = sigil::tokens(tail).last()?;
        let candidates = self.scope_candidates(token)?;
        candidates
            .iter()
            .find(|candidate| candidate.label == token)
            .cloned()
            .or_else(|| {
                candidates
                    .into_iter()
                    .find(|candidate| candidate.label != token)
            })
    }

    fn open_modifier_candidates(&self, tail: &str) -> Option<Vec<Modifier>> {
        let cursor = self.interaction.layers.top().tail().text_cursor();
        let (_, token) = sigil::token_ranges(tail)
            .find(|(range, _)| range.contains(&cursor) || range.end == cursor)?;
        self.modifier_candidates(token)
    }

    fn open_scope_candidates(&self, tail: &str) -> Option<Vec<Modifier>> {
        let cursor = self.interaction.layers.top().tail().text_cursor();
        let (_, token) = sigil::token_ranges(tail)
            .find(|(range, _)| range.contains(&cursor) || range.end == cursor)?;
        self.scope_candidates(token)
    }

    fn modifier_under_cursor(&self) -> Option<Modifier> {
        let CardKey::Modifier(id) = self.interaction.layers.top().cursor().current()? else {
            return None;
        };
        self.suggestions()?
            .into_iter()
            .find(|modifier| modifier.id == *id)
    }

    /// The Modifiers a sigil at the text cursor offers, in the order shown: an
    /// exact name first, so the Cursor starts on what was typed (§12). `None`
    /// where a Layer's own results are what is shown.
    fn suggestions(&self) -> Option<Vec<Modifier>> {
        let layer = self.interaction.layers.top();
        if !matches!(layer.kind(), LayerKind::Scope { .. }) {
            return None;
        }
        let tail = layer.tail().buffer();
        let mut candidates = self
            .open_modifier_candidates(tail)
            .or_else(|| self.open_scope_candidates(tail))?;
        let cursor = layer.tail().text_cursor();
        if let Some((_, token)) = sigil::token_ranges(tail)
            .find(|(range, _)| range.contains(&cursor) || range.end == cursor)
        {
            candidates.sort_by_key(|candidate| candidate.label != token);
        }
        Some(candidates)
    }

    /// What the Cursor moves through while a sigil's answers stand in for the
    /// results: those answers alone, never the list hidden behind them.
    fn suggestion_keys(&self) -> Option<Vec<CardKey>> {
        if let Some(modifiers) = self.suggestions() {
            return Some(
                modifiers
                    .into_iter()
                    .map(|modifier| CardKey::Modifier(modifier.id))
                    .collect(),
            );
        }
        self.sigil_controls().map(|_| self.control_keys())
    }

    /// A scope reads as what it is, with a glyph, and keeps the `@name` that
    /// is typed beneath it. Any other Modifier is shown as it is typed.
    fn modifier_card_spec(&self, modifier: &Modifier) -> CardSpec {
        let (glyph, primary, supporting) = match self.scope_cards.get(&modifier.id) {
            Some(card) => (
                card.glyph.clone(),
                card.name.clone(),
                vec![modifier.label.clone()],
            ),
            // The typed form stays the primary: the ghost text completes
            // from it (§12.2). What it means goes beneath, as the name it
            // takes once committed and what it does, where the Provider
            // said.
            None => {
                let meaning = match (&modifier.title, &modifier.detail) {
                    (Some(title), Some(detail)) => vec![format!("{title} · {detail}")],
                    (Some(title), None) => vec![title.clone()],
                    (None, Some(detail)) => vec![detail.clone()],
                    (None, None) => Vec::new(),
                };
                (modifier.glyph.clone(), modifier.label.clone(), meaning)
            }
        };
        CardSpec {
            gauges: Default::default(),
            primary_matches: Vec::new(),
            supporting_matches: Vec::new(),
            glyph,
            primary,
            markers: Vec::new(),
            supporting,
            bound_slots: Vec::new(),
            bound_unavailable: BTreeMap::new(),
            visual: None,
        }
    }

    fn is_scope_modifier(&self, modifier: &ModifierId) -> bool {
        self.scope_modifiers
            .iter()
            .any(|(_, candidate)| candidate.id == *modifier)
    }

    /// The domains addressed: by an `@` Modifier, or failing that by the
    /// window the session is attached to (§8.3). A picker (§11.3) is looking
    /// for a destination, which attachment says nothing about.
    fn scope_authors(&self, modifiers: &[ModifierId]) -> Vec<usize> {
        let mut authors: Vec<usize> = self
            .scope_modifiers
            .iter()
            .filter_map(|(author, candidate)| modifiers.contains(&candidate.id).then_some(*author))
            .collect();
        if authors.is_empty() && self.interaction.layers.top().pending_argument().is_none() {
            authors.extend(self.rooted);
        }
        authors
    }

    /// Whether the Provider at `author` takes part in a request addressed to
    /// `scope_authors`; none addressed means the global scope (§8.5).
    fn scope_allows(addressed_only: &[bool], author: usize, scope_authors: &[usize]) -> bool {
        if scope_authors.is_empty() {
            !addressed_only[author]
        } else {
            scope_authors.iter().all(|scope| *scope == author)
        }
    }

    fn render_modifier_candidates(
        &mut self,
        modifiers: Vec<Modifier>,
        query_changed: bool,
    ) -> QueryTimings {
        let providers_searched = Instant::now();
        if query_changed {
            self.interaction.layers.top_mut().cursor_mut().clear();
        }
        let keys: Vec<_> = modifiers
            .iter()
            .map(|modifier| CardKey::Modifier(modifier.id.clone()))
            .collect();
        self.interaction
            .layers
            .top_mut()
            .cursor_mut()
            .establish(&keys, &[]);
        let cursor = self.interaction.layers.top().cursor().current();
        self.presented_cards = modifiers
            .iter()
            .map(|modifier| PresentedCard {
                key: CardKey::Modifier(modifier.id.clone()),
                spec: self.modifier_card_spec(modifier),
                cursor: cursor == Some(&CardKey::Modifier(modifier.id.clone())),
                selected: false,
                unavailable: None,
            })
            .collect();
        self.presented_card_sections = vec![None; self.presented_cards.len()];
        QueryTimings {
            providers_searched,
            cardspecs_built: Instant::now(),
        }
    }

    /// Lists `container`'s children (§8.2), routed by asking every
    /// Provider in turn and taking the first `Some` — the same shape as
    /// `search_all`'s fan-out, except a container query has exactly one
    /// right answer rather than a set to concatenate, because
    /// `container.provenance` names the one Provider that could possibly
    /// recognise it (§4.2). `Provider::children`'s own doc comment is
    /// where that recognition actually happens; Core does not duplicate
    /// it here, and does not construct or interpret `container` itself.
    ///
    /// No Provider claiming `container` (today: unreachable, since a
    /// container binding is only ever built from an Item a Provider just
    /// emitted) falls back to an empty, unavailable-free listing rather
    /// than surfacing unavailability — nothing in this slice exercises
    /// that path, and inventing a reason for it would be guessing ahead
    /// of a real case.
    fn children_of(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
    ) -> Vec<(usize, Item)> {
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        let (conditions, _) = self.conditions_for(modifiers);
        let found = self
            .providers
            .iter()
            .enumerate()
            .find_map(|(author, provider)| {
                let own = self.modifiers_for(author, modifiers)?;
                // Typing looks beneath the container, not only at its
                // direct children, where the Provider can.
                provider
                    .search_within_under(
                        container,
                        query,
                        &own,
                        &conditions,
                        &source,
                        RESULT_BUDGET,
                    )
                    .or_else(|| {
                        provider.children_under(container, query, &own, &conditions, RESULT_BUDGET)
                    })
                    .map(|result| (author, self.within_conditions(result.items, &conditions)))
            });
        let Some((author, items)) = found else {
            return Vec::new();
        };
        let typed = query.trim().to_lowercase();
        let mut weighed: Vec<(i64, Item)> = items
            .into_iter()
            .take(RESULT_BUDGET)
            .map(|item| {
                // A listing keeps its own order. Typing asks for the best
                // match, which is worth ranking like any other (§10.6).
                let weight = match typed.is_empty() {
                    true => 0,
                    false => {
                        let used = self.used(author, &item, &typed);
                        self.providers[author].weight(&item, query, used)
                    }
                };
                (weight, item)
            })
            .collect();
        weighed.sort_by_key(|(weight, _)| std::cmp::Reverse(*weight));
        if let Some(order) = conditions.order() {
            weighed.sort_by(|(_, a), (_, b)| order.compare(a, b));
        }
        weighed
            .into_iter()
            .map(|(_, item)| (author, item))
            .collect()
    }

    /// Resolves only the lazy names a visible card needs. `Nothing` is a
    /// terminal cache entry, so a non-image does not reopen on every redraw.
    fn attributes_for_presented_item(
        &mut self,
        author: usize,
        item: &Item,
    ) -> BTreeMap<AttributeName, Attribute> {
        let mut attributes = item.attributes.clone();
        let names: Vec<_> = self.registry.lazy_attribute_names().cloned().collect();
        let unresolved: Vec<_> = names
            .iter()
            .filter(|name| {
                !self.attribute_cache.contains_key(&AttributeCacheKey {
                    author,
                    item: item.identity.clone(),
                    name: (*name).clone(),
                })
            })
            .cloned()
            .collect();
        if !unresolved.is_empty() {
            let source = SourceRouter {
                integrators: Arc::clone(&self.integrators),
            };
            let resolved = self.providers[author].resolve_attributes(item, &unresolved, &source);
            for name in unresolved {
                let value = resolved.get(&name).cloned();
                self.attribute_cache.insert(
                    AttributeCacheKey {
                        author,
                        item: item.identity.clone(),
                        name,
                    },
                    value.map_or(AttributeResolution::Nothing, AttributeResolution::Value),
                );
            }
        }
        for name in names {
            let key = AttributeCacheKey {
                author,
                item: item.identity.clone(),
                name: name.clone(),
            };
            match self
                .attribute_cache
                .entry(key)
                .or_insert(AttributeResolution::Unresolved)
            {
                AttributeResolution::Value(value) => {
                    attributes.insert(name, value.clone());
                }
                AttributeResolution::Unresolved | AttributeResolution::Nothing => {}
            }
        }
        attributes
    }

    fn item_card_spec(&mut self, author: usize, item: &Item, markers: Vec<String>) -> CardSpec {
        let hints = if self
            .visibility
            .cards
            .contains(&CardKey::Item(item.identity.clone()))
        {
            let attributes = self.attributes_for_presented_item(author, item);
            self.providers[author].presents().map_or_else(
                || item.presentation_hints.clone(),
                |presents| presents.presentation_hints(item, &attributes),
            )
        } else {
            item.presentation_hints.clone()
        };
        card_spec_from_hints(&hints, markers)
    }

    /// Names the domain that answered, where a listing mixes several and a
    /// card would not otherwise say.
    fn domain_tag(&self, author: usize, mixed: bool) -> Vec<String> {
        self.scope_modifiers
            .iter()
            .find(|(scope, _)| mixed && *scope == author)
            .map(|(_, modifier)| modifier.label[1..].to_string())
            .into_iter()
            .collect()
    }

    /// What is related to `item`, each under the label of the relation that
    /// reached it (§13.3), grouped as the relations were offered.
    fn related_items_for(&mut self, author: usize, item: &Item) -> Vec<(String, Item)> {
        self.relation_items(author, item)
            .into_iter()
            .flat_map(|(offer, items)| {
                items
                    .into_iter()
                    .map(move |item| (offer.label.clone(), item))
            })
            .collect()
    }

    fn relation_items(&mut self, author: usize, item: &Item) -> Vec<(RelationOffer, Vec<Item>)> {
        let mut offers = Vec::new();
        for (offering, provider) in self.providers.iter().enumerate() {
            for offer in provider.relations(item) {
                if self.registry.lookup_relation_name(&offer.name).is_ok() {
                    offers.push((offering, offer));
                }
            }
        }
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        offers
            .into_iter()
            .filter_map(|(offering, offer)| {
                let key = RelationCacheKey {
                    author,
                    item: item.identity.clone(),
                    relation: offer.name.clone(),
                    offering,
                };
                let state = self
                    .relation_cache
                    .entry(key)
                    .or_insert(RelationResolution::Unresolved);
                if matches!(state, RelationResolution::Unresolved) {
                    *state = self.providers[offering]
                        .resolve_relation(item, &offer.name, &source)
                        .filter(|items| !items.is_empty())
                        .map_or(RelationResolution::Nothing, RelationResolution::Items);
                }
                match state {
                    RelationResolution::Items(items) => Some((offer, items.clone())),
                    RelationResolution::Unresolved | RelationResolution::Nothing => None,
                }
            })
            .collect()
    }

    /// Asks whichever Provider emitted `item` how it commits into the
    /// Entry (§12.3, §12.4) — the same shape as `children_of`: Core hands
    /// the item back to its emitter and asks a question only the emitter
    /// can answer, routed by provenance rather than assumed from shape.
    /// `None` if no Provider claims `item` or the one that does declines
    /// to commit it; either way the caller proceeds without a token
    /// rather than treating the absence as an error.
    fn commit_token_for(&self, item: &Item) -> Option<CommittedToken> {
        self.providers
            .iter()
            .find_map(|provider| provider.commit(item))
    }

    /// Which actions are offered on a Subject (§4.3, §4.4, and §11's
    /// first two action states — declared, offered; nothing here invokes
    /// anything). Every Adapter is consulted independently with the same
    /// subject slice and decides for itself whether it bids — each
    /// Adapter does its own facet intersection over every member (§4.4;
    /// `FileAdapter` and `ContainerAdapter` already do, via
    /// `subject.iter().all(...)`) — and Core does not order Adapters,
    /// does not prioritise one over another, and does not let one
    /// Adapter's result influence another's; it only merges what came
    /// back, deduplicating only repeated bids from the same Adapter for the
    /// same id. An id is an Adapter-declared action identity, not a global
    /// identity across independent capability offers (§4.3).
    ///
    /// The default action (§4.3: derived from a uniform kind) is not
    /// implemented here. Kind is still a placeholder string in the files
    /// Provider (see its own doc comment), so there is nothing real yet
    /// to derive a default from — this is a gap, noted rather than faked
    /// with a guess at what "the" default should be.
    ///
    /// §6.1's first checkpoint is the last step. A failed premise has the
    /// meaning its Adapter declared (§11.1): omit an action that is not
    /// relevant here, or retain an applicable action as unavailable. `&mut
    /// self` rather than `&self`, unlike the bidding loop above, because
    /// that check may probe an Integrator and cache the answer (§6.2) —
    /// bidding itself stays a pure, read-only fan-out.
    pub fn actions_for(&mut self, subject: &[Item]) -> Vec<Action> {
        self.offered_actions_for(subject)
            .into_iter()
            .map(|(_, action)| action)
            .collect()
    }

    fn offered_actions_for(&mut self, subject: &[Item]) -> Vec<(usize, Action)> {
        let mut seen_offers = std::collections::BTreeSet::new();
        let mut merged = Vec::new();

        for (adapter, adapter_impl) in self.adapters.iter().enumerate() {
            for action in adapter_impl.actions(subject) {
                if seen_offers.insert((adapter, action.id.clone())) {
                    merged.push((adapter, action));
                }
            }
        }

        merged
            .into_iter()
            .filter_map(|(adapter, mut action)| {
                let premises = self.check_premises(&action);
                if let Some(reason) = premises.iter().find_map(|(failure, result)| {
                    (*failure == PremiseFailure::Unavailable)
                        .then(|| {
                            result.clone().err().or_else(|| {
                                matches!(result, Ok(false)).then_some(Unavailable::NotApplicable)
                            })
                        })
                        .flatten()
                }) {
                    action.unavailable = Some(reason);
                    return Some((adapter, action));
                }
                premises
                    .iter()
                    .all(|(_, result)| matches!(result, Ok(true)))
                    .then_some((adapter, action))
            })
            .collect()
    }

    /// Promoted actions are selected by their Adapter declaration, then their
    /// own premise is offered once for the Item they act on (§6, §11.2).
    fn promoted_actions_for_visible_items(&mut self) -> Vec<layer::PromotedAction> {
        let items = self.interaction.layers.top().items().to_vec();
        let mut ids = BTreeSet::new();
        let mut promoted = Vec::new();
        for item in items {
            let promoted_ids: BTreeSet<_> = self
                .adapters
                .iter()
                .flat_map(|adapter| adapter.actions(std::slice::from_ref(&item)))
                .filter_map(|action| {
                    matches!(action.exposure, Exposure::SelectionViewSection(_))
                        .then_some(action.id)
                })
                .collect();
            if promoted_ids.is_empty() {
                continue;
            }
            for (adapter, action) in self.offered_actions_for(std::slice::from_ref(&item)) {
                if promoted_ids.contains(&action.id)
                    && let Exposure::SelectionViewSection(section) = action.exposure.clone()
                    && ids.insert(action.id.clone())
                {
                    promoted.push(layer::PromotedAction {
                        action,
                        adapter,
                        subject: item.clone(),
                        section,
                    });
                }
            }
        }
        promoted
    }

    /// Refreshes §12.2's ghost text from the rendered card under the real
    /// Cursor. The read is deliberately after every Layer kind has built
    /// its `PresentedCard`s: a card's primary, not its role, determines
    /// whether it extends the tail. There is still no candidate set,
    /// ranking, or ambiguity resolution; moving the Cursor is the whole
    /// mechanism for previewing a different card.
    fn refresh_pending_completion(&mut self) {
        let tail = self.interaction.layers.top().tail().buffer().to_string();
        let cursor = self.interaction.layers.top().tail().text_cursor();
        let range = completion_token_range(&tail, cursor);
        let token = &tail[range.clone()];
        let pending_completion = self
            .presented_cards
            .iter()
            .find(|card| card.cursor)
            .filter(|_| !self.awaits_text())
            .map(|card| &card.spec.primary)
            .filter(|primary| completion_candidate_matches(primary, token))
            .map(|primary| PendingCompletion {
                candidate: primary.clone(),
                range,
            });
        self.interaction
            .layers
            .top_mut()
            .tail_mut()
            .set_pending_completion(pending_completion);
    }
}

struct SourceRouter {
    integrators: Arc<Vec<Arc<dyn Integrator>>>,
}

impl SourceAccess for SourceRouter {
    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let Some(integrator) = self
            .integrators
            .iter()
            .find(|integrator| integrator.serves().contains(&request.kind))
        else {
            return Err(Unavailable::NotApplicable);
        };
        integrator.source(request)
    }
}

/// One result of a search, with what is needed to place it among the rest.
#[derive(Clone)]
struct Found {
    author: usize,
    /// What its Provider weighed it at.
    base: i64,
    /// How many places it was found in.
    sources: usize,
    item: Item,
}

impl Found {
    /// With nothing typed there is nothing to corroborate.
    fn weight(&self, refining: bool) -> i64 {
        let more = if refining {
            manifold_provider::score::corroboration(self.sources)
        } else {
            0
        };
        self.base + more
    }
}

/// Folds a batch of per-request outcomes (§4.2: "Adapters produce a list
/// of requests") into the single value `Core::invoke_action` stores as
/// `last_outcome` (§11's last paragraph). **Deliberately no
/// partial-failure semantics**: the first `Err` short-circuits the whole
/// fold, reported as the aggregate — the same way one request's failure
/// already worked before a request could ever be a list. This means a
/// batch that partially succeeds (three files deleted, a fourth left in
/// place) is reported as failure with no distinction from a batch that
/// failed outright, and `invoke_action` never pops any Layer for it, even
/// though the filesystem already reflects the three that did go — naming
/// which member failed, and popping only what actually vanished, is
/// §4.4's per-member validation, the next-but-one task; this is the
/// attachment point for it, not an attempt to build it early.
///
/// A batch with no failures folds to `Ok(Outcome::SubjectGone)` if any
/// request reported it, `Ok(Outcome::Succeeded)` otherwise — deleting
/// four files is four `SubjectGone`s, all folded to one, which is why
/// `invoke_action` still hands `pop_layers_for_vanished_subject` the
/// *whole* original Subject unchanged rather than a per-request subset:
/// every request in a batch that reaches `Ok` here succeeded, so the
/// whole originally-fixed Subject is correctly gone, not a guess at which
/// part of it is.
fn aggregate_outcome(outcomes: Vec<Result<Outcome, Unavailable>>) -> Result<Outcome, Unavailable> {
    let mut any_subject_gone = false;
    for outcome in outcomes {
        match outcome {
            Err(reason) => return Err(reason),
            Ok(Outcome::SubjectGone) => any_subject_gone = true,
            // Already acted on where the request was made.
            Ok(Outcome::Succeeded | Outcome::ShownIn(_)) => {}
            Ok(Outcome::NeedsSecret(prompt)) => return Ok(Outcome::NeedsSecret(prompt)),
        }
    }
    if any_subject_gone {
        Ok(Outcome::SubjectGone)
    } else {
        Ok(Outcome::Succeeded)
    }
}

/// A candidate qualifies only if `text` is a genuine continuation of
/// `tail` — strictly longer, and a case-insensitive prefix — even where
/// a Provider's own search matches more loosely (the files Provider
/// matches by substring anywhere in the name, `matches_query`'s own doc
/// comment). §12.1 says completion and search must "agree on what counts
/// as a match" for *which items are even in play* — this narrows that
/// pool further, deciding which of them has anything Tab could
/// plausibly complete `tail` *to*. A substring match that does not start
/// at the beginning of the name has nothing to complete in that sense:
/// replacing `tail` with it would not read as finishing what was typed,
/// ghost text least of all (§12.2's own "one clear continuation").
fn completion_candidate_matches(text: &str, tail: &str) -> bool {
    text.len() > tail.len() && text.to_lowercase().starts_with(&tail.to_lowercase())
}

fn completion_token_range(tail: &str, cursor: usize) -> std::ops::Range<usize> {
    let start = tail[..cursor]
        .char_indices()
        .rev()
        .find(|(_, character)| character.is_whitespace())
        .map_or(0, |(index, character)| index + character.len_utf8());
    let end = tail[cursor..]
        .char_indices()
        .find(|(_, character)| character.is_whitespace())
        .map_or(tail.len(), |(index, _)| cursor + index);
    start..end
}

/// Core's Item → CardSpec conversion (§10.2), built only from an Item's
/// presentation hints — nothing else on Item is presentation, so nothing
/// else is read here.
fn card_spec(item: &Item, markers: Vec<String>) -> CardSpec {
    card_spec_from_hints(&item.presentation_hints, markers)
}

fn card_spec_from_hints(hints: &PresentationHints, added: Vec<String>) -> CardSpec {
    let mut markers = hints.trailing.clone();
    markers.extend(added);
    let markers_len = markers.len();
    CardSpec {
        primary_matches: Vec::new(),
        supporting_matches: Vec::new(),
        glyph: hints.glyph.clone(),
        primary: hints.primary.clone(),
        markers,
        supporting: hints.supporting.clone(),
        bound_slots: hints.bound_slots.clone(),
        bound_unavailable: BTreeMap::new(),
        visual: hints.visual.clone(),
        // A gauge says what a marker already says, so it needs the marker.
        gauges: hints.gauges.clone().within(markers_len),
    }
}

fn set_slot_value(spec: &mut CardSpec, slot: &CardSlot, value: &str) {
    match slot {
        CardSlot::Glyph => spec.glyph = value.to_string(),
        CardSlot::Primary => {
            spec.primary = value.to_string();
            // What was found was in the text this replaces.
            spec.primary_matches.clear();
        }
        CardSlot::Marker(index) => {
            if let Some(marker) = spec.markers.get_mut(*index) {
                *marker = value.to_string();
            }
        }
        CardSlot::Supporting(index) => {
            if let Some(line) = spec.supporting.get_mut(*index) {
                *line = value.to_string();
                // What was found was in the text this replaces.
                spec.supporting_matches.retain(|(at, _)| at != index);
            }
        }
        // A gauge's value that is not in its documented form changes nothing:
        // the card keeps what it last showed rather than show a guess.
        CardSlot::Meter => {
            if let (Some(meter), Some(permille)) = (
                &mut spec.gauges.meter,
                manifold_vocab::parse_permille(value),
            ) {
                meter.permille = permille;
            }
        }
        CardSlot::Series => {
            if let (Some(series), Some(samples)) = (
                &mut spec.gauges.series,
                manifold_vocab::parse_samples(value),
            ) {
                series.samples = samples;
            }
        }
        CardSlot::Status => {
            if let (Some(status), Some(level)) = (
                &mut spec.gauges.status,
                manifold_vocab::StatusLevel::from_name(value),
            ) {
                status.level = level;
            }
        }
    }
}

/// Core's Action → CardSpec conversion, the same shape `card_spec` gives
/// an Item: an Action's `glyph` and `label` are its own presentation
/// (§3, §9), already validated at declaration, so this is a field rename
/// rather than a decision.
fn action_card_spec(action: &Action) -> CardSpec {
    CardSpec {
        gauges: Default::default(),
        primary_matches: Vec::new(),
        supporting_matches: Vec::new(),
        glyph: action.glyph.clone(),
        primary: action.label.clone(),
        markers: Vec::new(),
        supporting: Vec::new(),
        bound_slots: Vec::new(),
        bound_unavailable: BTreeMap::new(),
        visual: None,
    }
}

/// Core's Control → CardSpec conversion, the same shape as the other two:
/// a Control's `glyph` and `label` are already resolved by the time one
/// exists (§4.2 — `Core::controls` asked whoever owns the destination, or
/// fell back to Core's own default), so converting it is a field rename,
/// not a decision.
fn control_card_spec(control: &Control) -> CardSpec {
    CardSpec {
        gauges: Default::default(),
        primary_matches: Vec::new(),
        supporting_matches: Vec::new(),
        glyph: control.glyph.clone(),
        primary: control.label.clone(),
        markers: Vec::new(),
        supporting: Vec::new(),
        bound_slots: Vec::new(),
        bound_unavailable: BTreeMap::new(),
        visual: None,
    }
}

/// Confirmation's prompt is derived only from the action's declaration,
/// never its id; its consequence is authored separately in the panel (§11.4).
fn confirmation_prompt(action: &Action, subject: &[Item]) -> String {
    // Named, so that what is about to go is read and not assumed.
    match subject {
        [item] => format!("{} {}?", action.label, item.presentation_hints.primary),
        _ => format!("{} {} items?", action.label, subject.len()),
    }
}

/// Stands for one character of a secret.
const MASK: char = '\u{2022}';

fn text_prompt(action: &Action, subject: &[Item]) -> String {
    match subject {
        [item] => format!("{}: {}", action.label, item.presentation_hints.primary),
        _ => format!("{}: {} items", action.label, subject.len()),
    }
}

/// The chip a subject leaves in the Entry once committed (§12.4). One Item's
/// key is its identity, not its text: two items may share a title, and editing
/// the text must not silently rebind the subject. Several subjects have no
/// single identity, so the chip says how many and its key names the first;
/// nothing reads a subject chip's key to act, only to tell it apart.
fn item_token(subject: &[Item]) -> Option<CommittedToken> {
    let first = subject.first()?;
    let label = match subject {
        [only] => only.presentation_hints.primary.clone(),
        several => format!("{} items", several.len()),
    };
    Some(CommittedToken {
        key: CardKey::Item(first.identity.clone()),
        label,
        glyph: first.presentation_hints.glyph.clone(),
        kind: CommittedTokenKind::Item,
    })
}

fn action_panel(
    subject: &[Item],
    details: Vec<Detail>,
    picture: Option<std::path::PathBuf>,
    lead: Option<VisualProminence>,
) -> PanelSpec {
    let [item] = subject else {
        return PanelSpec {
            heading: PanelValue {
                value: format!("{} items", subject.len()),
                binding: None,
            },
            visual: None,
            fields: Vec::new(),
        };
    };
    // §9.4, §13.1: what the emitting Provider already said about the Item,
    // and nothing Core worked out. The panel gathers no facts of its own, so
    // it cannot contradict inspection, and opening the Layer costs no probe.
    let hints = &item.presentation_hints;
    let value = |value: &str| PanelValue {
        value: value.to_string(),
        binding: None,
    };
    // The Provider's picture of the subject, else the one its card carries.
    let picture = picture.or_else(|| hints.visual.as_ref().map(|visual| visual.image.clone()));
    let visual = PanelVisual {
        glyph: hints.glyph.clone(),
        // A well only where there is a picture to put in it (§10.5), or where
        // the Provider says the subject is its glyph (§9.4); otherwise the
        // glyph is an accessory to the heading.
        prominence: match (&picture, lead) {
            (Some(_), _) => VisualProminence::Prominent,
            (None, Some(lead)) => lead,
            (None, None) => VisualProminence::Accessory,
        },
        image: value(&picture.map_or_else(String::new, |path| path.to_string_lossy().into_owned())),
    };
    let field = |label: &str, text: &str| PanelField {
        label: label.to_string(),
        value: value(text),
        progress: None,
    };
    // Labelled facts first: they are what the Provider chose to say. Its
    // supporting lines follow only when it said nothing labelled, so the same
    // fact is not shown twice in two shapes.
    let said: Vec<_> = if details.is_empty() {
        hints
            .supporting
            .iter()
            .map(|line| field("", line))
            .collect()
    } else {
        details
            .iter()
            .map(|detail| field(&detail.label, &detail.value))
            .collect()
    };
    let fields = std::iter::once(field("Kind", &item.kind))
        .chain(said)
        .collect();
    PanelSpec {
        heading: value(&hints.primary),
        visual: Some(visual),
        fields,
    }
}

fn apply_panel_binding(
    value: &mut PanelValue,
    name: &str,
    values: &BTreeMap<(Lease, String), Result<String, Unavailable>>,
    unavailable: &mut BTreeMap<String, Unavailable>,
) {
    let Some(binding) = &value.binding else {
        return;
    };
    let lease = Lease {
        element: LeaseElement::ContextPanel,
        subscription: binding.subscription.clone(),
    };
    let Some(result) = values.get(&(lease, binding.field.clone())) else {
        return;
    };
    match result {
        Ok(current) => {
            value.value.clone_from(current);
        }
        Err(reason) => {
            unavailable.insert(name.to_string(), reason.clone());
        }
    }
}

/// Back's id (§3.3, §4.2): fixed, because exactly one Control exists
/// today. Kept in one place rather than repeated at each call site — not
/// a name Core branches dispatch on (`Core::activate_control` reads
/// `performer`, never this), only the key a rendered Back card and a
/// Cursor movement over it need to agree on.
fn back_control_id() -> ControlId {
    ControlId::from_str("back")
}

fn quit_control_id() -> ControlId {
    ControlId::from_str("quit")
}

fn core_control_candidates(partial: &str) -> Vec<manifold_provider::SigilCandidate> {
    let control = Control {
        id: quit_control_id(),
        label: ":quit".to_string(),
        glyph: "\u{f011}".to_string(),
        performer: Performer::Core(CoreEffect::Dismiss),
        emphasis: ControlEmphasis::Normal,
        default_cursor_eligible: true,
        sigil_addressable: true,
    };
    control
        .sigil_addressable
        .then_some(control)
        .filter(|control| control.label[1..].starts_with(partial))
        .map(manifold_provider::SigilCandidate::Control)
        .into_iter()
        .collect()
}

fn cancel_control_id() -> ControlId {
    ControlId::from_str("cancel")
}

fn confirm_control_id() -> ControlId {
    ControlId::from_str("confirm")
}

/// Core's own Back presentation (§9.1) — used whenever the destination
/// Layer has no single owner to ask, or that owner declines. Plain and
/// unthemed on purpose (§10.3 is a Frontend's business, not Core's).
const DEFAULT_BACK_GLYPH: &str = "\u{f060}";
const DEFAULT_BACK_LABEL: &str = "Back";

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::{Presents, SearchResult};
    use manifold_vocab::{
        Action, ActionId, AttributeName, AttributeShape, BoundSlot, CardSlot, Facet, FacetContract,
        IntegratorEvent, Item, Lease, LiveOrdering, LiveResultSet, RequestKind, Section, SectionId,
        SubscriptionName,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    struct SilentProvider;
    impl Provider for SilentProvider {
        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult::default()
        }
    }

    struct SilentAdapter;
    impl Adapter for SilentAdapter {
        fn actions(&self, _subject: &[Item]) -> Vec<Action> {
            Vec::new()
        }
    }

    struct LiveCardProvider;
    impl Provider for LiveCardProvider {
        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult {
                items: vec![Item {
                    identity: ItemId::from_str("live"),
                    kind: "Live".to_string(),
                    facets: BTreeSet::new(),
                    attributes: BTreeMap::new(),
                    provenance: "test".to_string(),
                    presentation_hints: PresentationHints {
                        found_in: None,
                        gauges: Default::default(),
                        glyph: "*".to_string(),
                        primary: "static fallback".to_string(),
                        supporting: vec!["static copy".to_string(), "other fallback".to_string()],
                        bound_slots: vec![
                            BoundSlot {
                                slot: CardSlot::Primary,
                                subscription: SubscriptionName("test.live".to_string()),
                                field: "value".to_string(),
                            },
                            BoundSlot {
                                slot: CardSlot::Supporting(0),
                                subscription: SubscriptionName("test.live".to_string()),
                                field: "value".to_string(),
                            },
                            BoundSlot {
                                slot: CardSlot::Supporting(1),
                                subscription: SubscriptionName("test.live".to_string()),
                                field: "other".to_string(),
                            },
                        ],
                        trailing: Vec::new(),
                        visual: None,
                    },
                }],
                reason: None,
            }
        }
    }

    struct LeaseRecorder(Arc<Mutex<Vec<(bool, Lease)>>>);
    impl Integrator for LeaseRecorder {
        fn serves(&self) -> Vec<RequestKind> {
            Vec::new()
        }

        fn invoke(
            &self,
            _request: &manifold_vocab::InvocationRequest,
        ) -> Result<Outcome, Unavailable> {
            Err(Unavailable::NotApplicable)
        }

        fn subscriptions(&self) -> Vec<SubscriptionName> {
            vec![SubscriptionName("test.live".to_string())]
        }

        fn grant_lease(&self, lease: &Lease) {
            self.0.lock().unwrap().push((true, lease.clone()));
        }

        fn release_lease(&self, lease: &Lease) {
            self.0.lock().unwrap().push((false, lease.clone()));
        }
    }

    struct LiveSetProvider {
        responses: Arc<Mutex<Vec<Vec<Item>>>>,
        calls: Arc<AtomicUsize>,
    }

    type LeaseEvents = Arc<Mutex<Vec<(bool, Lease)>>>;

    impl Provider for LiveSetProvider {
        fn search(
            &self,
            _: &str,
            _: &[manifold_vocab::ModifierId],
            _: &dyn SourceAccess,
        ) -> SearchResult {
            self.calls.fetch_add(1, Ordering::Relaxed);
            SearchResult {
                items: self.responses.lock().unwrap().remove(0),
                reason: None,
            }
        }

        fn sections(&self) -> Vec<Section> {
            vec![Section {
                id: SectionId("live".to_string()),
                heading: "Live".to_string(),
                holds_in_search: false,
            }]
        }

        fn live_result_sets(&self) -> Vec<LiveResultSet> {
            vec![LiveResultSet {
                section: Some(SectionId("live".to_string())),
                subscription: SubscriptionName("test.live".to_string()),
                ordering: LiveOrdering::Stable,
            }]
        }

        fn section_for(&self, _: &Item) -> Option<SectionId> {
            Some(SectionId("live".to_string()))
        }
    }

    fn live_core(responses: Vec<Vec<Item>>) -> (Core, Arc<AtomicUsize>, LeaseEvents) {
        let calls = Arc::new(AtomicUsize::new(0));
        let events = Arc::new(Mutex::new(Vec::new()));
        let core = Core::new(
            vec![Box::new(LiveSetProvider {
                responses: Arc::new(Mutex::new(responses)),
                calls: Arc::clone(&calls),
            })],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
        )
        .unwrap();
        (core, calls, events)
    }

    fn live_lease() -> Lease {
        Lease {
            element: LeaseElement::Section(SectionId("live".to_string())),
            subscription: SubscriptionName("test.live".to_string()),
        }
    }

    fn trigger_live(core: &mut Core) {
        assert!(core.handle_event(IntegratorEvent::Invalidate(live_lease())));
        std::thread::sleep(Duration::from_millis(110));
        let _ = core.render();
    }

    fn live_item(name: &str) -> Item {
        Item {
            identity: ItemId::from_str(name),
            kind: "Live".to_string(),
            facets: BTreeSet::new(),
            attributes: BTreeMap::new(),
            provenance: "test".to_string(),
            presentation_hints: PresentationHints {
                found_in: None,
                gauges: Default::default(),
                glyph: "*".to_string(),
                primary: name.to_string(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                trailing: Vec::new(),
                visual: None,
            },
        }
    }

    #[test]
    fn a_live_rerun_keeps_existing_order_and_inserts_new_items_at_their_rank() {
        let (mut core, _, _) = live_core(vec![
            vec![live_item("a"), live_item("c")],
            vec![live_item("a"), live_item("b"), live_item("c")],
        ]);
        // Commit 3: a non-empty query keeps this unscoped root fanning
        // out; `LiveSetProvider::search` ignores its `query` argument, so
        // any non-empty text reaches the same fixed responses.
        let _ = core.set_buffer("x");
        trigger_live(&mut core);
        assert_eq!(
            core.top_layer()
                .items()
                .iter()
                .map(|item| item.presentation_hints.primary.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
    }

    #[test]
    fn a_live_rerun_reanchors_cursor_and_shrinks_selection() {
        let (mut core, _, _) = live_core(vec![
            vec![
                live_item("a"),
                live_item("b"),
                live_item("c"),
                live_item("d"),
                live_item("e"),
            ],
            vec![live_item("a"), live_item("b"), live_item("e")],
        ]);
        // Commit 3: see the comment on the previous test.
        let _ = core.set_buffer("x");
        core.handle_intent(Intent::CursorDown);
        core.handle_intent(Intent::CursorDown);
        core.handle_intent(Intent::ToggleSelection);
        trigger_live(&mut core);
        assert_eq!(
            core.cursor().current(),
            Some(&CardKey::Item(ItemId::from_str("b")))
        );
        assert!(core.selection().is_empty());
    }

    #[test]
    fn live_events_coalesce_and_an_unmounted_section_stops_rerunning() {
        let (mut core, calls, events) = live_core(vec![vec![live_item("a")], Vec::new()]);
        // Commit 3: see the comment on `a_live_rerun_keeps_existing_order_and_inserts_new_items_at_their_rank`.
        let _ = core.set_buffer("x");
        for _ in 0..3 {
            assert!(core.handle_event(IntegratorEvent::Invalidate(live_lease())));
        }
        std::thread::sleep(Duration::from_millis(110));
        let _ = core.render();
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert_eq!(
            events
                .lock()
                .unwrap()
                .iter()
                .map(|(granted, _)| *granted)
                .collect::<Vec<_>>(),
            [true, false]
        );
        assert!(!core.handle_event(IntegratorEvent::Invalidate(live_lease())));
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }

    /// A Provider whose whole listing is live: no section, no heading.
    struct WholeListingProvider {
        responses: Arc<Mutex<Vec<Vec<Item>>>>,
        calls: Arc<AtomicUsize>,
    }

    impl Provider for WholeListingProvider {
        fn search(
            &self,
            _: &str,
            _: &[manifold_vocab::ModifierId],
            _: &dyn SourceAccess,
        ) -> SearchResult {
            self.calls.fetch_add(1, Ordering::Relaxed);
            let mut responses = self.responses.lock().unwrap();
            let items = if responses.len() > 1 {
                responses.remove(0)
            } else {
                responses.first().cloned().unwrap_or_default()
            };
            SearchResult {
                items,
                reason: None,
            }
        }

        fn live_result_sets(&self) -> Vec<LiveResultSet> {
            vec![LiveResultSet {
                section: None,
                subscription: SubscriptionName("test.live".to_string()),
                ordering: LiveOrdering::Stable,
            }]
        }
    }

    fn whole_listing_core(responses: Vec<Vec<Item>>) -> (Core, Arc<AtomicUsize>, LeaseEvents) {
        let calls = Arc::new(AtomicUsize::new(0));
        let events = Arc::new(Mutex::new(Vec::new()));
        let core = Core::new(
            vec![Box::new(WholeListingProvider {
                responses: Arc::new(Mutex::new(responses)),
                calls: Arc::clone(&calls),
            })],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
        )
        .unwrap();
        (core, calls, events)
    }

    fn whole_listing_lease() -> Lease {
        Lease {
            element: LeaseElement::SelectionView,
            subscription: SubscriptionName("test.live".to_string()),
        }
    }

    #[test]
    fn a_whole_listing_is_leased_while_empty_and_wakes_when_something_arrives() {
        // §7.1: nothing has arrived at the first frame, which is exactly when a
        // section's lease would not exist for want of a card to hold it.
        let (mut core, calls, events) =
            whole_listing_core(vec![Vec::new(), vec![live_item("a"), live_item("b")]]);
        let first = core.set_buffer("");
        assert!(first.cards.is_empty());
        core.report_visibility(VisibilityReport::default());
        assert_eq!(
            events.lock().unwrap().as_slice(),
            [(true, whole_listing_lease())]
        );

        assert!(core.handle_event(IntegratorEvent::Invalidate(whole_listing_lease())));
        std::thread::sleep(Duration::from_millis(110));
        let shown = core.render();
        assert_eq!(calls.load(Ordering::Relaxed), 2);
        assert_eq!(
            shown
                .cards
                .iter()
                .map(|card| card.spec.primary.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );
        // No section was declared, so none is headed (§9.2).
        assert!(shown.sections.is_empty());
    }

    #[test]
    fn a_whole_listing_lease_is_released_when_the_listing_is_left() {
        let (mut core, _, events) = whole_listing_core(vec![vec![live_item("a")]]);
        let _ = core.set_buffer("");
        core.report_visibility(VisibilityReport::default());
        // Committing the item opens its Layer: the listing is no longer shown.
        core.handle_intent(Intent::ShowActions);
        let _ = core.render();
        core.report_visibility(VisibilityReport::default());
        assert_eq!(
            events
                .lock()
                .unwrap()
                .iter()
                .map(|(granted, _)| *granted)
                .collect::<Vec<_>>(),
            [true, false]
        );
        assert!(!core.handle_event(IntegratorEvent::Invalidate(whole_listing_lease())));
    }

    struct LivePanelProvider;
    impl Provider for LivePanelProvider {
        fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
            Some(self)
        }

        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult::default()
        }
    }

    impl Presents for LivePanelProvider {
        fn context_panel(&self, _container: Option<&Item>) -> Option<PanelSpec> {
            Some(PanelSpec {
                heading: PanelValue {
                    value: "Live panel".to_string(),
                    binding: None,
                },
                visual: None,
                fields: vec![PanelField {
                    label: "Value".to_string(),
                    value: PanelValue {
                        value: "static fallback".to_string(),
                        binding: Some(manifold_vocab::PanelBinding {
                            subscription: SubscriptionName("test.live".to_string()),
                            field: "value".to_string(),
                        }),
                    },
                    progress: None,
                }],
            })
        }
    }

    struct PanelThenNoneProvider;
    impl Provider for PanelThenNoneProvider {
        fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
            Some(self)
        }

        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult::default()
        }
    }

    impl Presents for PanelThenNoneProvider {
        fn context_panel(&self, container: Option<&Item>) -> Option<PanelSpec> {
            container.is_none().then(|| PanelSpec {
                heading: PanelValue {
                    value: "Live panel".to_string(),
                    binding: None,
                },
                visual: None,
                fields: vec![PanelField {
                    label: "Value".to_string(),
                    value: PanelValue {
                        value: "static fallback".to_string(),
                        binding: Some(manifold_vocab::PanelBinding {
                            subscription: SubscriptionName("test.live".to_string()),
                            field: "value".to_string(),
                        }),
                    },
                    progress: None,
                }],
            })
        }
    }

    struct PanelProvider {
        name: &'static str,
        container: bool,
    }

    impl Provider for PanelProvider {
        fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
            Some(self)
        }

        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult {
                items: vec![Item {
                    identity: ItemId::from_str(self.name),
                    kind: if self.container { "Directory" } else { "Item" }.to_string(),
                    facets: if self.container {
                        BTreeSet::from([Facet("container".to_string())])
                    } else {
                        BTreeSet::new()
                    },
                    attributes: BTreeMap::new(),
                    provenance: self.name.to_string(),
                    presentation_hints: PresentationHints {
                        found_in: None,
                        gauges: Default::default(),
                        glyph: String::new(),
                        primary: self.name.to_string(),
                        supporting: Vec::new(),
                        bound_slots: Vec::new(),
                        trailing: Vec::new(),
                        visual: None,
                    },
                }],
                reason: None,
            }
        }

        fn children(
            &self,
            container: &Item,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
        ) -> Option<SearchResult> {
            (container.provenance == self.name).then_some(SearchResult::default())
        }

        fn registrations(&self) -> manifold_vocab::Registrations {
            manifold_vocab::Registrations {
                scope: Some(manifold_vocab::ScopeName(self.name.to_string())),
                ..Default::default()
            }
        }
    }

    impl Presents for PanelProvider {
        fn context_panel(&self, container: Option<&Item>) -> Option<PanelSpec> {
            container
                .is_none_or(|container| container.provenance == self.name)
                .then(|| PanelSpec {
                    heading: PanelValue {
                        value: format!("{} panel", self.name),
                        binding: None,
                    },
                    visual: None,
                    fields: vec![PanelField {
                        label: "Value".to_string(),
                        value: PanelValue {
                            value: "static fallback".to_string(),
                            binding: Some(manifold_vocab::PanelBinding {
                                subscription: SubscriptionName("test.live".to_string()),
                                field: "value".to_string(),
                            }),
                        },
                        progress: None,
                    }],
                })
        }
    }

    struct DispositionAdapter;
    impl Adapter for DispositionAdapter {
        fn actions(&self, _subject: &[Item]) -> Vec<Action> {
            Vec::new()
        }

        fn invoke(
            &self,
            _action_id: &ActionId,
            _subject: &[Item],
            _argument: Option<manifold_vocab::Argument<'_>>,
        ) -> Vec<manifold_vocab::InvocationRequest> {
            vec![manifold_vocab::InvocationRequest {
                kind: RequestKind("test.disposition".to_string()),
                payload: Box::new(()),
            }]
        }
    }

    struct DispositionIntegrator(Result<Outcome, Unavailable>);
    impl Integrator for DispositionIntegrator {
        fn serves(&self) -> Vec<RequestKind> {
            vec![RequestKind("test.disposition".to_string())]
        }

        fn invoke(
            &self,
            _request: &manifold_vocab::InvocationRequest,
        ) -> Result<Outcome, Unavailable> {
            self.0.clone()
        }
    }

    fn disposition_action(disposition: Disposition) -> Action {
        Action {
            id: ActionId::from_str("test-disposition"),
            label: "Test".to_string(),
            glyph: "!".to_string(),
            performer: Performer::Integrator,
            disposition,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        }
    }

    fn core_for_disposition(result: Result<Outcome, Unavailable>) -> Core {
        Core::new(
            Vec::new(),
            vec![Box::new(DispositionAdapter)],
            vec![Box::new(DispositionIntegrator(result))],
        )
        .unwrap()
    }

    #[test]
    fn the_placeholder_follows_what_the_layer_is_answering_from() {
        let provider =
            |name, container| -> Box<dyn Provider> { Box::new(PanelProvider { name, container }) };
        let integrator = LeaseRecorder(Arc::new(Mutex::new(Vec::new())));
        let mut core = Core::new(
            vec![provider("files", true), provider("music", false)],
            Vec::new(),
            vec![Box::new(integrator)],
        )
        .unwrap();
        assert_eq!(
            core.render().entry.placeholder,
            Some("files, music   @ narrows")
        );

        core.interaction.layers.push_scope(
            Item {
                identity: ItemId::from_str("dir"),
                kind: "Directory".to_string(),
                facets: BTreeSet::new(),
                attributes: BTreeMap::new(),
                provenance: "files".to_string(),
                presentation_hints: PresentationHints {
                    primary: "Projects".to_string(),
                    ..PresentationHints::default()
                },
            },
            None,
            None,
        );
        assert_eq!(core.render().entry.placeholder, Some("Filter Projects"));
    }

    #[test]
    fn pointing_moves_the_cursor_only_to_a_presented_card() {
        let mut core = Core::new(
            vec![
                Box::new(PanelProvider {
                    name: "first",
                    container: false,
                }),
                Box::new(PanelProvider {
                    name: "second",
                    container: false,
                }),
            ],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::new(Mutex::new(Vec::new()))))],
        )
        .unwrap();
        let _ = core.set_buffer("x");
        let second = CardKey::Item(ItemId::from_str("second"));

        let _ = core.handle_intent(Intent::PointAt(second.clone()));
        assert_eq!(core.cursor().current(), Some(&second));

        let gone = CardKey::Item(ItemId::from_str("gone"));
        let _ = core.handle_intent(Intent::PointAt(gone));
        assert_eq!(core.cursor().current(), Some(&second));
    }

    #[test]
    fn a_card_names_its_domain_only_where_domains_are_mixed() {
        let provider = |name| -> Box<dyn Provider> {
            Box::new(PanelProvider {
                name,
                container: false,
            })
        };
        let trailing = |providers| {
            let integrator = LeaseRecorder(Arc::new(Mutex::new(Vec::new())));
            let mut core = Core::new(providers, Vec::new(), vec![Box::new(integrator)]).unwrap();
            let _ = core.set_buffer("x");
            core.presented_cards
                .iter()
                .map(|card| card.spec.markers.clone())
                .collect::<Vec<_>>()
        };

        assert_eq!(
            trailing(vec![provider("files"), provider("music")]),
            [["files"], ["music"]]
        );
        assert_eq!(trailing(vec![provider("files")]), [Vec::<String>::new()]);
    }

    #[test]
    fn dismiss_exits_after_both_success_and_unavailability() {
        for result in [Ok(Outcome::Succeeded), Err(Unavailable::NotRunning)] {
            let mut core = core_for_disposition(result.clone());
            assert_eq!(
                core.invoke_action(&disposition_action(Disposition::Dismiss), 0, &[], None),
                IntentOutcome::Exited
            );
            assert_eq!(core.last_outcome(), Some(&result));
        }
    }

    #[test]
    fn dismiss_on_success_retains_unavailability_but_exits_after_success() {
        let mut succeeded = core_for_disposition(Ok(Outcome::Succeeded));
        assert_eq!(
            succeeded.invoke_action(
                &disposition_action(Disposition::DismissOnSuccess),
                0,
                &[],
                None
            ),
            IntentOutcome::Exited
        );

        let mut failed = core_for_disposition(Err(Unavailable::NotRunning));
        assert_eq!(
            failed.invoke_action(
                &disposition_action(Disposition::DismissOnSuccess),
                0,
                &[],
                None
            ),
            IntentOutcome::Continue
        );
        assert_eq!(failed.last_outcome(), Some(&Err(Unavailable::NotRunning)));
    }

    #[test]
    fn stay_never_exits() {
        for result in [Ok(Outcome::Succeeded), Err(Unavailable::NotRunning)] {
            let mut core = core_for_disposition(result);
            assert_eq!(
                core.invoke_action(&disposition_action(Disposition::Stay), 0, &[], None),
                IntentOutcome::Continue
            );
        }
    }

    #[test]
    fn successful_dismiss_unwinds_invocation_scaffolding_before_exit() {
        let mut core = core_for_disposition(Ok(Outcome::Succeeded));
        core.interaction
            .layers
            .push_item_layer(Vec::new(), Vec::new());

        assert_eq!(
            core.invoke_action(&disposition_action(Disposition::Dismiss), 0, &[], None),
            IntentOutcome::Exited
        );
        assert_eq!(core.interaction.layers.depth(), 1);
    }

    #[test]
    fn visibility_leases_follow_the_viewport_without_rendering() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut core = Core::new(
            vec![Box::new(LiveCardProvider)],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
        )
        .unwrap();
        // Commit 3: see the comment on `a_bound_event_updates_every_matching_field_but_not_other_fields`.
        let _ = core.set_buffer("x");
        let presented = core.presented_cards.clone();

        // No report is no lease: headless and CLI remain static by construction.
        assert!(core.leases.is_empty());
        assert!(events.lock().unwrap().is_empty());

        let visible = VisibilityReport {
            cards: [CardKey::Item(ItemId::from_str("live"))]
                .into_iter()
                .collect(),
            context_panel: false,
        };
        core.report_visibility(visible.clone());
        assert_eq!(core.presented_cards, presented);
        assert!(!core.query_changed);

        core.report_visibility(VisibilityReport::default());
        core.report_visibility(visible);
        assert_eq!(
            events
                .lock()
                .unwrap()
                .iter()
                .map(|(granted, _)| *granted)
                .collect::<Vec<_>>(),
            [true, false, true]
        );
    }

    #[test]
    fn a_panel_lease_survives_a_layer_change_with_the_same_subscription() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut core = Core::new(
            vec![Box::new(LivePanelProvider)],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
        )
        .unwrap();
        core.render();
        core.report_visibility(VisibilityReport {
            cards: BTreeSet::new(),
            context_panel: true,
        });

        core.interaction.layers.push_scope(
            Item {
                identity: ItemId::from_str("next"),
                kind: "Scope".to_string(),
                facets: BTreeSet::new(),
                attributes: BTreeMap::new(),
                provenance: "test".to_string(),
                presentation_hints: PresentationHints::default(),
            },
            None,
            None,
        );
        core.render();
        core.report_visibility(VisibilityReport {
            cards: BTreeSet::new(),
            context_panel: true,
        });

        assert_eq!(
            events
                .lock()
                .unwrap()
                .iter()
                .map(|(granted, _)| *granted)
                .collect::<Vec<_>>(),
            [true]
        );
    }

    #[test]
    fn a_panel_lease_releases_when_the_next_layer_declares_no_panel() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut core = Core::new(
            vec![Box::new(PanelThenNoneProvider)],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
        )
        .unwrap();
        core.render();
        core.report_visibility(VisibilityReport {
            cards: BTreeSet::new(),
            context_panel: true,
        });
        core.interaction.layers.push_scope(
            Item {
                identity: ItemId::from_str("next"),
                kind: "Scope".to_string(),
                facets: BTreeSet::new(),
                attributes: BTreeMap::new(),
                provenance: "test".to_string(),
                presentation_hints: PresentationHints::default(),
            },
            None,
            None,
        );
        core.render();
        core.report_visibility(VisibilityReport {
            cards: BTreeSet::new(),
            context_panel: false,
        });

        assert_eq!(
            events
                .lock()
                .unwrap()
                .iter()
                .map(|(granted, _)| *granted)
                .collect::<Vec<_>>(),
            [true, false]
        );
    }

    #[test]
    fn a_single_provider_scope_shows_its_panel() {
        let mut core = Core::new(
            vec![Box::new(PanelProvider {
                name: "one",
                container: false,
            })],
            Vec::new(),
            Vec::new(),
        )
        .unwrap();

        assert_eq!(core.render().panel.unwrap().spec.heading.value, "one panel");
    }

    #[test]
    fn a_multi_provider_scope_shows_no_provider_panel_or_panel_lease() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let mut core = Core::new(
            vec![
                Box::new(PanelProvider {
                    name: "one",
                    container: false,
                }),
                Box::new(PanelProvider {
                    name: "two",
                    container: false,
                }),
            ],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::clone(&events)))],
        )
        .unwrap();

        // Commit 3: a non-empty query keeps this unscoped root fanning
        // out to both Providers; `PanelProvider::search` ignores its
        // `query` argument, so any non-empty text reaches the same fixed
        // cards.
        let presentation = core.set_buffer("x");
        assert!(presentation.panel.is_none());
        assert_eq!(presentation.cards.len(), 2, "both Providers contribute");
        core.report_visibility(VisibilityReport {
            cards: BTreeSet::new(),
            context_panel: true,
        });

        assert!(events.lock().unwrap().is_empty());
    }

    #[test]
    fn drilling_into_a_provider_container_restores_its_panel() {
        let mut core = Core::new(
            vec![
                Box::new(PanelProvider {
                    name: "one",
                    container: true,
                }),
                Box::new(PanelProvider {
                    name: "two",
                    container: false,
                }),
            ],
            vec![Box::new(manifold_adapter_container::ContainerAdapter)],
            Vec::new(),
        )
        .unwrap();

        // Commit 3: see the comment on `a_multi_provider_scope_shows_no_provider_panel_or_panel_lease`.
        assert!(core.set_buffer("x").panel.is_none());
        core.handle_intent(Intent::Activate);

        assert_eq!(core.render().panel.unwrap().spec.heading.value, "one panel");
    }

    #[test]
    fn a_scoped_provider_shows_its_panel_even_with_others_loaded() {
        let mut core = Core::new(
            vec![
                Box::new(PanelProvider {
                    name: "music",
                    container: false,
                }),
                Box::new(PanelProvider {
                    name: "files",
                    container: false,
                }),
            ],
            Vec::new(),
            Vec::new(),
        )
        .unwrap();

        core.set_buffer("@music");
        core.handle_intent(Intent::Complete);

        let presentation = core.render();
        assert_eq!(
            presentation.panel.unwrap().spec.heading.value,
            "music panel"
        );
        assert_eq!(
            presentation.cards.len(),
            1,
            "the active scope narrows search to music alone"
        );
    }

    #[test]
    fn drilling_into_a_container_under_an_active_scope_keeps_the_panel() {
        let mut core = Core::new(
            vec![
                Box::new(PanelProvider {
                    name: "one",
                    container: true,
                }),
                Box::new(PanelProvider {
                    name: "two",
                    container: false,
                }),
            ],
            vec![Box::new(manifold_adapter_container::ContainerAdapter)],
            Vec::new(),
        )
        .unwrap();

        core.set_buffer("@one");
        core.handle_intent(Intent::Complete);
        assert_eq!(core.render().panel.unwrap().spec.heading.value, "one panel");

        core.handle_intent(Intent::Activate);
        assert_eq!(core.render().panel.unwrap().spec.heading.value, "one panel");
    }

    #[test]
    fn confirmation_panel_contains_its_prompt_and_consequence() {
        let mut core = Core::new(vec![Box::new(SilentProvider)], Vec::new(), Vec::new()).unwrap();
        let action = Action {
            id: ActionId::from_str("delete"),
            label: "Delete".to_string(),
            glyph: "!".to_string(),
            performer: Performer::Integrator,
            disposition: Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: Some(ArgumentRequirement::Confirmation),
        };
        core.interaction.layers.push_confirmation(
            PendingArgument {
                action: action.clone(),
                adapter: 0,
                subject: Vec::new(),
                requirement: ArgumentRequirement::Confirmation,
            },
            confirmation_prompt(&action, &[]),
        );
        let panel = core
            .render()
            .panel
            .cloned()
            .expect("confirmation has a panel");
        assert_eq!(panel.spec.heading.value, "Delete 0 items?");
        assert_eq!(panel.spec.fields[0].label, "Consequence");
        assert_eq!(panel.spec.fields[0].value.value, "This cannot be undone.");
    }

    #[test]
    fn a_bound_event_updates_every_matching_field_but_not_other_fields() {
        let mut core = Core::new(
            vec![Box::new(LiveCardProvider)],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::new(Mutex::new(Vec::new()))))],
        )
        .unwrap();
        // Commit 3: an unscoped, empty-query root shows no cards, so a
        // non-empty query is what still fans out to this single Provider
        // here — `LiveCardProvider::search` ignores its `query` argument,
        // so any non-empty text reaches the same fixed card.
        let _ = core.set_buffer("x");
        let lease = Lease {
            element: LeaseElement::Card(CardKey::Item(ItemId::from_str("live"))),
            subscription: SubscriptionName("test.live".to_string()),
        };
        core.report_visibility(VisibilityReport {
            cards: [CardKey::Item(ItemId::from_str("live"))]
                .into_iter()
                .collect(),
            context_panel: false,
        });

        assert!(core.bind_value(BindValue {
            lease,
            field: "value".to_string(),
            value: Ok("updated".to_string()),
        }));
        let presentation = core.render();
        assert_eq!(presentation.cards[0].spec.primary, "updated");
        assert_eq!(presentation.cards[0].spec.supporting[0], "updated");
        assert_eq!(presentation.cards[0].spec.supporting[1], "other fallback");
    }

    #[test]
    fn an_event_for_a_released_lease_is_dropped_silently() {
        let mut core = Core::new(
            vec![Box::new(LiveCardProvider)],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::new(Mutex::new(Vec::new()))))],
        )
        .unwrap();
        // Commit 3: see the comment on the previous test.
        let _ = core.set_buffer("x");
        let lease = Lease {
            element: LeaseElement::Card(CardKey::Item(ItemId::from_str("live"))),
            subscription: SubscriptionName("test.live".to_string()),
        };
        core.report_visibility(VisibilityReport {
            cards: [CardKey::Item(ItemId::from_str("live"))]
                .into_iter()
                .collect(),
            context_panel: false,
        });
        core.report_visibility(VisibilityReport::default());

        assert!(!core.bind_value(BindValue {
            lease,
            field: "value".to_string(),
            value: Ok("late".to_string()),
        }));
        assert_eq!(core.render().cards[0].spec.primary, "static fallback");
    }

    #[test]
    fn no_visibility_report_means_cli_cannot_receive_a_bound_value() {
        let mut core = Core::new(
            vec![Box::new(LiveCardProvider)],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::new(Mutex::new(Vec::new()))))],
        )
        .unwrap();
        core.render();

        assert!(!core.bind_value(BindValue {
            lease: Lease {
                element: LeaseElement::Card(CardKey::Item(ItemId::from_str("live"))),
                subscription: SubscriptionName("test.live".to_string()),
            },
            field: "value".to_string(),
            value: Ok("not delivered".to_string()),
        }));
    }

    #[test]
    fn unavailable_bound_value_keeps_the_static_fallback_and_reason() {
        let mut core = Core::new(
            vec![Box::new(LiveCardProvider)],
            Vec::new(),
            vec![Box::new(LeaseRecorder(Arc::new(Mutex::new(Vec::new()))))],
        )
        .unwrap();
        // Commit 3: see the comment on `a_bound_event_updates_every_matching_field_but_not_other_fields`.
        let _ = core.set_buffer("x");
        let lease = Lease {
            element: LeaseElement::Card(CardKey::Item(ItemId::from_str("live"))),
            subscription: SubscriptionName("test.live".to_string()),
        };
        core.report_visibility(VisibilityReport {
            cards: [CardKey::Item(ItemId::from_str("live"))]
                .into_iter()
                .collect(),
            context_panel: false,
        });
        core.bind_value(BindValue {
            lease,
            field: "value".to_string(),
            value: Err(Unavailable::NotRunning),
        });

        let presentation = core.render();
        assert_eq!(presentation.cards[0].spec.primary, "static fallback");
        assert_eq!(
            presentation.cards[0]
                .spec
                .bound_unavailable
                .get(&CardSlot::Primary),
            Some(&Unavailable::NotRunning)
        );
    }

    struct RelationSubjectProvider;
    impl Provider for RelationSubjectProvider {
        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult {
                items: vec![Item {
                    identity: ItemId::from_str("subject"),
                    kind: "File".to_string(),
                    facets: BTreeSet::new(),
                    attributes: BTreeMap::new(),
                    provenance: "subject".to_string(),
                    presentation_hints: PresentationHints {
                        found_in: None,
                        gauges: Default::default(),
                        glyph: "f".to_string(),
                        primary: "subject".to_string(),
                        supporting: Vec::new(),
                        bound_slots: Vec::new(),
                        trailing: Vec::new(),
                        visual: None,
                    },
                }],
                reason: None,
            }
        }
    }

    struct EmptyRelationProvider(Arc<AtomicUsize>);
    impl Provider for EmptyRelationProvider {
        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult::default()
        }

        fn registrations(&self) -> manifold_vocab::Registrations {
            manifold_vocab::Registrations {
                relation_names: vec![RelationName::new("empty")],
                ..Default::default()
            }
        }

        fn relations(&self, _item: &Item) -> Vec<RelationOffer> {
            vec![RelationOffer {
                name: RelationName::new("empty"),
                label: "Empty".to_string(),
            }]
        }

        fn resolve_relation(
            &self,
            _item: &Item,
            _relation: &RelationName,
            _source: &dyn SourceAccess,
        ) -> Option<Vec<Item>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Some(Vec::new())
        }
    }

    #[test]
    fn an_empty_relation_is_resolved_once_then_cached() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut core = Core::new(
            vec![
                Box::new(RelationSubjectProvider),
                Box::new(EmptyRelationProvider(Arc::clone(&calls))),
            ],
            vec![Box::new(SilentAdapter)],
            Vec::new(),
        )
        .unwrap();

        // Commit 3: a non-empty query keeps this unscoped root fanning
        // out; `RelationSubjectProvider::search` ignores its `query`
        // argument, so any non-empty text reaches the same fixed card.
        let first = core.set_buffer("x");
        assert!(first.cards[0].spec.markers.is_empty());
        let _ = core.render();

        assert_eq!(calls.load(Ordering::Relaxed), 0);
        core.handle_intent(Intent::ShowActions);
        let _ = core.render();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    struct LazyAttributeProvider(Arc<AtomicUsize>);
    impl Provider for LazyAttributeProvider {
        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult {
                items: (0..1_000)
                    .map(|index| Item {
                        identity: ItemId::from_str(&format!("lazy-{index}")),
                        kind: "File".to_string(),
                        facets: BTreeSet::new(),
                        attributes: BTreeMap::new(),
                        provenance: "lazy".to_string(),
                        presentation_hints: PresentationHints {
                            found_in: None,
                            gauges: Default::default(),
                            glyph: "f".to_string(),
                            primary: format!("lazy-{index}"),
                            supporting: Vec::new(),
                            bound_slots: Vec::new(),
                            trailing: Vec::new(),
                            visual: None,
                        },
                    })
                    .collect(),
                reason: None,
            }
        }

        fn registrations(&self) -> manifold_vocab::Registrations {
            manifold_vocab::Registrations {
                attribute_names: vec![(AttributeName::new("dimensions"), AttributeShape::Text)],
                lazy_attribute_names: vec![AttributeName::new("dimensions")],
                ..Default::default()
            }
        }

        fn resolve_attributes(
            &self,
            _item: &Item,
            _names: &[AttributeName],
            _source: &dyn SourceAccess,
        ) -> BTreeMap<AttributeName, Attribute> {
            self.0.fetch_add(1, Ordering::Relaxed);
            BTreeMap::new()
        }
    }

    #[test]
    fn lazy_attributes_resolve_only_visible_cards_and_cache_nothing() {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut core = Core::new(
            vec![Box::new(LazyAttributeProvider(Arc::clone(&calls)))],
            Vec::new(),
            Vec::new(),
        )
        .unwrap();

        let card_count = core.set_buffer("lazy").cards.len();
        assert_eq!(card_count, RESULT_BUDGET);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            0,
            "constructing 1,000 cards must not resolve attributes"
        );
        core.report_visibility(VisibilityReport {
            cards: [CardKey::Item(ItemId::from_str("lazy-0"))]
                .into_iter()
                .collect(),
            context_panel: false,
        });
        let _ = core.render();
        let _ = core.render();
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "a missing lazy value is resolved once"
        );
    }

    struct ResolvedRelationProvider;
    impl Provider for ResolvedRelationProvider {
        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult::default()
        }

        fn registrations(&self) -> manifold_vocab::Registrations {
            manifold_vocab::Registrations {
                relation_names: vec![RelationName::new("related")],
                ..Default::default()
            }
        }

        fn relations(&self, _item: &Item) -> Vec<RelationOffer> {
            vec![RelationOffer {
                name: RelationName::new("related"),
                label: "Related".to_string(),
            }]
        }

        fn resolve_relation(
            &self,
            _item: &Item,
            _relation: &RelationName,
            _source: &dyn SourceAccess,
        ) -> Option<Vec<Item>> {
            Some(vec![Item {
                identity: ItemId::from_str("related"),
                kind: "Repository".to_string(),
                facets: BTreeSet::new(),
                attributes: BTreeMap::new(),
                provenance: "relation".to_string(),
                presentation_hints: PresentationHints {
                    found_in: None,
                    gauges: Default::default(),
                    glyph: "r".to_string(),
                    primary: "related".to_string(),
                    supporting: Vec::new(),
                    bound_slots: Vec::new(),
                    trailing: Vec::new(),
                    visual: None,
                },
            }])
        }
    }

    #[test]
    fn resolved_relations_mark_scope_cards_and_join_action_layer_narrowing() {
        let mut core = Core::new(
            vec![
                Box::new(RelationSubjectProvider),
                Box::new(ResolvedRelationProvider),
            ],
            vec![Box::new(SilentAdapter)],
            Vec::new(),
        )
        .unwrap();

        // Commit 3: see the comment on `an_empty_relation_is_resolved_once_then_cached`.
        let scope = core.set_buffer("x");
        assert!(scope.cards[0].spec.markers.is_empty());
        core.handle_intent(Intent::ShowActions);
        let action = core.render();
        assert!(
            action
                .cards
                .iter()
                .any(|card| card.spec.primary == "related")
        );
        let narrowed = core.set_buffer("related");
        assert_eq!(narrowed.cards.len(), 1);
        assert_eq!(narrowed.cards[0].spec.primary, "related");
    }

    #[test]
    #[ignore = "records cold and warm relation presentation over ten visible files"]
    fn measure_relation_presentation_over_ten_visible_files() {
        let root =
            std::env::temp_dir().join(format!("manifold-relation-measure-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        for index in 0..10 {
            std::fs::write(
                root.join(format!("visible-{index}.txt")),
                b"relation measurement",
            )
            .unwrap();
        }
        let provider = manifold_provider_files::FilesProvider::from_dir(&root).unwrap();
        let mut core = Core::new(
            vec![Box::new(provider)],
            vec![Box::new(SilentAdapter)],
            vec![Box::new(
                manifold_integrator_filesystem::FilesystemIntegrator::default(),
            )],
        )
        .unwrap();

        let cold_started = Instant::now();
        let cold = core.render();
        let cold_elapsed = cold_started.elapsed();
        assert_eq!(cold.cards.len(), 10);
        let warm_started = Instant::now();
        let warm = core.render();
        let warm_elapsed = warm_started.elapsed();
        assert_eq!(warm.cards.len(), 10);
        eprintln!(
            "relation presentation: cold={}us warm={}us",
            cold_elapsed.as_micros(),
            warm_elapsed.as_micros()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    struct ContainerProvider;
    impl Provider for ContainerProvider {
        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult::default()
        }

        fn registrations(&self) -> manifold_vocab::Registrations {
            manifold_vocab::Registrations {
                facets: vec![(Facet("container".into()), FacetContract::None)],
                attribute_names: Vec::new(),
                lazy_attribute_names: Vec::new(),
                relation_names: Vec::new(),
                scope: None,
                ..manifold_vocab::Registrations::default()
            }
        }
    }

    struct PathProvider;
    impl Provider for PathProvider {
        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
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
                lazy_attribute_names: Vec::new(),
                relation_names: Vec::new(),
                scope: None,
                ..manifold_vocab::Registrations::default()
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
                lazy_attribute_names: Vec::new(),
                relation_names: Vec::new(),
                scope: None,
                ..manifold_vocab::Registrations::default()
            }
        }
    }

    struct ExistingPathIntegrator;
    impl Integrator for ExistingPathIntegrator {
        fn serves(&self) -> Vec<RequestKind> {
            Vec::new()
        }

        fn invoke(
            &self,
            _request: &manifold_vocab::InvocationRequest,
        ) -> Result<Outcome, Unavailable> {
            Err(Unavailable::NotApplicable)
        }

        fn probes(&self) -> Vec<RequestKind> {
            vec![RequestKind("paths-exist".into())]
        }

        fn probe(&self, _request: &PremiseRequest) -> Result<bool, Unavailable> {
            Ok(true)
        }
    }

    #[test]
    fn roles_that_register_nothing_leave_the_registry_empty() {
        let core = Core::new(
            vec![Box::new(SilentProvider)],
            vec![Box::new(SilentAdapter)],
            Vec::new(),
        )
        .expect("construction with no registrations must succeed");
        assert!(
            core.registry
                .lookup_facet(&Facet("container".into()))
                .is_err()
        );
    }

    #[test]
    fn integrator_request_kinds_are_registered_during_construction() {
        let core = Core::new(vec![], vec![], vec![Box::new(ExistingPathIntegrator)])
            .expect("a declared request kind must register during construction");

        assert_eq!(
            core.registry
                .lookup_request_kind(&RequestKind("paths-exist".into())),
            Ok(())
        );
    }

    #[test]
    fn sourcing_an_unregistered_request_kind_reports_unavailability() {
        let core =
            Core::new(vec![], vec![], Vec::new()).expect("construction without roles must succeed");

        let result = SourceRouter {
            integrators: Arc::clone(&core.integrators),
        }
        .source(&SourceRequest {
            kind: RequestKind("unregistered-source".into()),
            payload: Box::new(()),
        });

        assert!(matches!(result, Err(Unavailable::NotApplicable)));
    }

    #[test]
    fn one_role_registering_a_facet_makes_it_look_up() {
        let core = Core::new(vec![Box::new(ContainerProvider)], vec![], Vec::new())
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
            Vec::new(),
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
            Vec::new(),
        );
        match result {
            Err(RegistryError::ConflictingFacet { facet, .. }) => {
                assert_eq!(facet, Facet("path".into()));
            }
            Err(other) => panic!("expected a conflicting facet error, got {other:?}"),
            Ok(_) => panic!("expected a conflicting facet error, got Ok"),
        }
    }

    struct ScopeProvider(&'static str);
    impl Provider for ScopeProvider {
        fn search(
            &self,
            _query: &str,
            _modifiers: &[manifold_vocab::ModifierId],
            _source: &dyn SourceAccess,
        ) -> SearchResult {
            SearchResult::default()
        }

        fn registrations(&self) -> manifold_vocab::Registrations {
            manifold_vocab::Registrations {
                scope: Some(manifold_vocab::ScopeName(self.0.to_string())),
                ..Default::default()
            }
        }
    }

    #[test]
    fn duplicate_provider_scope_names_fail_at_load() {
        let result = Core::new(
            vec![
                Box::new(ScopeProvider("same")),
                Box::new(ScopeProvider("same")),
            ],
            Vec::new(),
            Vec::new(),
        );

        assert!(matches!(
            result,
            Err(RegistryError::ConflictingScopeName { .. })
        ));
    }

    fn item_with_hints(glyph: &str, primary: &str) -> Item {
        Item {
            identity: manifold_vocab::ItemId::from_str(primary),
            kind: "Line".to_string(),
            facets: Default::default(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints {
                found_in: None,
                gauges: Default::default(),
                glyph: glyph.to_string(),
                primary: primary.to_string(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                trailing: Vec::new(),
                visual: None,
            },
        }
    }

    #[test]
    fn item_card_spec_carries_provider_formatted_supporting_lines_unchanged() {
        let mut item = item_with_hints("f", "image.png");
        item.presentation_hints.supporting = vec!["Dimensions: 2 x 3 px".to_string()];

        assert_eq!(
            card_spec(&item, Vec::new()).supporting,
            ["Dimensions: 2 x 3 px".to_string()]
        );
    }

    #[test]
    fn tab_on_a_modifier_candidate_commits_it_and_pushes_a_fresh_scope() {
        let directory =
            std::env::temp_dir().join(format!("manifold-modifier-tab-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
        let mut core = Core::new(vec![Box::new(provider)], Vec::new(), Vec::new()).unwrap();

        core.set_buffer("#");
        core.handle_intent(Intent::Complete);

        assert_eq!(core.top_layer().tail().buffer(), "");
        assert_eq!(core.committed_tokens().len(), 1);
        assert_eq!(core.interaction.layers.depth(), 2);

        // Back returns what was typed, not what Tab completed it to.
        core.handle_intent(Intent::Back);
        assert_eq!(core.entry().buffer(), "#");

        core.set_buffer("#hid");
        core.handle_intent(Intent::Complete);
        assert_eq!(core.top_layer().tail().buffer(), "");
        assert_eq!(core.committed_tokens().len(), 1);
        assert_eq!(core.interaction.layers.depth(), 2);

        core.handle_intent(Intent::DeleteBackward);
        assert_eq!(core.entry().buffer(), "#hid");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn tab_on_a_scope_candidate_uses_the_modifier_scope_push() {
        let directory =
            std::env::temp_dir().join(format!("manifold-scope-tab-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
        let mut core = Core::new(vec![Box::new(provider)], Vec::new(), Vec::new()).unwrap();

        core.set_buffer("@files");
        core.handle_intent(Intent::Complete);

        assert_eq!(core.interaction.layers.depth(), 2);
        assert!(matches!(
            core.top_layer().kind(),
            LayerKind::Scope {
                container: None,
                ..
            }
        ));
        assert!(matches!(
            core.committed_tokens().as_slice(),
            [CommittedToken {
                kind: CommittedTokenKind::Scope,
                ..
            }]
        ));

        core.handle_intent(Intent::Back);
        assert_eq!(core.entry().buffer(), "@files");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn activating_a_modifier_card_commits_it_through_the_modifier_scope_push() {
        let directory =
            std::env::temp_dir().join(format!("manifold-modifier-activate-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
        let mut core = Core::new(vec![Box::new(provider)], Vec::new(), Vec::new()).unwrap();

        let _ = core.set_buffer("#hidden");
        assert_eq!(
            core.handle_intent(Intent::Activate),
            IntentOutcome::Continue
        );

        assert_eq!(core.interaction.layers.depth(), 2);
        assert!(matches!(
            core.committed_tokens().as_slice(),
            [CommittedToken {
                kind: CommittedTokenKind::Modifier,
                ..
            }]
        ));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn activating_a_colon_control_already_uses_its_declared_effect() {
        let mut core = Core::new(Vec::new(), Vec::new(), Vec::new()).unwrap();

        let _ = core.set_buffer(":quit");

        assert_eq!(core.handle_intent(Intent::Activate), IntentOutcome::Exited);
    }

    #[test]
    fn tab_on_a_fully_typed_item_commits_the_cursor() {
        let directory =
            std::env::temp_dir().join(format!("manifold-item-tab-{}", std::process::id()));
        let documents = directory.join("Documents");
        std::fs::create_dir_all(&documents).unwrap();
        let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
        let mut core = Core::new(
            vec![Box::new(provider)],
            vec![Box::new(manifold_adapter_container::ContainerAdapter)],
            vec![Box::new(
                manifold_integrator_filesystem::FilesystemIntegrator::default(),
            )],
        )
        .unwrap();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        loop {
            let presentation = core.set_buffer("Documents");
            if presentation
                .cards
                .iter()
                .any(|card| card.spec.primary == "Documents")
                || std::time::Instant::now() >= deadline
            {
                break;
            }
            let _ = core.set_buffer("Document");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        core.handle_intent(Intent::Complete);

        assert_eq!(core.interaction.layers.depth(), 2);
        assert_eq!(core.committed_tokens().len(), 1);
        assert_eq!(core.top_layer().tail().buffer(), "");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn completion_replaces_only_the_token_under_the_cursor() {
        assert_eq!(completion_token_range("#hidden doc", 11), 8..11);
        assert_eq!(completion_token_range("#hidden #dir doc", 16), 13..16);
    }

    #[test]
    fn typed_modifiers_apply_only_after_the_cursor_leaves_their_token() {
        let directory =
            std::env::temp_dir().join(format!("manifold-modifier-closure-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
        let mut core = Core::new(vec![Box::new(provider)], Vec::new(), Vec::new()).unwrap();

        core.set_buffer("#hidden");
        assert!(core.modifier_request("#hidden").1.is_empty());

        core.set_buffer("#hidden ");
        assert_eq!(core.modifier_request("#hidden ").1.len(), 1);

        core.set_buffer("#hidden #dir ");
        assert_eq!(core.modifier_request("#hidden #dir ").1.len(), 2);
        let _ = std::fs::remove_dir_all(directory);
    }

    fn stub_modifier_candidates(partial: &str) -> Vec<manifold_provider::SigilCandidate> {
        [("stub:shared", "#hidden"), ("stub:only", "#stub")]
            .into_iter()
            .filter(|(_, label)| label[1..].starts_with(partial))
            .map(|(id, label)| {
                manifold_provider::SigilCandidate::Modifier(manifold_vocab::Modifier::new(
                    manifold_vocab::ModifierId::from_str(id),
                    label,
                    "?",
                ))
            })
            .collect()
    }

    #[test]
    fn modifier_sigil_collects_candidates_from_provider_and_core_authorities() {
        let directory = std::env::temp_dir().join(format!(
            "manifold-modifier-authorities-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let provider = manifold_provider_files::FilesProvider::from_dir(&directory).unwrap();
        let mut core = Core::new(vec![Box::new(provider)], Vec::new(), Vec::new()).unwrap();
        core.sigils = vec![sigil::Sigil::new(
            '#',
            vec![
                sigil::SigilAuthority::Providers,
                sigil::SigilAuthority::Core(stub_modifier_candidates),
            ],
        )];

        let presentation = core.set_buffer("#");
        let labels: Vec<_> = presentation
            .cards
            .iter()
            .map(|card| card.spec.primary.as_str())
            .collect();

        assert!(labels.contains(&"#stub"));
        assert_eq!(
            labels.iter().filter(|label| **label == "#hidden").count(),
            2,
            "same-name proposals remain distinct candidates until co-authorship has a rule"
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn card_spec_carries_the_items_glyph_and_primary() {
        let item = item_with_hints(">", "hello world");
        let spec = card_spec(&item, Vec::new());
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
            vec![Box::new(ExistingPathIntegrator)],
        )
        .expect("the file and container capabilities must register without conflict")
    }

    fn item_with_facets(facets: &[&str]) -> Item {
        let mut item = Item {
            identity: manifold_vocab::ItemId::from_str("test"),
            kind: "Item".to_string(),
            facets: facets.iter().map(|f| Facet(f.to_string())).collect(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: manifold_vocab::PresentationHints::default(),
        };
        if facets.contains(&"path") {
            item.attributes.insert(
                AttributeName::new("path"),
                manifold_vocab::Attribute::Path(std::path::PathBuf::from("/test")),
            );
        }
        item
    }

    #[test]
    fn a_file_item_receives_bids_from_the_file_capability_only() {
        let mut core = core_with_both_capabilities();
        let file_item = item_with_facets(&["path"]);

        let actions = core.actions_for(std::slice::from_ref(&file_item));
        let ids: Vec<_> = actions.iter().map(|action| action.id.clone()).collect();

        assert_eq!(
            ids,
            [ActionId::from_str("copy"), ActionId::from_str("delete")]
        );
    }

    #[test]
    fn a_directory_item_receives_bids_from_both_capabilities() {
        let mut core = core_with_both_capabilities();
        let dir_item = item_with_facets(&["path", "container"]);

        let actions = core.actions_for(std::slice::from_ref(&dir_item));
        let mut ids: Vec<_> = actions.iter().map(|action| action.id.clone()).collect();
        ids.sort();

        // Copy and Delete require a path, Open only a container, and a
        // terminal both.
        assert_eq!(
            ids,
            [
                ActionId::from_str("copy"),
                ActionId::from_str("delete"),
                ActionId::from_str("open"),
                ActionId::from_str("open-terminal")
            ]
        );
    }

    #[test]
    fn actions_requiring_a_path_are_not_offered_by_the_container_capability() {
        let mut core = core_with_both_capabilities();
        let dir_item = item_with_facets(&["path", "container"]);

        let actions = core.actions_for(std::slice::from_ref(&dir_item));
        let copy_bids: Vec<_> = actions
            .iter()
            .filter(|action| action.id == ActionId::from_str("copy"))
            .collect();

        assert_eq!(
            copy_bids.len(),
            1,
            "expected Copy only from the path capability, got {copy_bids:?}"
        );
    }

    #[test]
    fn an_item_with_no_matching_facets_receives_no_bids_without_erroring() {
        let mut core = core_with_both_capabilities();
        let bare_item = item_with_facets(&[]);

        let actions = core.actions_for(std::slice::from_ref(&bare_item));

        assert!(actions.is_empty());
    }

    // --- §4.4: the Subject is a set, and bidding over it is facet
    // intersection --------------------------------------------------------

    #[test]
    fn two_files_selected_are_offered_path_based_actions() {
        let mut core = core_with_both_capabilities();
        let files = vec![item_with_facets(&["path"]), item_with_facets(&["path"])];

        let actions = core.actions_for(&files);
        let mut ids: Vec<_> = actions.iter().map(|action| action.id.clone()).collect();
        ids.sort();

        assert_eq!(
            ids,
            [ActionId::from_str("copy"), ActionId::from_str("delete")]
        );
    }

    #[test]
    fn a_file_and_a_directory_selected_lose_container_but_keep_path() {
        let mut core = core_with_both_capabilities();
        // A plain file (`path` only) and a directory (`path` and
        // `container`): the intersection is `path` alone, so `open` —
        // `container`'s action — must not appear, while `copy`/`delete`,
        // which only need `path`, still do (§4.4: "a file and a directory
        // together lose `container` from the intersection, so entering is
        // not offered").
        let subject = vec![
            item_with_facets(&["path"]),
            item_with_facets(&["path", "container"]),
        ];

        let actions = core.actions_for(&subject);
        let mut ids: Vec<_> = actions.iter().map(|action| action.id.clone()).collect();
        ids.sort();

        assert_eq!(
            ids,
            [ActionId::from_str("copy"), ActionId::from_str("delete")]
        );
        assert!(
            !ids.contains(&ActionId::from_str("open")),
            "no single container is common to a file and a directory, so entering must not be offered"
        );
    }

    #[test]
    fn a_subject_of_one_bids_identically_to_a_bare_item_call() {
        // §4.4: "nothing branches on the Subject's size." A subject built
        // as a one-element `Vec` must produce exactly what the existing
        // single-item tests already expect — no special case, no
        // different path.
        let mut core = core_with_both_capabilities();
        let file_item = item_with_facets(&["path"]);

        let actions = core.actions_for(&[file_item]);
        let ids: Vec<_> = actions.iter().map(|action| action.id.clone()).collect();

        assert_eq!(
            ids,
            [ActionId::from_str("copy"), ActionId::from_str("delete")]
        );
    }

    #[test]
    fn two_items_with_no_facets_in_common_offer_nothing_and_this_is_not_an_error() {
        let mut core = core_with_both_capabilities();
        // One item carries `path`, the other only `container` — no facet
        // is common to both, so the intersection is empty and neither
        // capability may bid (§4.4, §4.5).
        let subject = vec![
            item_with_facets(&["path"]),
            item_with_facets(&["container"]),
        ];

        let actions = core.actions_for(&subject);

        assert!(actions.is_empty());
    }

    #[test]
    fn confirmation_controls_declare_preferred_cancel_and_destructive_confirm() {
        let mut core = core_with_both_capabilities();
        core.interaction.layers.push_confirmation(
            PendingArgument {
                action: Action {
                    id: ActionId::from_str("test"),
                    label: "Test".to_string(),
                    glyph: "!".to_string(),
                    performer: Performer::Integrator,
                    disposition: Disposition::Stay,
                    exposure: Exposure::ActionLayer,
                    premises: Vec::new(),
                    unavailable: None,
                    argument: Some(ArgumentRequirement::Confirmation),
                },
                adapter: 0,
                subject: Vec::new(),
                requirement: ArgumentRequirement::Confirmation,
            },
            "Test confirmation.".to_string(),
        );

        let controls = core.controls();
        assert_eq!(controls.len(), 2);
        assert_eq!(controls[0].label, "Cancel");
        assert!(controls[0].default_cursor_eligible);
        assert_eq!(controls[0].emphasis, ControlEmphasis::Normal);
        assert_eq!(controls[1].label, "Confirm");
        assert!(!controls[1].default_cursor_eligible);
        assert_eq!(controls[1].emphasis, ControlEmphasis::Destructive);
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
            Vec::new(),
        );

        assert!(
            result.is_ok(),
            "expected the files Provider and both capabilities to register without conflict, got {:?}",
            result.err()
        );
    }
}

#[cfg(test)]
mod gauge_binding_tests {
    use super::*;
    use manifold_vocab::{Gauges, Meter, Series, Status, StatusLevel, VisualProminence};

    fn spec() -> CardSpec {
        let hints = PresentationHints {
            glyph: "c".into(),
            primary: "CPU".into(),
            trailing: vec!["–".into()],
            gauges: Gauges {
                meter: Some(Meter {
                    permille: 0,
                    text: 0,
                }),
                series: Some(Series {
                    samples: Vec::new(),
                    prominence: VisualProminence::Prominent,
                    text: 0,
                }),
                status: Some(Status {
                    level: StatusLevel::Inactive,
                    text: 0,
                }),
            },
            ..PresentationHints::default()
        };
        card_spec_from_hints(&hints, Vec::new())
    }

    #[test]
    fn bound_values_move_a_cards_gauges() {
        let mut spec = spec();
        set_slot_value(&mut spec, &CardSlot::Meter, "370");
        set_slot_value(&mut spec, &CardSlot::Series, "100,400,370");
        set_slot_value(&mut spec, &CardSlot::Status, "warning");
        assert_eq!(spec.gauges.meter.as_ref().unwrap().permille, 370);
        assert_eq!(
            spec.gauges.series.as_ref().unwrap().samples,
            [100, 400, 370]
        );
        assert_eq!(
            spec.gauges.status.as_ref().unwrap().level,
            StatusLevel::Warning
        );
    }

    #[test]
    fn a_value_not_in_its_form_leaves_the_gauge_as_it_was() {
        let mut spec = spec();
        set_slot_value(&mut spec, &CardSlot::Meter, "370");
        set_slot_value(&mut spec, &CardSlot::Meter, "0.5");
        set_slot_value(&mut spec, &CardSlot::Series, "1,x");
        set_slot_value(&mut spec, &CardSlot::Status, "fine");
        assert_eq!(spec.gauges.meter.as_ref().unwrap().permille, 370);
        assert!(spec.gauges.series.as_ref().unwrap().samples.is_empty());
        assert_eq!(
            spec.gauges.status.as_ref().unwrap().level,
            StatusLevel::Inactive
        );
    }

    #[test]
    fn a_gauge_whose_text_marker_is_missing_never_reaches_the_card() {
        let hints = PresentationHints {
            primary: "x".into(),
            gauges: Gauges {
                meter: Some(Meter {
                    permille: 1,
                    text: 0,
                }),
                ..Gauges::default()
            },
            ..PresentationHints::default()
        };
        assert!(
            card_spec_from_hints(&hints, Vec::new())
                .gauges
                .meter
                .is_none()
        );
    }
}
