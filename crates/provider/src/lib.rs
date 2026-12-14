//! The Provider role (§4, §7). Finds and describes items.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, SystemTime},
};

pub mod score;

use manifold_vocab::{
    Attachment, Attribute, AttributeName, CommittedToken, Control, Detail, Item, LiveResultSet,
    Modifier, PanelSpec, PresentationHints, Registrations, RelationName, RelationOffer, ScopeName,
    Section, SectionId, Sighting, SourceRequest, SourceResponse, SubscriptionName, Unavailable,
};

/// How long before `now` a moment was, as a card says it: "3 days ago".
pub fn age(seconds_since_epoch: i64, now: SystemTime) -> Option<String> {
    let modified = std::time::UNIX_EPOCH.checked_add(Duration::from_secs(
        u64::try_from(seconds_since_epoch).ok()?,
    ))?;
    Some(match now.duration_since(modified) {
        Ok(age) if age.as_secs() == 0 => "just now".to_string(),
        Ok(age) => format!("{} ago", relative_duration(age)),
        Err(error) => format!("in {}", relative_duration(error.duration())),
    })
}

fn relative_duration(duration: Duration) -> String {
    for (unit, seconds) in [
        ("year", 365 * 24 * 60 * 60),
        ("month", 30 * 24 * 60 * 60),
        ("day", 24 * 60 * 60),
        ("hour", 60 * 60),
        ("minute", 60),
        ("second", 1),
    ] {
        let count = duration.as_secs() / seconds;
        if count > 0 {
            let suffix = if count == 1 { "" } else { "s" };
            return format!("{count} {unit}{suffix}");
        }
    }
    "just now".to_string()
}

/// A Provider's route to domain data held by an Integrator. Core implements
/// this contract, so a Provider can request domain data without depending on
/// Core or any concrete Integrator (§4.2).
pub trait SourceAccess: Send + Sync {
    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable>;
}

/// A source with nothing to say: every request is not applicable. For a Provider
/// that is asked something it needs no Integrator to answer, and for tests.
pub struct NoSource;

impl SourceAccess for NoSource {
    fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        Err(Unavailable::NotApplicable)
    }
}

/// A selectable answer to a sigil token. The vocabulary remains closed: new
/// card kinds widen this enum with their corresponding vocabulary type.
#[derive(Debug, Clone)]
pub enum SigilCandidate {
    Control(Control),
    Modifier(Modifier),
    Scope(ScopeName),
}

/// The answer to one search (§6.2, §7). A search has one answer, not a
/// stream — but that answer may be partial or empty under a time budget,
/// and a budget failure must carry a reason rather than look like an
/// empty result (§11.5).
#[derive(Debug, Clone, Default)]
pub struct SearchResult {
    pub items: Vec<Item>,
    pub reason: Option<Unavailable>,
}

/// A user-facing domain: finds and describes items (§4, §7). One method
/// is the entire default contract.
pub trait Provider {
    /// Supplies the Core-owned source route once construction has assembled
    /// the Integrators. Providers that need a construction-time source retain
    /// the route and may start their own background work from it.
    fn initialize(&self, source: Arc<dyn SourceAccess>) {
        let _ = source;
    }

    /// A launch is over: what this Provider kept of what it was told for it is
    /// dropped, as an Integrator drops what it read.
    fn end_launch(&mut self) {}

