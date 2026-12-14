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
mod completion;
mod controls;
mod intents;
mod interaction;
mod invocation;
mod items;
mod layer;
mod live;
mod render;
mod saved;
mod search;
mod session;
mod sigil;
mod usage;
pub use bindings::Bindings;
pub use interaction::{Cursor, Entry, Intent, Interaction, PendingCompletion, Selection, subject};
pub use layer::{Layer, LayerKind, LayerStack, PendingArgument, PopOutcome};
pub use manifold_vocab::{Key, KeyCode, Modifiers, NamedKey};
pub use saved::{SavedProblem, SavedReason, SavedSearch};

pub struct Core {
    /// What the user has pinned, shared by every session of the daemon (§9.1).
    pins: manifold_vocab::PinBook,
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
    /// The keys the configuration gives actions, or takes from them (§14).
    key_overrides: BTreeMap<ActionId, Option<Key>>,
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
    search_unavailable: BTreeMap<usize, (Option<SectionId>, Unavailable)>,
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
    /// Which Providers list what the others say is standing.
    lists_standing: Vec<bool>,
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
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

        let lists_standing = providers
            .iter()
            .map(|provider| provider.registrations().lists_standing)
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
            pins: manifold_vocab::PinBook::default(),
            presented_placeholder: None,
            presented_tokens: Vec::new(),
            floor: 1,
            pinned: 0,
            constructed_at,
            interaction: Interaction::new(),
            bindings: Bindings::new(),
            key_overrides: BTreeMap::new(),
            last_outcome: None,
            masked_tail: String::new(),
            invocation_unavailable: BTreeMap::new(),
            invocation_subject_unavailable: BTreeMap::new(),
            search_unavailable: BTreeMap::new(),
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
            lists_standing,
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
            Ok(
                Outcome::Succeeded | Outcome::ShownIn(_) | Outcome::Copy(_) | Outcome::OpenUrl(_),
            ) => {}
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
    window: Option<String>,
    arrangement: Option<manifold_vocab::Arrangement>,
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
            // A window to show is a picture that is still to come.
            (None, _) if window.is_some() || arrangement.is_some() => VisualProminence::Prominent,
            (None, Some(lead)) => lead,
            (None, None) => VisualProminence::Accessory,
        },
        image: value(&picture.map_or_else(String::new, |path| path.to_string_lossy().into_owned())),
        window,
        arrangement,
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
mod tests;

#[cfg(test)]
mod gauge_binding_tests;
