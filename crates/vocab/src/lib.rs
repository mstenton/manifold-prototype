//! The §3 primitives, as plain types. No behaviour.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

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

/// One card as Core hands it to a Frontend (§2, §4): the CardSpec itself,
/// plus whether Core's Cursor is on it and whether Core's Selection
/// contains it. Core resolves both flags rather than requiring the
/// Frontend to derive state it does not own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentedCard {
    pub spec: CardSpec,
    /// Core's Cursor is on this card (§2). Exactly one card in a non-empty
    /// presentation has this set, never more (§4.4).
    pub cursor: bool,
    /// This card is a member of Core's Selection (§2), independently of
    /// `cursor` (§4.4).
    pub selected: bool,
}

/// The Entry as Core hands it to a Frontend (§12.3): the parse state, not
/// a bare string. Core holds these pieces for a single presentation, so a
/// borrowed view avoids copying them across the role boundary.
pub struct EntryView<'a> {
    pub tokens: &'a [CommittedToken],
    pub tail: &'a str,
    /// The text cursor's byte offset within `tail` (§1.1, §12.3).
    pub text_cursor: usize,
    /// The pending completion slot's ghost text (§12.2), if any.
    pub ghost: Option<&'a str>,
}

/// An item's stable id (§3.2), preserved through text for subject binding
/// (§12.4) and keyed on for deduplication and usage records. A newtype
/// over raw bytes, not `String`: a Linux path (or any provenance-supplied
/// name) is arbitrary bytes, and two distinct names that a lossy
/// conversion happens to map to the same string must not become equal —
/// that collision would silently merge two distinct items in
/// deduplication, or bind a committed subject (§12.4) to the wrong one.
///
/// Compared, never parsed or displayed. There is deliberately no method
/// that hands the bytes back out as a `String` or `&str` — identity is
/// for equality, not for reading, and a method that returned one would
/// get used as one. `Debug` is implemented by hand instead of derived, so
/// it prints the lossy string form rather than a byte array: this type
/// is not for display, but a debugger or a panic message showing
/// `ItemId("/home/marcus/notes.md")` is still legible, where a raw
/// `Vec<u8>` dump would not be.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ItemId(Vec<u8>);

impl ItemId {
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(value: &str) -> Self {
        Self(value.as_bytes().to_vec())
    }

    pub fn from_os_str(value: &std::ffi::OsStr) -> Self {
        use std::os::unix::ffi::OsStrExt;
        Self(value.as_bytes().to_vec())
    }
}

impl std::fmt::Debug for ItemId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ItemId")
            .field(&String::from_utf8_lossy(&self.0).into_owned())
            .finish()
    }
}

/// An Action's stable id (§3.3, §4.3: what actions deduplicate by). Not
/// an `ItemId` — §3.2 defines identity as unique *within its provenance*,
/// and an Action has no provenance (§3.3 lists Action and Item as
/// distinct selectable roles, declared by Adapter and Provider
/// respectively; representing one as the other is the false equivalence
/// §3.3 names directly). Same shape as `ItemId` for the same reason: a
/// newtype over bytes, compared for equality only, with no method that
/// hands the bytes back out as text.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ActionId(Vec<u8>);

impl ActionId {
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(value: &str) -> Self {
        Self(value.as_bytes().to_vec())
    }
}

impl std::fmt::Debug for ActionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ActionId")
            .field(&String::from_utf8_lossy(&self.0).into_owned())
            .finish()
    }
}

/// A Control's stable id (§3.3, §4.2: what a Control declares itself by,
/// the same role `ActionId` plays for an Action). Not an `ActionId` or an
/// `ItemId` — a Control has no provenance, the way an Action has none,
/// but it is Core's own vocabulary rather than an Adapter's, so sharing
/// either existing type would blur two different authors into one id
/// space. Same shape as both, for the same reason: a newtype over bytes,
/// compared for equality only, with no method that hands the bytes back
/// out as text.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ControlId(Vec<u8>);

impl ControlId {
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(value: &str) -> Self {
        Self(value.as_bytes().to_vec())
    }
}

impl std::fmt::Debug for ControlId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ControlId")
            .field(&String::from_utf8_lossy(&self.0).into_owned())
            .finish()
    }
}