    /// Searches the domain for `query`, under opaque active Modifier
    /// identities. Core forwards them unchanged; the Provider alone matches
    /// the identities it authored (§4.2). A Modifier declared with a
    /// `Meaning` is not among them: Core evaluates it and tells the Provider
    /// through `search_under`.
    fn search(
        &self,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult;

    /// Core supplies the composition budget. Providers that can avoid making
    /// excess Items override this; the default still enforces the bound at
    /// the role boundary for every existing Provider.
    fn search_limited(
        &self,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        source: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        let mut result = self.search(query, modifiers, source);
        result.items.truncate(limit);
        result
    }

    /// `search_limited`, told also what the request's declarative Modifiers
    /// require (§4.2). Core composes them once, so a Provider that can prune by
    /// them while it searches does, and reads no Modifier identity to do so.
    /// One that cannot loses nothing it was responsible for: Core removes
    /// whatever it returns that is plainly out, though a search that stops at
    /// its limit before filtering can come back thin, which is why a Provider
    /// that can prune should.
    fn search_under(
        &self,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        conditions: &manifold_vocab::Conditions,
        source: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        let _ = conditions;
        self.search_limited(query, modifiers, source, limit)
    }

    /// Like `search_under`, with whether this domain was addressed (§8).
    /// A Provider can leave expensive domain-specific listings out of global
    /// search unless a filter explicitly asks for them.
    fn search_scoped(
        &self,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        conditions: &manifold_vocab::Conditions,
        source: &dyn SourceAccess,
        limit: usize,
        _addressed: bool,
    ) -> SearchResult {
        self.search_under(query, modifiers, conditions, source, limit)
    }

    /// The facets and attribute names this Provider needs registered
    /// (§3.2). A static declaration, never a query — no I/O, no
    /// connection, known before this role runs. Most Providers register
    /// nothing; the default reflects that, and a Provider that does
    /// register something has to say so by overriding it.
    fn registrations(&self) -> Registrations {
        Registrations::default()
    }

    /// Told which window the session was invoked from (§8.3). Returning true
    /// claims it as this domain's, which roots the session in this scope. A
    /// Provider may also remember it, to arrange its own results.
    fn attach(&self, attachment: &Attachment, source: &dyn SourceAccess) -> bool {
        let _ = (attachment, source);
        false
    }

    /// What this Provider is still waiting for after answering `query`, named
    /// for a person (`YouTube`), or `None` when what it returned is all it
    /// has. A Provider whose answer arrives after the keystroke (§7.1) says so
    /// here, so that a list that is still filling is not taken for one that
    /// is complete or empty (§5.10); Core shows it trailing the query, and asks
    /// again when the answer lands. Asked after every search, so it must not
    /// wait: it reads what the last search already learned.
    fn awaiting(&self, query: &str, source: &dyn SourceAccess) -> Option<String> {
        let _ = (query, source);
        None
    }

    /// What this Provider says about an Item and the place it is drilled into
    /// for the panel of a Layer (§9.4, §13.1), if it says anything. Each
    /// Provider is asked and answers only for what it recognises. The default
    /// is a Provider with nothing to present, which most Providers that only
    /// list things are; one that has implements [`Presents`] and returns
    /// itself here.
    fn presents(&self) -> Option<&dyn Presents> {
        None
    }

    /// What this Provider does as [`Ranks`], if it does. Each capability is asked of a
    /// Provider that has it and skipped for one that does not, so a Provider states only
    /// the parts it has; Core's questions are answered as an absent capability would be.
    fn ranks(&self) -> Option<&dyn Ranks> {
        None
    }

    /// What this Provider does as [`Completes`], if it does. Each capability is asked of a
    /// Provider that has it and skipped for one that does not, so a Provider states only
    /// the parts it has; Core's questions are answered as an absent capability would be.
    fn completes(&self) -> Option<&dyn Completes> {
        None
    }

    /// What this Provider does as [`Relates`], if it does. Each capability is asked of a
    /// Provider that has it and skipped for one that does not, so a Provider states only
    /// the parts it has; Core's questions are answered as an absent capability would be.
    fn relates(&self) -> Option<&dyn Relates> {
        None
    }

    /// What this Provider does as [`Arranges`], if it does. Each capability is asked of a
    /// Provider that has it and skipped for one that does not, so a Provider states only
    /// the parts it has; Core's questions are answered as an absent capability would be.
    fn arranges(&self) -> Option<&dyn Arranges> {
        None
    }

    /// What this Provider does as [`Browses`], if it does. Each capability is asked of a
    /// Provider that has it and skipped for one that does not, so a Provider states only
    /// the parts it has; Core's questions are answered as an absent capability would be.
    fn browses(&self) -> Option<&dyn Browses> {
        None
    }
}

/// How a Provider's items are ranked and remembered (§10.6): what the usage record knows an item by, how
/// much it weighs among everything found for a query, and how many places it was found in. A Provider with
/// none of this is ranked by how well the typed text names its items, and recorded by their identity.
///
/// A capability of a [`Provider`], returned from [`Provider::ranks`]. Every method has a default,
/// so an implementation states only what it has.
pub trait Ranks {
    /// What the usage record knows `item` by, which has to mean the same thing
    /// the next time. `None` keeps it out of the record altogether: the choice
    /// for a domain of secrets, or of whatever happened to pass through.
    fn usage_key(&self, item: &Item) -> Option<Vec<u8>> {
        Some(item.identity.recorded().to_vec())
    }
    /// Told, before the first search with text, which keys have been chosen
    /// from this domain, so that a result limit need not drop them.
    fn remember(&self, keys: &[Vec<u8>]) {
        let _ = keys;
    }
    /// Where `item` belongs among everything found for `query` (§10.6),
    /// built with `score::Score` so that it compares with other domains'.
    /// `used` is what the usage record holds about it, for the Provider to
    /// take into account as it sees fit.
    fn weight(&self, item: &Item, query: &str, used: score::Used) -> i64 {
        let _ = (item, query, used);
        0
    }
    /// How many places this Provider found `item` in, when it has folded
    /// several into one: an open tab that is also saved and visited.
    fn sources(&self, item: &Item) -> usize {
        let _ = item;
        1
    }
}

/// What a Provider completes while a request is typed (§12): the Modifiers of its own domain, and the
/// values inside a Modifier's parentheses. A Provider that completes nothing is simply not asked.
///
/// A capability of a [`Provider`], returned from [`Provider::completes`]. Every method has a default,
/// so an implementation states only what it has.
pub trait Completes {
    /// Answers a request sigil from this Provider's own domain (§4.2). This
    /// is on demand: a Provider proposes names for the partial token it was
    /// given rather than registering a static vocabulary ahead of time.
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let _ = partial;
        Vec::new()
    }
    /// Completes `partial`, the text typed inside the parentheses of a
    /// Modifier that takes a value of `kind` (§11.3, §12). A Provider answers
    /// for the kinds it serves and offers nothing for the rest; Core asks all
    /// of them and never learns which. Called on every keystroke, so it reads
    /// only its argument: no filesystem, no clock, no connection (§11.2).
    fn value_candidates(
        &self,
        kind: manifold_vocab::ValueKind,
        partial: &str,
    ) -> Vec<manifold_vocab::ValueCandidate> {
        let _ = (kind, partial);
        Vec::new()
    }
}

