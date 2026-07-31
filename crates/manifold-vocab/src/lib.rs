//! The §3 primitives, as plain types. No behaviour.

use std::collections::{BTreeMap, BTreeSet};

mod registry;
pub use registry::{AttributeShape, FacetContract, Registrations, Registry, RegistryError};

/// A facet name (§3.2). Facets are registered at runtime by whoever needs
/// them first — a Provider or an Adapter — so this is a newtype over a
/// name, not a closed enum. The vocabulary of facets does not belong here.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Facet(pub String);

/// Presentation hints (§3.2, §9). Still a stub, widened only as far as
/// §10.2's required floor needs: a glyph and a primary line. Trailing,
/// visual, supporting, arrangement and prominence are §10 proper and not
/// designed here.
#[derive(Debug, Clone, Default)]
pub struct PresentationHints {
    pub glyph: String,
    pub primary: String,
}

/// A Card in semantic form, before any Frontend has realised it (§10.2).
/// Two required fields, matching §10.2's required floor exactly: Glyph
/// and Primary are the only slots that must always be present, and
/// together they already render on one line — so this *is* the terminal
/// rendering, not a subset of a richer type. Trailing, Visual,
/// Supporting, arrangement and prominence belong to §10 proper and are
/// deliberately absent; adding them here would be designing that section
/// as a side effect of this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardSpec {
    pub glyph: String,
    pub primary: String,
}

/// An addressable thing (§3, §3.2). Carries no actions and no styling.
///
/// Six things, and conflating any two of them is the failure §3.2 exists
/// to prevent: identity, kind, facets, attributes, provenance, presentation
/// hints.
#[derive(Debug, Clone)]
pub struct Item {
    /// A stable id, unique within its provenance (§3.2).
    pub identity: String,
    /// What the emitting Provider says this thing is, in context. Exactly
    /// one (§3.2).
    pub kind: String,
    /// Predicates: what is true of this that a capability could act on
    /// (§3.2).
    pub facets: BTreeSet<Facet>,
    /// An items attributes assigned at time of fetch.
    pub attributes: BTreeMap<AttributeName, Attribute>,
    /// Which Integrator this item came from (§3.2).
    pub provenance: String,
    /// Glyph, primary, trailing, visual, arrangement (§3.2, §9).
    pub presentation_hints: PresentationHints,
}


#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct AttributeName(String);

impl AttributeName {
    /// The field is private so only this crate can construct one from a
    /// bare string; a role registering an attribute name still needs to
    /// name it, so a public constructor is required for the registration
    /// mechanism (§3.2) to compile outside this crate.
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unit(String);

/// Typed data actions read to build an invocation, and presentation reads
/// to build a card (§3.2).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Attribute {
    Text(String),
    Integer { value: i64, unit: Unit },
}


/// The closed reason set for a thing that failed to be there (§11.5).
/// Genuinely closed — an action's premise not holding, a preview that
/// will not load, a search that exhausted its time budget, a reference
/// that cannot resolve, a plugin that stopped responding all carry this
/// same type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    NotInstalled,
    NotRunning,
    Disabled,
    TimedOut,
    Failed,
    NotApplicable,
}

/// Something that can be done to a subject (§3, §11). Declares semantics
/// only. Stub — not designed yet.
#[derive(Debug, Clone)]
pub struct Action;

/// Core or session behaviour presented as a selectable card: Back,
/// Confirm, Cancel, Retry, Apply Completion, Load More (§3). Stub — not
/// designed yet.
#[derive(Debug, Clone)]
pub struct Control;