/// A Modifier's stable id (§4.2). Core carries this opaque identity between
/// the Entry grammar and Providers; only the declaring Provider interprets it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ModifierId(Vec<u8>);

impl ModifierId {
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(value: &str) -> Self {
        Self(value.as_bytes().to_vec())
    }
}

impl std::fmt::Debug for ModifierId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ModifierId")
            .field(&String::from_utf8_lossy(&self.0).into_owned())
            .finish()
    }
}

/// One of §3.3's selectable roles, keyed for the Cursor and Selection
/// (§2) to point at without caring which role it is. Closed, the same
/// way §3.3's set of selectable things is closed: Item, Action and
/// Control — the full set §3.3 names, now that a Control (§9.1's Back)
/// is a real thing the Cursor must be able to land on.
///
/// `Item(ItemId)`, `Action(ActionId)` and `Control(ControlId)` are
/// wrapped rather than a bare `Vec<u8>` shared between them: an `ItemId`,
/// an `ActionId` and a `ControlId` built from identical bytes must
/// compare unequal, because they name different roles (§3.3 — none of
/// the three is another with a special kind, and representing one as
/// another is the false equivalence this type exists to rule out). The
/// variant tag is what makes that hold.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum CardKey {
    Item(ItemId),
    Action(ActionId),
    Control(ControlId),
    Modifier(ModifierId),
}

/// A declarative request transformation proposed by a role (§4.2, §10.1).
/// Its identity is opaque to Core; glyph and label satisfy the Card floor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Modifier {
    pub id: ModifierId,
    pub label: String,
    pub glyph: String,
}

/// An addressable thing (§3, §3.2). Carries no actions and no styling.
///
/// Six things, and conflating any two of them is the failure §3.2 exists
/// to prevent: identity, kind, facets, attributes, provenance, presentation
/// hints.
#[derive(Debug, Clone)]
pub struct Item {
    /// A stable id, unique within its provenance (§3.2).
    pub identity: ItemId,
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
///
/// `Path` holds a `PathBuf`, not a `String`: a Linux path is arbitrary
/// bytes, not guaranteed UTF-8, and an action that invokes on a lossily
/// converted path is invoking on a name that is no longer the file it
/// came from. §10.4 states the text form this still owes presentation —
/// declared once there rather than left to every consumer holding one of
/// these.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Attribute {
    Text(String),
    Integer { value: i64, unit: Unit },
    Path(PathBuf),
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

/// What Core does in response to an invocation, beyond success or failure
/// (§11's last paragraph): the structural fact an Integrator reports, for
/// Core to act on — never *what* the action was. Failure still has its
/// own channel (`Err(Unavailable)`, §11.5); this only widens what "it
/// worked" can mean, from a bare `()` to something Core can respond to.
///
/// Two variants, the minimum today's cases need — the same "no
/// anticipation" rule `InvocationRequest` and `PremiseRequest` already
/// follow: an action that succeeded and left its subject in place, and
/// one that succeeded and left its subject gone, which is what §5.13
/// requires Core to react to by popping every Layer whose subject is
/// that thing. A third case — an outcome naming something navigable
/// (§11.1's last paragraph, "an action producing something navigable
/// reports it as an outcome") — is deliberately not built: nothing
/// produces one yet, so a variant for it would be a guess. Nothing here
/// forecloses adding one later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The action succeeded and nothing else changed structurally.
    Succeeded,
    /// The action succeeded and its subject no longer exists (§5.13) —
    /// Core pops every Layer whose fixed subject is that thing.
    SubjectGone,
}