/// What a Provider says about how its items relate to others (§3.2, §13.3): which thing an item is a
/// sighting of, the relations it offers, and the lazy attributes and relations it resolves on demand.
///
/// A capability of a [`Provider`], returned from [`Provider::relates`]. Every method has a default,
/// so an implementation states only what it has.
pub trait Relates {
    /// Which thing one of this Provider's items is a sighting of, so that
    /// Core can show one card for it. `None` is an item that joins nothing.
    /// "Is" only: a folder a thing merely has is not its identity.
    fn sighting(&self, item: &Item) -> Option<Sighting> {
        let _ = item;
        None
    }
    /// Offers inert named relations on any Item (§3.0). Core validates each
    /// offered name against its Registry before it can be resolved.
    fn relations(&self, item: &Item) -> Vec<RelationOffer> {
        let _ = item;
        Vec::new()
    }
    /// Resolves one relation offered by this Provider. `None` means the
    /// Provider does not recognise this item/relation pair; an empty vector is
    /// a resolved relation with no targets.
    fn resolve_relation(
        &self,
        item: &Item,
        relation: &RelationName,
        source: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        let _ = (item, relation, source);
        None
    }
    /// Resolves declared lazy attributes for one emitted Item. Core caches a
    /// missing value as resolved, just as it does a relation with no targets.
    fn resolve_attributes(
        &self,
        item: &Item,
        names: &[AttributeName],
        source: &dyn SourceAccess,
    ) -> BTreeMap<AttributeName, Attribute> {
        let _ = (item, names, source);
        BTreeMap::new()
    }
}

/// How a Provider sorts its cards into sections, and which of its result sets stay live (§9.2, §7.1).
/// A Provider that does not is listed as one run of cards.
///
/// A capability of a [`Provider`], returned from [`Provider::arranges`]. Every method has a default,
/// so an implementation states only what it has.
pub trait Arranges {
    /// A local item offered after an unscoped search, outside its result budget.
    /// No source access: this offers an action on the query without sending it.
    fn query_offer(&self, query: &str) -> Option<Item> {
        let _ = query;
        None
    }

    /// Declares the sections this Provider may assign its cards to (§9.2).
    /// Providers that declare none retain the unheaded default section.
    fn sections(&self) -> Vec<Section> {
        Vec::new()
    }
    /// Where a search that returns a reason reports it (§9.2). By default
    /// the first section represents the answer, or the unheaded listing.
    fn search_failure_section(&self) -> Option<SectionId> {
        self.sections().into_iter().next().map(|section| section.id)
    }
    /// Assigns one of this Provider's cards to a declared section (§9.2).
    /// `None` leaves it in the implicit default section.
    fn section_for(&self, item: &Item) -> Option<SectionId> {
        let _ = item;
        None
    }
    /// Declares Provider result sets that re-run when their section-held
    /// Integrator lease invalidates (§7.1). The default remains static.
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        Vec::new()
    }
    /// Whether a whole-listing lease is relevant to this request (§7.1).
    /// Container listings opt in by recognising their own container.
    fn watches_listing(
        &self,
        _subscription: &SubscriptionName,
        _conditions: &manifold_vocab::Conditions,
        _addressed: bool,
        container: Option<&Item>,
    ) -> bool {
        container.is_none()
    }
}

/// How a Provider's containers are entered and listed (§8, §9.3): their children, the search beneath
/// them, and how a card commits into the Entry. A Provider with no containers does not implement it.
///
/// A capability of a [`Provider`], returned from [`Provider::browses`]. Every method has a default,
/// so an implementation states only what it has.
pub trait Browses {
    /// Lists `container`'s children, filtered by `query` and opaque active
    /// Modifier identities. Core forwards the identities unchanged; the
    /// Provider alone matches the Modifiers it authored (§4.2). `Core` asks
    /// every Provider in turn and takes the first `Some` — cheap,
    /// because there is one Provider in this slice, and correct for more
    /// than one because `container.provenance` is the routing key (§4.2):
    /// a Provider recognises a container as its own the same way it
    /// would recognise any other Item it emitted, and this is the one
    /// place that recognition is required to happen, not assumed.
    ///
    /// `None` covers two things a Provider must not conflate: "I support
    /// no containers at all" (the default below) and "I was asked about a
    /// container I did not emit" (an override's own job to detect, by
    /// checking `container.provenance` or an attribute only this
    /// Provider's own Items carry — never by guessing).
    fn children(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
    ) -> Option<SearchResult> {
        let _ = (container, query, modifiers);
        None
    }
    /// The bounded container-listing form, governed by the same Core budget.
    fn children_limited(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        limit: usize,
    ) -> Option<SearchResult> {
        self.children(container, query, modifiers)
            .map(|mut result| {
                result.items.truncate(limit);
                result
            })
    }
    /// `children_limited`, told what the declarative Modifiers require.
    fn children_under(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        conditions: &manifold_vocab::Conditions,
        limit: usize,
    ) -> Option<SearchResult> {
        let _ = conditions;
        self.children_limited(container, query, modifiers, limit)
    }
    /// What lies beneath a container that matches `query`, at any depth, when
    /// something is typed inside it (§10.6). `None` keeps the listing's own
    /// direct children, filtered by `children_limited`.
    fn search_within(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        source: &dyn SourceAccess,
        limit: usize,
    ) -> Option<SearchResult> {
        let _ = (container, query, modifiers, source, limit);
        None
    }
    /// `search_within`, told what the declarative Modifiers require.
    fn search_within_under(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        conditions: &manifold_vocab::Conditions,
        source: &dyn SourceAccess,
        limit: usize,
    ) -> Option<SearchResult> {
        let _ = conditions;
        self.search_within(container, query, modifiers, source, limit)
    }
    /// What the container listing that just answered is still waiting for (§7.1).
    fn awaiting_children(&self, container: &Item) -> Option<String> {
        let _ = container;
        None
    }
    /// How `item` — one this Provider emitted — commits into the Entry
    /// (§12.3, §12.4). Asked lazily, at the moment Core actually commits
    /// a token (drilling into a container is the only case built today),
    /// never precomputed for a whole result set: commits are rare, items
    /// are thousands per keystroke, and precomputing a token nobody asks
    /// for would put work in the path §1.2 governs for no benefit.
    ///
    /// Routed by provenance, the same recognition `children` already
    /// makes: `None` covers both "I do not support commits" (the default
    /// below) and "this item is not mine to answer for" — an override's
    /// job to tell apart by checking `item.provenance`, never by
    /// guessing.
    fn commit(&self, item: &Item) -> Option<CommittedToken> {
        let _ = item;
        None
    }
    /// What a Back Control should look like when returning to a Layer
    /// this Provider owns (§9.1, §4.2). `container` is the *destination*
    /// Layer's own container binding — the Layer Back would return to,
    /// not the container that was just entered — `None` for an unbound
    /// destination (the root, or a Layer reached by typing a prefix).
    /// Routed the same way `children` and `commit` already are: an
    /// override checks `container.provenance` (or declines when
    /// `container` is `None` and the Provider has no opinion about an
    /// unbound destination) rather than guessing from shape.
    ///
    /// `None` back covers two things this method must not conflate: "this
    /// destination is not mine to answer for" and "I have no idiom of my
    /// own for it" — either way Core's own default label and glyph apply,
    /// so the distinction costs nothing to elide here. Asked at the point
    /// the Control is authored (§9.1), never precomputed or cached.
    fn back_presentation(&self, container: Option<&Item>) -> Option<PresentationHints> {
        let _ = container;
        None
    }
    /// The Item this Provider-authored scope Layer's key bindings act on
    /// (§9.5), whether or not it is listed: a player, say. What can be done to
    /// it, and on which keys, is the Adapters' to say.
    fn standing_subject(&self, container: Option<&Item>) -> Option<Item> {
        let _ = container;
        None
    }
}