/// What an Adapter declares an action needs verified about the world
/// before that action may be offered or invoked (§6.1, §11.1): the same
/// domain-terms-only shape as `InvocationRequest`, one step earlier in
/// the pipeline — a premise is a question, not a command, so answering it
/// changes nothing outside the process. Produced once, by the Adapter, at
/// bid time (`Adapter::actions`), and carried on `Action::premise` rather
/// than recomputed later: the same request is what both checkpoints
/// (§6.1) resolve, so a card's premise and the premise checked again
/// immediately before invoking it are provably the same question.
///
/// `Eq`/`Ord` matter here beyond the usual comparison need: this is also
/// the cache key a probe answer is stored under (§6.2), so two different
/// subjects that happen to produce an identical request must compare
/// equal, or a cached answer could never be found on a second look.
///
/// One variant, for the same reason `InvocationRequest` has one: this
/// slice needs exactly one premise checked (§17, a worktree). A second
/// Integrator's premise grows this enum by one variant when it is
/// actually built, not in anticipation of it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum PremiseRequest {
    /// Whether the worktree containing `path` exists, right now (§17's
    /// git capability's premise). Not "is `path` a git repository" — the
    /// request names the shape of the answer wanted; which Integrator
    /// resolves it is Core's decision (§4.2), made by matching `kind()`
    /// below, never by this variant naming git.
    Worktree { path: PathBuf },
    /// Whether every path in the fixed subject still exists. The file
    /// capability declares this before Delete is offered; the filesystem
    /// Integrator answers it again immediately before invocation (§6.1).
    PathsExist { paths: Vec<PathBuf> },
}

impl PremiseRequest {
    /// The discriminant an Integrator declares it can answer (§6.1), with
    /// the payload stripped off — the same split `InvocationRequest::kind`
    /// makes, for the same reason: a closed tag for matching, kept
    /// separate from the data a match carries.
    pub fn kind(&self) -> PremiseRequestKind {
        match self {
            PremiseRequest::Worktree { .. } => PremiseRequestKind::Worktree,
            PremiseRequest::PathsExist { .. } => PremiseRequestKind::PathsExist,
        }
    }
}

/// See `PremiseRequest::kind`. Closed on the same footing as
/// `InvocationRequestKind`: only a new `PremiseRequest` variant
/// introduces a new tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PremiseRequestKind {
    Worktree,
    PathsExist,
}

/// What an Adapter hands Core in order to invoke one of its own actions
/// (§4.2): domain terms only — what is wanted, and on what — never a
/// program, a binary, or a concrete Integrator. Produced lazily, at the
/// moment of invocation, the same way `Provider::commit` is asked lazily
/// rather than precomputed for a whole result set: most bids are never
/// invoked, so building a request for each would be work `§1.2` does not
/// need done.
///
/// Two variants now: reading a repository's state for a path (§17), and
/// deleting a file (§11.3, this crate's own doc comment on why an
/// Integrator rather than the Adapter performs it). Not a general command
/// vocabulary (§15) — each Integrator's action grows this enum by one
/// variant when it is actually built, not in anticipation of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvocationRequest {
    /// Read the version-control state of whichever worktree contains
    /// `path`, if any (§17's git capability). Not "the git status of
    /// `path`" — the request names the shape of the answer wanted, and
    /// which Integrator resolves it is Core's decision (§4.2), made by
    /// matching `kind()` below, never by this variant naming git.
    RepositoryState { path: PathBuf },
    /// Delete the file at `path` (§17's file capability). Domain terms
    /// only — what to delete, nothing about how — the same shape
    /// `RepositoryState` already has. Files only: a directory is a
    /// different operation with different confirmation needs (§11.4),
    /// and the filesystem Integrator that carries this out reports
    /// `Unavailable::NotApplicable` rather than recursing into one.
    DeleteFile { path: PathBuf },
    /// Copy the file at `from` to `to` (§11.3's argument-resolution task).
    /// `to` already names the final path — the destination file's own
    /// name included, not just the directory it lands in — because
    /// `FileAdapter` is the one role that knows how many requests a copy
    /// of several files becomes (`Adapter::invoke`'s own doc comment) and
    /// therefore the one role that decides each request's own target
    /// name; the filesystem Integrator that carries this out just copies
    /// bytes from one exact path to another. Files only, the same
    /// restriction `DeleteFile` already carries and for the same reason.
    CopyFile { from: PathBuf, to: PathBuf },
}

impl InvocationRequest {
    /// The discriminant an Integrator declares it serves (§4.2), with the
    /// payload stripped off — the same split `Performer::Core` makes from
    /// `CoreEffect`, and `CommittedToken` makes from `CommittedTokenKind`:
    /// a closed tag for matching, kept separate from the data a match
    /// carries, so Core can route on it without reading what is inside.
    pub fn kind(&self) -> InvocationRequestKind {
        match self {
            InvocationRequest::RepositoryState { .. } => InvocationRequestKind::RepositoryState,
            InvocationRequest::DeleteFile { .. } => InvocationRequestKind::DeleteFile,
            InvocationRequest::CopyFile { .. } => InvocationRequestKind::CopyFile,
        }
    }
}