/// Core's questions of any Provider, answered by the capability when it has one and as a
/// Provider without it would otherwise. These are what Core calls, so that a missing capability
/// is decided here, once, and not at every call site.
impl dyn Provider + '_ {
    /// As [`Ranks::usage_key`], or the default of a Provider without it.
    pub fn usage_key(&self, item: &Item) -> Option<Vec<u8>> {
        match self.ranks() {
            Some(capability) => capability.usage_key(item),
            None => Some(item.identity.recorded().to_vec()),
        }
    }

    /// As [`Ranks::remember`], or the default of a Provider without it.
    pub fn remember(&self, keys: &[Vec<u8>]) {
        if let Some(capability) = self.ranks() {
            capability.remember(keys);
        }
    }

    /// As [`Ranks::weight`], or the default of a Provider without it.
    pub fn weight(&self, item: &Item, query: &str, used: score::Used) -> i64 {
        match self.ranks() {
            Some(capability) => capability.weight(item, query, used),
            None => 0,
        }
    }

    /// As [`Ranks::sources`], or the default of a Provider without it.
    pub fn sources(&self, item: &Item) -> usize {
        match self.ranks() {
            Some(capability) => capability.sources(item),
            None => 1,
        }
    }

    /// As [`Completes::modifier_candidates`], or the default of a Provider without it.
    pub fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        match self.completes() {
            Some(capability) => capability.modifier_candidates(partial),
            None => Vec::new(),
        }
    }

    /// As [`Completes::value_candidates`], or the default of a Provider without it.
    pub fn value_candidates(
        &self,
        kind: manifold_vocab::ValueKind,
        partial: &str,
    ) -> Vec<manifold_vocab::ValueCandidate> {
        match self.completes() {
            Some(capability) => capability.value_candidates(kind, partial),
            None => Vec::new(),
        }
    }

    /// As [`Relates::sighting`], or the default of a Provider without it.
    pub fn sighting(&self, item: &Item) -> Option<Sighting> {
        match self.relates() {
            Some(capability) => capability.sighting(item),
            None => None,
        }
    }

    /// As [`Relates::relations`], or the default of a Provider without it.
    pub fn relations(&self, item: &Item) -> Vec<RelationOffer> {
        match self.relates() {
            Some(capability) => capability.relations(item),
            None => Vec::new(),
        }
    }

    /// As [`Relates::resolve_relation`], or the default of a Provider without it.
    pub fn resolve_relation(
        &self,
        item: &Item,
        relation: &RelationName,
        source: &dyn SourceAccess,
    ) -> Option<Vec<Item>> {
        match self.relates() {
            Some(capability) => capability.resolve_relation(item, relation, source),
            None => None,
        }
    }

    /// As [`Relates::resolve_attributes`], or the default of a Provider without it.
    pub fn resolve_attributes(
        &self,
        item: &Item,
        names: &[AttributeName],
        source: &dyn SourceAccess,
    ) -> BTreeMap<AttributeName, Attribute> {
        match self.relates() {
            Some(capability) => capability.resolve_attributes(item, names, source),
            None => BTreeMap::new(),
        }
    }

    /// As [`Arranges::sections`], or the default of a Provider without it.
    pub fn sections(&self) -> Vec<Section> {
        match self.arranges() {
            Some(capability) => capability.sections(),
            None => Vec::new(),
        }
    }

    /// As [`Arranges::section_for`], or the default of a Provider without it.
    pub fn section_for(&self, item: &Item) -> Option<SectionId> {
        match self.arranges() {
            Some(capability) => capability.section_for(item),
            None => None,
        }
    }

    /// As [`Arranges::live_result_sets`], or the default of a Provider without it.
    pub fn live_result_sets(&self) -> Vec<LiveResultSet> {
        match self.arranges() {
            Some(capability) => capability.live_result_sets(),
            None => Vec::new(),
        }
    }

    /// As [`Browses::children`], or the default of a Provider without it.
    pub fn children(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
    ) -> Option<SearchResult> {
        match self.browses() {
            Some(capability) => capability.children(container, query, modifiers),
            None => None,
        }
    }

    /// As [`Browses::children_limited`], or the default of a Provider without it.
    pub fn children_limited(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        limit: usize,
    ) -> Option<SearchResult> {
        match self.browses() {
            Some(capability) => capability.children_limited(container, query, modifiers, limit),
            None => None,
        }
    }

    /// As [`Browses::children_under`], or the default of a Provider without it.
    pub fn children_under(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        conditions: &manifold_vocab::Conditions,
        limit: usize,
    ) -> Option<SearchResult> {
        match self.browses() {
            Some(capability) => {
                capability.children_under(container, query, modifiers, conditions, limit)
            }
            None => None,
        }
    }

    /// As [`Browses::search_within`], or the default of a Provider without it.
    pub fn search_within(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        source: &dyn SourceAccess,
        limit: usize,
    ) -> Option<SearchResult> {
        match self.browses() {
            Some(capability) => {
                capability.search_within(container, query, modifiers, source, limit)
            }
            None => None,
        }
    }

    /// As [`Browses::search_within_under`], or the default of a Provider without it.
    pub fn search_within_under(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[manifold_vocab::ModifierId],
        conditions: &manifold_vocab::Conditions,
        source: &dyn SourceAccess,
        limit: usize,
    ) -> Option<SearchResult> {
        match self.browses() {
            Some(capability) => capability
                .search_within_under(container, query, modifiers, conditions, source, limit),
            None => None,
        }
    }

    /// As [`Browses::commit`], or the default of a Provider without it.
    pub fn commit(&self, item: &Item) -> Option<CommittedToken> {
        match self.browses() {
            Some(capability) => capability.commit(item),
            None => None,
        }
    }

    /// As [`Browses::back_presentation`], or the default of a Provider without it.
    pub fn back_presentation(&self, container: Option<&Item>) -> Option<PresentationHints> {
        match self.browses() {
            Some(capability) => capability.back_presentation(container),
            None => None,
        }
    }

    /// As [`Browses::standing_subject`], or the default of a Provider without it.
    pub fn standing_subject(&self, container: Option<&Item>) -> Option<Item> {
        match self.browses() {
            Some(capability) => capability.standing_subject(container),
            None => None,
        }
    }
}

/// What a Provider presents of an Item, and of a place it owns, in the panel of
/// the Layer that opens on it (§9.4, §13.1). A capability of a Provider and not
/// part of every one: the ones that only list things have nothing to say here,
/// and ask for nothing by not implementing it. Every method has a default that
/// says nothing, so a Provider states only the part it has.
///
/// These were six hooks on [`Provider`], each added when a new need arrived;
/// they are asked at the same moment, for the same Layer, and belong together.
pub trait Presents {
    /// Labelled facts about `item`, shown in the panel of the Layer that opens
    /// on it (§9.4, §13.1). Every Provider is asked and answers only for Items
    /// it recognises, as it does for relations; the default has nothing to say.
    ///
    /// A Provider answers for what the Item *is*, by facet, as an Adapter
    /// matches an action (§4.3), and not for what it emitted: a recent file
    /// from the editor is also a file, and the files Provider says what a file
    /// is. Each states its own part and Core joins them. `source` is for what
    /// only an Integrator knows; it is asked when the Layer opens, so ask for
    /// little (§1.2).
    fn details(&self, item: &Item, source: &dyn SourceAccess) -> Vec<Detail> {
        let _ = (item, source);
        Vec::new()
    }
    /// A picture of `item`, as an image file a Frontend can read, for the panel
    /// of the Layer that opens on it (§9.4). Asked when that Layer opens, so
    /// it may go through `source`. `Ok(None)` is an Item with no picture, which
    /// is final; `Err` is a source that could not answer in time, which Core
    /// does not remember, so the next open asks again (§11.5). The panel shows
    /// the Item's glyph until there is a picture. The default has none.
    fn picture(
        &self,
        item: &Item,
        source: &dyn SourceAccess,
    ) -> Result<Option<std::path::PathBuf>, Unavailable> {
        let _ = (item, source);
        Ok(None)
    }
    /// The panel of the Layer that opens on `item`, when this Provider says the
    /// Item is more than facts and a picture: a player, whose panel is the
    /// player, live. Whoever authors a Layer authors its panel (§5.5), and a
    /// Provider that answers authors this one; otherwise Core's is the Item's
    /// facts (§13.1). Answers only for Items it recognises. The default has none.
    fn item_panel(&self, item: &Item) -> Option<manifold_vocab::PanelSpec> {
        let _ = item;
        None
    }
    /// Items that exist while something is happening, and are gone when it
    /// stops: a track that is playing, a download that is running. A listing
    /// that shows standing things (`Registrations::lists_standing`) asks every
    /// Provider, so what is standing appears without being asked for and
    /// without the user having kept it. Cheap, bounded and read-only: it is
    /// asked each time such a listing opens. The default has none.
    fn standing(&self, source: &dyn SourceAccess) -> Vec<Item> {
        let _ = source;
        Vec::new()
    }
    /// The window of the user's session that `item` is, by the window system's
    /// own name for it, for a Frontend that can show a live picture of it in the
    /// panel (`PanelVisual::window`). A Provider answers only for Items it
    /// recognises; the default has no window.
    fn window_view(&self, item: &Item) -> Option<String> {
        let _ = item;
        None
    }
    /// Where the windows of `item` sit, for a panel that pictures several at
    /// once (`PanelVisual::arrangement`). Asked when the Layer opens.
    fn window_arrangement(
        &self,
        item: &Item,
        source: &dyn SourceAccess,
    ) -> Option<manifold_vocab::Arrangement> {
        let _ = (item, source);
        None
    }
    /// How prominently `item`'s panel leads with its glyph when it has no
    /// picture (§9.4, §10.3). An emoji *is* its glyph, so its panel shows it
    /// at size and not as an accessory to the heading; a file has a picture or
    /// nothing. `None`, the default, leaves the glyph an accessory. The author
    /// names a prominence on the §10.3 scale and never a size: the Frontend
    /// decides what prominent means.
    fn panel_lead(&self, item: &Item) -> Option<manifold_vocab::VisualProminence> {
        let _ = item;
        None
    }
    /// The subscription on which an Integrator says that a picture this
    /// Provider could not get in time (`picture` answered `Err`) has since
    /// arrived (§6.2). Core holds it as a lease for the open panel only while
    /// a picture is outstanding, and asks `picture` again when told. The
    /// default has no late pictures.
    fn picture_subscription(&self) -> Option<manifold_vocab::SubscriptionName> {
        None
    }
    /// Formats this Provider's presentation from eager and resolved lazy
    /// attributes. The default retains the Item's eagerly supplied hints.
    fn presentation_hints(
        &self,
        item: &Item,
        attributes: &BTreeMap<AttributeName, Attribute>,
    ) -> PresentationHints {
        let _ = attributes;
        item.presentation_hints.clone()
    }
    /// Declares this Provider-authored scope Layer's context panel (§9.4).
    /// `None` leaves the region absent, with no space, paint, or lease.
    fn context_panel(&self, container: Option<&Item>) -> Option<PanelSpec> {
        let _ = container;
        None
    }
}