/// See `InvocationRequest::kind`. Closed on the same footing as
/// `CoreEffect` and `CommittedTokenKind`: only a new `InvocationRequest`
/// variant introduces a new tag, so this vocabulary lives here rather than
/// open to whatever an Integrator feels like naming itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvocationRequestKind {
    RepositoryState,
    DeleteFile,
    CopyFile,
}

/// Where an Action's effect lands (§4, §11): on Core's own state — the
/// Layer stack, the cursor, the Entry — or outside the process. Core acts
/// on this declaration and never on an Action's identity: resolving a
/// default action means reading `performer`, not recognising that `id`
/// happens to be `"open"` or `"enter"`. That is what keeps kind
/// resolution (§4.3) out of the business of knowing what any action
/// means.
///
/// Distinct from disposition (§11): disposition says whether an action
/// dismisses the launcher after running, and does not follow from this.
/// A navigation action never dismisses, but plenty of non-navigating
/// actions do not either, so one is not derived from the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Performer {
    /// Core carries this action out itself. `CoreEffect` says which of
    /// Core's own mechanisms does it (§8.2), so that Core still never
    /// reads `id` to find out — it was already told, by the Adapter,
    /// what the effect is.
    Core(CoreEffect),
    /// Carrying this out means reaching outside the process. Copying a
    /// file is the worked example: nothing about it touches the Layer
    /// stack, the cursor or the Entry, so only an Integrator can perform
    /// it (§4.1) — and if none is bound, that is unavailability (§11.5),
    /// not silence.
    Integrator,
}

/// Which of Core's own mechanisms a `Performer::Core` action drives
/// (§8.2, §9.1, §11.1). A closed set, on the same footing as
/// `LayerKind` (§9.1's "Layer is a closed set" decision): only Core can
/// invent a new way to act on its own state, so this vocabulary lives
/// here rather than being open to whatever an Adapter feels like naming.
///
/// This is how Core resolves a Core-performed default action without
/// branching on `ActionId` (§4.3, §11.1) — an Adapter declares which
/// effect its action has, and Core matches on the effect, never on the
/// id that happens to spell "open" today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreEffect {
    /// Push a scope Layer bound to the subject container (§8.2, §9.1).
    EnterContainer,
    /// Pop the current Layer (§9.1) — what activating a Back Control
    /// means. The same mechanism Escape already drives
    /// (`LayerStack::pop`); this is `Activate`'s path to the identical
    /// effect, read from the Control's own declaration rather than Core
    /// recognising "Back" by name.
    PopLayer,
    /// Complete a confirmation requirement by invoking the incomplete
    /// action held by the confirmation Layer (§11.3, §11.4).
    InvokePending,
    /// End this frontend session. Core signals the disposition; each
    /// Frontend owns its own teardown (§9.1).
    Dismiss,
}

/// What an action needs before it may be invoked, beyond its subject
/// (§11.3's table). The Adapter names the *kind* of thing it needs, never
/// the source — Core resolves that (§11.3: "An action declares what it
/// needs; Core resolves it. The Adapter never names the source").
///
/// Each variant is one row of §11.3's argument-resolution table. The
/// Adapter declares the missing value and Core presents the corresponding
/// Layer; the action is pending, never running, until the value is filled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgumentRequirement {
    /// A deliberate confirmation (§11.4). It has no candidates: Confirm
    /// fills the incomplete value and Cancel abandons it.
    Confirmation,
    /// An item carrying every one of `facets` (§11.3, §4.4). Matching is
    /// set containment — the same rule capability bidding already uses
    /// over a Subject — reused rather than a second matching path built
    /// for this. **Not a fourth kind of selectable thing**: §11.3 is
    /// explicit that the candidates behind this row are Items, supplied
    /// by whichever Provider serves that type, so this carries facets to
    /// filter by, never a Provider name or an item list.
    Selection { facets: BTreeSet<Facet> },
}

/// Something that can be done to a subject (§3, §11). Declares semantics
/// only, never appearance — glyph here is a semantic marker in the same
/// sense as an Item's, not a formatting decision.
///
/// Six fields. §3 also names kind, intent, exposure and disposition, but
/// each belongs to machinery that does not exist yet (exposure); a field
/// nothing reads would be a guess about that machinery rather than a
/// decision about it. `performer`, `premise` and `argument` are the
/// exceptions: Core already has to resolve a default action (§4.3) and
/// decide whether it can carry that action out, and `performer` is what
/// it reads to do so; `premise` is what the two checkpoints (§6.1) read
/// to decide whether it may be offered or invoked at all; `argument` is
/// what §11.3's argument resolution reads to decide whether an activated
/// action may invoke immediately or must first resolve something it does
/// not yet have (§11's pending state).
///
/// `id` is what actions deduplicate by (§4.3: "two capabilities may both
/// offer copy; one card appears") — it must be stable across independent
/// bids for the same conceptual action, so it is a plain comparable
/// value meant for equality, not display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub id: ActionId,
    pub label: String,
    pub glyph: String,
    pub performer: Performer,
    /// What must be true of the world before this action may be offered
    /// or invoked (§6.1, §11.1). `None` for an action whose premise is
    /// about shape, not the world (§11.1: FileAdapter's copy and delete
    /// stay silent rather than declaring themselves — their premise, if
    /// any, is already checked by the facet match `Adapter::actions`
    /// itself performs) — such an action is offered unconditionally by
    /// this checkpoint's own logic, never by a premise that always
    /// answers true.
    pub premise: Option<PremiseRequest>,
    /// What this action needs before it may be invoked, beyond its
    /// subject (§11.3). `None` means §11.3's "Nothing" row: activating
    /// this action invokes it directly. `Some` means Core must resolve
    /// the named requirement first; only Core acts on it (§11.3: "the
    /// Adapter never names the source").
    pub argument: Option<ArgumentRequirement>,
}

/// Core or session behaviour presented as a selectable card: Back,
/// Confirm, Cancel, Retry, Load More (§3.3). The same
/// four fields `Action` carries, and `performer` for the same reason:
/// activation (§4.2) reads what a card declares its effect to be,
/// uniformly across Items, Actions and Controls, and never reads `id` to
/// find out. Declared by Core (§3.3, §4.2) rather than an Adapter — a
/// Control is Core's own behaviour, not a capability's — which is the
/// one thing that distinguishes it from an Action here; the shape is
/// otherwise identical because both are activatable the same way.
///
/// `default_cursor_eligible` is a fifth field with no counterpart on
/// `Action`, because only a Control has ever needed to decline it: §10.6
/// already splits ordering into placement (where a card sits) and
/// survival (whether it remains under a narrowing query) as separate
/// properties a card may want independently; this is the third such
/// property, and it is declared the same way — by the card's own author,
/// not inferred from what role produced the card. Back declares `false`,
/// so a person landing fresh on a Layer is not sitting on a null
/// gesture; a future Control that wants to be a default target sets it
/// `true` without Core needing to special-case which Control it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    pub id: ControlId,
    pub label: String,
    pub glyph: String,
    pub performer: Performer,
    /// Semantic emphasis declared by the Control and realised by a
    /// Frontend's theme (§10.3). It carries no colour or geometry.
    pub emphasis: ControlEmphasis,
    pub default_cursor_eligible: bool,
    /// Whether this Control is addressable through a sigil vocabulary.
    /// Layer-authored Controls, such as spatial Back, remain available only
    /// where their Layer authors them (§9.1, §12).
    pub sigil_addressable: bool,
}

/// A Control's semantic emphasis (§10.3). The Frontend decides how, or
/// whether, its medium distinguishes these meanings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControlEmphasis {
    #[default]
    Normal,
    Destructive,
}

/// How a selectable thing presents once committed into the Entry (§12.3,
/// §12.4) — its own type, not `CardSpec`. A card's Selection View
/// presentation and its Entry presentation are different questions: a
/// directory's list row and the token it leaves behind after Enter can
/// change independently, and coupling them would mean a Provider could
/// not adjust one without silently moving the other.
///
/// No colour, no styling, no separator (§10.3): those are a Frontend's
/// theme, and a terminal and a graphical surface will render the same
/// token differently. Core stores and forwards this unexamined — it does
/// not construct a separator, read `label`, or branch on `kind`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedToken {
    /// What was committed (§3.3): an Item's key today (drilling into a
    /// container); an Action's key once an action can commit (not built).
    /// Not an `ItemId` alone — §3.3 names three selectable roles, and a
    /// mechanism keyed to one would silently exclude the other two.
    pub key: CardKey,
    /// Semantic only, the same sense as an Item's presentation hints
    /// (§3.2): text a Frontend may render, never a formatting decision.
    pub label: String,
    pub glyph: String,
    pub kind: CommittedTokenKind,
}

/// What position in the Entry's grammar produced a token (§12.3), so a
/// Frontend can render a container token distinctly from an action token
/// without Core ever branching on it — that branch belongs entirely to
/// the Frontend's theme (§10.3). Closed, on the same footing as
/// `LayerKind` (§9.1's "Layer is a closed set" decision): only Core's
/// fixed grammar can introduce a new position a token might occupy, so
/// this vocabulary lives here rather than open to whatever a Provider or
/// Adapter feels like naming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommittedTokenKind {
    /// A scope position committed by drilling into a container (§8.2,
    /// §9.1's `CoreEffect::EnterContainer`).
    Container,
    /// An action position committed by an Adapter (§12.3's action
    /// position). Nothing constructs this yet — declared now so the type
    /// does not have to widen later to admit the role §12.3 already
    /// names.
    Action,
    /// A request Modifier completed with Tab (§12). Its identity remains in
    /// the token's `CardKey` for Core to forward to Providers on this Layer.
    Modifier,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_with_invalid_utf8_survives_round_trip_through_the_attribute_unchanged() {
        use std::os::unix::ffi::OsStrExt;

        // Invalid UTF-8, built as raw bytes rather than typed as a Rust
        // string literal (which must be valid UTF-8): 0x66 0x6f 0x80 0x6f
        // is "fo<lone continuation byte>o" — not a file this test ever
        // creates, just bytes `Attribute::Path` must not alter.
        let raw_bytes: &[u8] = &[0x66, 0x6f, 0x80, 0x6f];

        let original = PathBuf::from(std::ffi::OsStr::from_bytes(raw_bytes));
        let attribute = Attribute::Path(original.clone());

        let Attribute::Path(round_tripped) = attribute else {
            panic!("expected Attribute::Path");
        };
        assert_eq!(round_tripped, original);
        assert_eq!(round_tripped.as_os_str().as_bytes(), raw_bytes);
    }

    #[test]
    fn byte_sequences_differing_only_in_an_invalid_byte_produce_different_identities() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        // "fo<byte>o" with two different, both-invalid continuation
        // bytes. A lossy conversion maps both to the same replacement
        // character ("fo\u{FFFD}o"), which is exactly the collision
        // ItemId exists to prevent.
        let a = OsStr::from_bytes(&[0x66, 0x6f, 0x80, 0x6f]);
        let b = OsStr::from_bytes(&[0x66, 0x6f, 0x81, 0x6f]);
        assert_eq!(
            String::from_utf8_lossy(a.as_bytes()),
            String::from_utf8_lossy(b.as_bytes()),
            "the test fixture should collide under a lossy string conversion"
        );

        assert_ne!(ItemId::from_os_str(a), ItemId::from_os_str(b));
    }

    #[test]
    fn an_identity_built_from_a_str_round_trips_through_an_os_str_identity() {
        // Nothing hands the bytes back out as a String (by design), so
        // "round-trips" is checked the only way available: the same
        // text, built through either constructor, must compare equal.
        let text = "/home/marcus/notes.md";
        let via_str = ItemId::from_str(text);
        let via_os_str = ItemId::from_os_str(std::ffi::OsStr::new(text));
        assert_eq!(via_str, via_os_str);
    }

    #[test]
    fn debug_output_is_readable_for_an_ordinary_path() {
        let identity = ItemId::from_str("/home/marcus/notes.md");
        assert_eq!(format!("{identity:?}"), "ItemId(\"/home/marcus/notes.md\")");
    }

    #[test]
    fn an_item_id_and_an_action_id_with_identical_bytes_produce_different_card_keys() {
        let item_key = CardKey::Item(ItemId::from_str("copy"));
        let action_key = CardKey::Action(ActionId::from_str("copy"));
        assert_ne!(item_key, action_key);
    }
}
