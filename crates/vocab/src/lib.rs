//! The §3 primitives, as plain types. No behaviour.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// A path as the bytes it is. A Linux file name is not text, and JSON, like
/// `serde`'s own `PathBuf`, would refuse one that is not valid UTF-8: a file
/// called anything at all must still be able to have its picture shown.
mod path_bytes {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    pub fn serialize<S: serde::Serializer>(path: &Path, s: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(path.as_os_str().as_bytes(), s)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<PathBuf, D::Error> {
        let bytes: Vec<u8> = serde::Deserialize::deserialize(d)?;
        Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
    }
}

mod pending;
pub use pending::PendingValues;
mod conditions;
pub use conditions::{Conditions, Integers, Order, Predicate, Subject, Superseded, Words};
mod key;
pub use key::{Key, KeyCode, Modifiers, NamedKey};
mod registry;
pub use registry::{
    AttributeShape, FacetContract, Registrations, Registry, RegistryError, ScopeCard,
};

/// A facet name (§3.2). Facets are registered at runtime by whoever needs
/// them first — a Provider or an Adapter — so this is a newtype over a
/// name, not a closed enum. The vocabulary of facets does not belong here.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Facet(pub String);

/// A request name (§4.2, §6.1). Integrators register the names they serve
/// or probe when Core loads, so this stays open to new Integrators without
/// permitting an undeclared request to be routed.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RequestKind(pub String);

/// An Integrator-owned live-value name (§6.2, §10.5). Core never interprets
/// what it names.
///
/// A name is a **family** and, for a family with one live value for each thing
/// the machine has, **members** that say which: `system.temp/hwmon3/temp1` is
/// the family `system.temp` and the members `hwmon3` and `temp1`. A fixed name
/// (`system.memory`) is a family with none. Core validates a fixed name against
/// what Integrators declared when it loaded, and a member name by asking the
/// Integrator that owns the family, since which members exist is not known at
/// load and changes while it runs (a device is plugged in).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct SubscriptionName(pub String);

impl SubscriptionName {
    /// The name of one member of a family: `of("system.net", ["eth0"])`. A
    /// member that cannot be told apart from its neighbours in the name (it is
    /// empty, or holds `/`) is refused, so a name built here always parses
    /// back to what built it.
    pub fn of<'a>(
        family: &str,
        members: impl IntoIterator<Item = &'a str>,
    ) -> Option<SubscriptionName> {
        let mut name = family.to_string();
        for member in members {
            if !Self::plain(member) {
                return None;
            }
            name.push('/');
            name.push_str(member);
        }
        Self::plain_family(family).then_some(SubscriptionName(name))
    }

    /// What is before the first `/`.
    pub fn family(&self) -> &str {
        self.0.split('/').next().unwrap_or_default()
    }

    /// What is after it, one for each `/`.
    pub fn members(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').skip(1)
    }

    /// Whether this is made only of a family and members that each are a plain
    /// name. A name that is not is never served: members arrive from outside
    /// and are joined to a directory, so `..` and an empty member must not get
    /// as far as the Integrator.
    pub fn is_well_formed(&self) -> bool {
        Self::plain_family(self.family()) && self.members().all(Self::plain)
    }

    /// One path component and nothing cleverer.
    fn plain(member: &str) -> bool {
        !member.is_empty()
            && member != "."
            && member != ".."
            && !member.contains(['/', '\0'])
            && !member.chars().any(char::is_control)
    }

    fn plain_family(family: &str) -> bool {
        Self::plain(family) && !family.contains(char::is_whitespace)
    }
}

/// How a Provider permits an event-driven result set to be placed (§7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveOrdering {
    Stable,
    Volatile,
}

/// A Provider's declaration that its results re-run on a named Integrator
/// subscription (§7.1). Core validates the opaque subscription name at
/// construction and owns the resulting lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveResultSet {
    /// The section that holds the lease, which lives while it is shown. `None`
    /// declares the whole listing live: the Selection View holds the lease for
    /// as long as this Provider contributes to the listing, so it can wake
    /// from empty and needs no heading of its own (§7.1, §6.2).
    pub section: Option<SectionId>,
    pub subscription: SubscriptionName,
    pub ordering: LiveOrdering,
}

/// A Provider-owned section identity (§9.2). Core compares this opaque value
/// to place sections, while the Provider uses it to assign its own cards.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SectionId(pub String);

/// A Provider's registered domain name (§8, §12). Core uses this identity to
/// route scope addressing; Providers do not interpret it as a query Modifier.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScopeName(pub String);

/// A named group of cards (§9.2). Placement is deliberately absent: Core
/// resolves the sequence of sections (§10.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub id: SectionId,
    pub heading: String,
    /// This section's query policy (§9.2). Sections arrange what is browsed;
    /// a typed query merges its matches into one ranked list unless the
    /// section declares that it stays.
    pub holds_in_search: bool,
}

/// A Card slot whose static fallback is live-bound (§10.5).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum CardSlot {
    Glyph,
    Primary,
    Marker(usize),
    Supporting(usize),
    /// A gauge's value (see [`Gauges`]): a meter's fill, a series' samples
    /// or a status' level, in the text form each documents.
    Meter,
    Series,
    Status,
}

/// What a card shows beyond words: a bar, a graph, a state. Each is
/// enrichment over a marker that already says the same thing in text, named
/// by its `text` index into the card's markers, so a Frontend with no bars
/// or graphs still shows everything (§10.4). A gauge naming a marker the
/// card does not have is dropped by Core rather than half-shown.
///
/// Values are fixed point, in thousandths (0 to 1000), so cards stay
/// comparable and nothing here is a float.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Gauges {
    /// A bar filled to a fraction (§10.2's progress accessory).
    pub meter: Option<Meter>,
    /// A graph of recent values, oldest first (§10.2's graph visual).
    pub series: Option<Series>,
    /// A state, as a tint on the card.
    pub status: Option<Status>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Meter {
    /// How full, in thousandths. Bound as a decimal integer: `370`.
    pub permille: u16,
    /// Which marker says it in words.
    pub text: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Series {
    /// Recent values in thousandths, oldest first. Bound as comma-separated
    /// decimal integers: `100,400,370`. Their count never sets the card's
    /// shape; `prominence` does (§10.5).
    pub samples: Vec<u16>,
    pub prominence: VisualProminence,
    pub text: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Status {
    /// Bound as the level's name: `warning`.
    pub level: StatusLevel,
    pub text: usize,
}

/// How a thing is doing, in a closed set the theme gives one tint each. The
/// meaning is the author's: a stopped game is `Inactive`, a hot chip
/// `Critical`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StatusLevel {
    Good,
    Active,
    Warning,
    Critical,
    Inactive,
}

/// The most samples a series keeps; more are dropped from the old end.
pub const MAX_SAMPLES: usize = 240;

impl StatusLevel {
    pub fn name(self) -> &'static str {
        match self {
            Self::Good => "good",
            Self::Active => "active",
            Self::Warning => "warning",
            Self::Critical => "critical",
            Self::Inactive => "inactive",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::Good,
            Self::Active,
            Self::Warning,
            Self::Critical,
            Self::Inactive,
        ]
        .into_iter()
        .find(|level| level.name() == name)
    }
}

/// A thousandths value, as bound: a whole number, no more than 1000.
pub fn parse_permille(text: &str) -> Option<u16> {
    text.trim()
        .parse::<u16>()
        .ok()
        .filter(|value| *value <= 1000)
}

/// A series, as bound: `100,400,370`. Any value that is not a thousandths
/// value makes the whole thing unusable, since a graph with a gap in it
/// would say something false. The newest `MAX_SAMPLES` are kept.
pub fn parse_samples(text: &str) -> Option<Vec<u16>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    let mut samples = text
        .split(',')
        .map(parse_permille)
        .collect::<Option<Vec<_>>>()?;
    if samples.len() > MAX_SAMPLES {
        samples.drain(..samples.len() - MAX_SAMPLES);
    }
    Some(samples)
}

impl Gauges {
    /// These gauges, less any whose `text` marker the card does not have.
    pub fn within(self, markers: usize) -> Self {
        Self {
            meter: self.meter.filter(|meter| meter.text < markers),
            series: self.series.filter(|series| series.text < markers),
            status: self.status.filter(|status| status.text < markers),
        }
    }
}

/// Declares that `slot` is updated by `subscription`; its CardSpec field
/// remains the static fallback required by §10.5.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct BoundSlot {
    pub slot: CardSlot,
    pub subscription: SubscriptionName,
    /// The Integrator-owned field within `subscription` that supplies this
    /// display-ready value. Core compares it but never interprets it (§6.2).
    pub field: String,
}

/// A named prominence for a panel visual (§10.3). The Frontend decides the
/// actual geometry; authors never provide a size or fraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VisualProminence {
    Accessory,
    Prominent,
    Dominant,
}

/// One display value in a context panel. `value` is always the text-safe
/// fallback; the optional binding may replace it while its region holds a
/// lease (§6.2, §10.4, §10.5).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PanelValue {
    pub value: String,
    pub binding: Option<PanelBinding>,
}

/// An Integrator-owned live value used by a panel field.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct PanelBinding {
    pub subscription: SubscriptionName,
    pub field: String,
}

/// Optional text-safe visual enrichment for a context panel.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PanelVisual {
    /// The text form, and what stands in while there is no picture (§10.4).
    pub glyph: String,
    pub prominence: VisualProminence,
    /// An image file's path, empty while there is none. It may be bound; the
    /// space it takes follows from this declaration, not from it (§10.5).
    pub image: PanelValue,
    /// A window of the user's session this panel is the picture of, by the
    /// window system's own name for it. A Frontend that can show a window shows
    /// it, live and only while the panel is open; one that cannot shows the glyph
    /// and the heading, which are the same facts in words (§10.4). It is a name
    /// and never pixels: nothing in a Frontend's input carries a screenshot.
    #[serde(default)]
    pub window: Option<String>,
    /// Several windows laid out as they are on their screen: a picture of a
    /// workspace. Names and places, never pixels, under the same rules as
    /// `window`. The words for it are the panel's fields.
    #[serde(default)]
    pub arrangement: Option<Arrangement>,
}

/// Windows placed within an area of `width` by `height`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Arrangement {
    pub width: i32,
    pub height: i32,
    pub tiles: Vec<Tile>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Tile {
    /// The window system's own name for the window.
    pub window: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// One labeled context-panel field. There is no panel layout or subdivision;
/// fields are an ordered semantic list (§9.4).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PanelField {
    pub label: String,
    pub value: PanelValue,
    /// How far along `value` says things are, from `0` to `1`, for a Frontend
    /// that can draw it. `value` remains the text form (§10.4).
    pub progress: Option<PanelValue>,
}

/// One labelled fact a Provider states about an Item it emitted, for the Layer
/// that opens on it (§9.4, §13.1). The Provider formats it: Core does not know
/// that `245` seconds is `4:05`, and a unit is the Provider's to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub label: String,
    pub value: String,
}

/// A context panel declaration (§9.4). Its heading is the complete required
/// floor; visual and fields are optional enrichment.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PanelSpec {
    pub heading: PanelValue,
    pub visual: Option<PanelVisual>,
    pub fields: Vec<PanelField>,
}

/// A context panel after Core has applied any visible live values.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PresentedPanel {
    pub spec: PanelSpec,
    /// The heading is still its declared fallback, awaiting the first
    /// subscription answer (§9.4). A real answer may have identical text.
    #[serde(default)]
    pub heading_pending: bool,
    pub bound_unavailable: BTreeMap<String, Unavailable>,
}

/// A bound display value delivered by an Integrator (§6.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindValue {
    pub lease: Lease,
    pub field: String,
    pub value: Result<String, Unavailable>,
}

/// The one cross-thread event type (§6.2). An event either updates a bound
/// value or invalidates a section-held query; neither carries items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegratorEvent {
    BindValue(BindValue),
    /// A coalesced delivery of the same bound values (§6.2).
    Latest(PendingValues),
    Invalidate(Lease),
}

/// A card's Visual slot (§10.2): enrichment shown beside its glyph, which
/// remains its text form (§10.4). The prominence is declared and the Frontend
/// decides what that means in its medium (§10.3).
///
/// The image is where the file is *or will be*: a card whose picture is still
/// being fetched declares it anyway, is shown at once in its final shape, and
/// the Frontend fills the well when the file lands (§10.5). The Provider's
/// Integrator says when, through a lease the listing holds (§6.2).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CardVisual {
    #[serde(with = "path_bytes")]
    pub image: std::path::PathBuf,
    pub prominence: VisualProminence,
    /// A small identity image paired with the main visual (§10.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<CardBadge>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CardBadge {
    #[serde(with = "path_bytes")]
    pub image: std::path::PathBuf,
}

/// Presentation hints (§3.2, §9). Glyph and primary satisfy §10.2's
/// required floor; supporting lines are opaque Provider-formatted text.
#[derive(Debug, Clone, Default)]
pub struct PresentationHints {
    pub glyph: String,
    pub primary: String,
    /// Short accessories on the primary line (§10.2).
    pub trailing: Vec<String>,
    /// Further lines. Their count and the visual give a card its shape, so
    /// both are declared eagerly and never change once shown (§10.5).
    pub supporting: Vec<String>,
    pub visual: Option<CardVisual>,
    pub gauges: Gauges,
    pub bound_slots: Vec<BoundSlot>,
    /// Where a supporting line quotes the text a search matched, if one does
    /// (a content search's line from a file).
    pub found_in: Option<FoundIn>,
}

/// A supporting line that quotes what was found, and the byte at which the
/// quotation starts: what is before it (a line number) was not searched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoundIn {
    pub line: usize,
    pub from: usize,
}

/// A Card in semantic form, before any Frontend has realised it (§10.2).
/// Glyph and Primary satisfy §10.2's required floor. Supporting is already
/// formatted text supplied by the card author; Frontends decide whether and
/// how their medium renders it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CardSpec {
    pub glyph: String,
    pub primary: String,
    /// Byte ranges of `primary` where the typed text was found, in order.
    /// Enrichment only: `primary` is the text form, complete without them
    /// (§10.4). Empty when nothing was typed or the slot is bound, since a
    /// bound value is not what was searched.
    pub primary_matches: Vec<std::ops::Range<usize>>,
    /// The same for a supporting line that quotes what was found: its index,
    /// and the byte ranges within that line. Enrichment only (§10.4).
    pub supporting_matches: Vec<(usize, std::ops::Range<usize>)>,
    /// The Trailing slot (§10.2): the author's accessories, then any Core
    /// adds from what it alone knows, such as which domain answered.
    pub markers: Vec<String>,
    pub supporting: Vec<String>,
    pub visual: Option<CardVisual>,
    pub gauges: Gauges,
    /// Bound slots retain their static fallback in the fields above (§10.5).
    pub bound_slots: Vec<BoundSlot>,
    /// Reasons for bound slots currently displaying their declared fallback.
    pub bound_unavailable: BTreeMap<CardSlot, Unavailable>,
}

/// One card as Core hands it to a Frontend (§2, §4): the CardSpec itself,
/// plus whether Core's Cursor is on it and whether Core's Selection
/// contains it. Core resolves both flags rather than requiring the
/// Frontend to derive state it does not own.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PresentedCard {
    /// The surface element that owns any lease this card declares (§6.2).
    pub key: CardKey,
    pub spec: CardSpec,
    /// Core's Cursor is on this card (§2). Exactly one card in a non-empty
    /// presentation has this set, never more (§4.4).
    pub cursor: bool,
    /// This card is a member of Core's Selection (§2), independently of
    /// `cursor` (§4.4).
    pub selected: bool,
    /// Why this card cannot currently be activated (§11.5).
    pub unavailable: Option<Unavailable>,
}

/// One section after Core has placed it (§9.2, §10.6). `heading: None` is
/// the implicit default section for cards no Provider assigned.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PresentedSection {
    pub heading: Option<String>,
    pub cards: Vec<PresentedCard>,
    /// A provider search failure, distinct from an empty successful search.
    pub unavailable: Option<Unavailable>,
}

/// The Entry as Core hands it to a Frontend (§12.3): the parse state, not
/// a bare string. Core holds these pieces for a single presentation, so a
/// borrowed view avoids copying them across the role boundary.
pub struct EntryView<'a> {
    pub tokens: &'a [CommittedToken],
    /// How many of the leading tokens are pinned: the session began with
    /// them, so they are what it is rather than something typed. They are
    /// not removed by Backspace and Escape beneath them exits, and a
    /// Frontend should show them as the mode, not as a chip to clear.
    pub pinned: usize,
    pub tail: &'a str,
    /// The text cursor's byte offset within `tail` (§1.1, §12.3).
    pub text_cursor: usize,
    /// The pending completion slot's ghost text (§12.2), if any.
    pub ghost: Option<&'a str>,
    /// What an empty entry is waiting for, when it is not a query.
    pub placeholder: Option<&'a str>,
    /// What the search is still waiting for, as text a Frontend may show
    /// trailing the query (`searching YouTube…`). It is the third state beside
    /// a list with something in it and one that is empty: an answer that has
    /// not arrived is not an answer of nothing (§5.10, §7.1). It lives in the
    /// bar and not among the cards, so it never moves one (§5.12).
    pub busy: Option<&'a str>,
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
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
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

    /// The bytes to write into the usage record (§10.6), so that a later
    /// session can compare them. Not for reading.
    pub fn recorded(&self) -> &[u8] {
        &self.0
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
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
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
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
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
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct ModifierId(Vec<u8>);

impl ModifierId {
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(value: &str) -> Self {
        Self(value.as_bytes().to_vec())
    }

    /// This identity carrying a typed value: the Modifier a person completed
    /// as `#size(>10MB)`. The value rides inside the identity, so Core still
    /// forwards one opaque thing and no Provider signature changes (§4.2);
    /// NUL separates the two because no Modifier name contains one.
    pub fn with_value(&self, value: &Value) -> Self {
        let mut bytes = self.0.clone();
        bytes.push(0);
        bytes.extend(value.encode().into_bytes());
        Self(bytes)
    }

    /// One card standing for the same request offered by several Providers
    /// (§10.1). It is Core's identity, never a Provider's: it names which
    /// Provider authored which of its own identities, so that Core can hand
    /// each one only what it declared. Self-describing, so a committed token
    /// keeps its meaning however Core's candidates change afterwards.
    pub fn joint(members: &[(usize, ModifierId)]) -> Self {
        let mut members = members.to_vec();
        members.sort();
        let mut bytes = vec![JOINT];
        for (author, id) in members {
            bytes.extend(author.to_string().into_bytes());
            bytes.push(MEMBER_SEPARATOR);
            bytes.extend(id.0);
            bytes.push(MEMBER_END);
        }
        Self(bytes)
    }

    /// The Providers' own identities inside a joint one, with who authored
    /// each. `None` for an identity that is not joint.
    pub fn members(&self) -> Option<Vec<(usize, ModifierId)>> {
        let rest = self.0.strip_prefix(&[JOINT])?;
        rest.split(|byte| *byte == MEMBER_END)
            .filter(|member| !member.is_empty())
            .map(|member| {
                let at = member.iter().position(|byte| *byte == MEMBER_SEPARATOR)?;
                let author = std::str::from_utf8(&member[..at]).ok()?.parse().ok()?;
                Some((author, Self(member[at + 1..].to_vec())))
            })
            .collect()
    }

    /// The declared identity and the value it carries, if it carries one. The
    /// declaring Provider calls this on the identities it is handed.
    pub fn split_value(&self) -> Option<(ModifierId, Value)> {
        if self.0.first() == Some(&JOINT) {
            return None;
        }
        let at = self.0.iter().position(|byte| *byte == 0)?;
        let value = Value::decode(std::str::from_utf8(&self.0[at + 1..]).ok()?)?;
        Some((Self(self.0[..at].to_vec()), value))
    }
}

/// Control bytes that frame a joint identity. No Provider identity holds one:
/// they are built from text with `from_str`.
const JOINT: u8 = 1;
const MEMBER_SEPARATOR: u8 = 2;
const MEMBER_END: u8 = 3;

/// The kinds of value a Modifier or Action may require (§11.3). Closed, as
/// §3.2's attribute shapes are: a kind is a shared vocabulary that a
/// requirer and a Provider of it must agree on, so it is not open to whatever
/// a role feels like naming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    /// A number of bytes.
    Size,
    /// How long ago: a number of seconds, measured back from now by whoever
    /// consumes it. Keeping it relative keeps the clock out of parsing.
    Age,
    /// A whole number with no unit to spell: a tempo, a rating, a count. The
    /// kind a Provider reaches for when its quantity is not a size or an age,
    /// so a new attribute needs no new kind in this crate. Which attribute and
    /// in what unit is the declaring Modifier's (`Meaning::Within`), not the
    /// value's.
    Number,
}

impl ValueKind {
    fn name(self) -> &'static str {
        match self {
            ValueKind::Size => "size",
            ValueKind::Age => "age",
            ValueKind::Number => "number",
        }
    }
}

/// How much of a quantity is asked for: one side of a number, a stretch
/// between two, any of a few, or none of what another choice names. These
/// compose into one set of integers (`Choice::integers`), so a requirer says
/// `#size(!10kB..1MB)` and the Provider that consumes it handles it the same
/// as `#size(>1MB)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Above(u64),
    Below(u64),
    /// Both ends included.
    Between(u64, u64),
    OneOf(Vec<u64>),
    Not(Box<Choice>),
}

impl Choice {
    /// The integers this asks for.
    pub fn integers(&self) -> Integers {
        // Amounts past what an i64 holds are clamped: nothing measured is that
        // large, and a clamp is a smaller lie than a wrap.
        let clamp = |amount: u64| i64::try_from(amount).unwrap_or(i64::MAX);
        match self {
            Choice::Above(amount) => Integers::above(clamp(*amount)),
            Choice::Below(amount) => Integers::below(clamp(*amount)),
            Choice::Between(low, high) => Integers::between(clamp(*low), clamp(*high)),
            Choice::OneOf(amounts) => Integers::one_of(amounts.iter().map(|amount| clamp(*amount))),
            Choice::Not(inner) => inner.integers().complement(),
        }
    }

    fn encode(&self) -> String {
        match self {
            Choice::Above(amount) => format!(">{amount}"),
            Choice::Below(amount) => format!("<{amount}"),
            Choice::Between(low, high) => format!(":{low}..{high}"),
            Choice::OneOf(amounts) => format!(
                "={}",
                amounts
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            Choice::Not(inner) => format!("!{}", inner.encode()),
        }
    }

    fn decode(text: &str) -> Option<Self> {
        let mut characters = text.chars();
        let rest = characters.as_str().get(1..)?;
        match characters.next()? {
            '>' => Some(Choice::Above(rest.parse().ok()?)),
            '<' => Some(Choice::Below(rest.parse().ok()?)),
            ':' => {
                let (low, high) = rest.split_once("..")?;
                Some(Choice::Between(low.parse().ok()?, high.parse().ok()?))
            }
            '=' => Some(Choice::OneOf(
                rest.split(',')
                    .map(|amount| amount.parse().ok())
                    .collect::<Option<_>>()?,
            )),
            '!' => Some(Choice::Not(Box::new(Choice::decode(rest)?))),
            _ => None,
        }
    }
}

/// A typed value, structured so the role that receives it never parses text.
/// Integers only, for the reasons in `docs/notes/attribute-value-kinds.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    pub kind: ValueKind,
    pub choice: Choice,
}

impl Value {
    pub fn new(kind: ValueKind, choice: Choice) -> Self {
        Self { kind, choice }
    }

    /// The integers this asks for, as a test on the attribute it measures.
    /// An Age is *how long ago*, so it is reflected about `now` into when:
    /// the one place a clock is read on behalf of a value, and it is the
    /// caller's, never the parser's.
    pub fn integers_at(&self, now: i64) -> Integers {
        let asked = self.choice.integers();
        match self.kind {
            ValueKind::Size | ValueKind::Number => asked,
            ValueKind::Age => asked.reflected(now),
        }
    }

    fn encode(&self) -> String {
        format!("{}{}", self.kind.name(), self.choice.encode())
    }

    fn decode(text: &str) -> Option<Self> {
        let at = text.find(['>', '<', ':', '=', '!'])?;
        let kind = match &text[..at] {
            "size" => ValueKind::Size,
            "age" => ValueKind::Age,
            "number" => ValueKind::Number,
            _ => return None,
        };
        Some(Self {
            kind,
            choice: Choice::decode(&text[at..])?,
        })
    }
}

/// What a Modifier *means*, declared as data so that Core can compose it with
/// every other Modifier and evaluate it, instead of forwarding an identity that
/// only its author understands (§4.2). A Modifier that carries one is
/// *declarative*; one that does not is domain logic and stays opaque.
///
/// Names here are open and kinds are closed (§3.2): a Provider names its own
/// facet or attribute, and nothing in Core knows any of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meaning {
    /// The facet is present, or absent.
    Facet { facet: Facet, present: bool },
    /// The attribute, in `unit`, is within the typed value. Needs
    /// `Modifier::taking` to say what kind of value.
    Within {
        attribute: AttributeName,
        unit: Unit,
    },
    /// The text attribute is this word. Several of these over one attribute
    /// mean *any of them*, because a thing has one value (`#gpu #cpu`).
    Is {
        attribute: AttributeName,
        word: String,
    },
    /// Results are ordered by the attribute.
    Order { by: AttributeName, descending: bool },
}

/// One way to finish what was typed as a value's text: the text it replaces
/// the argument with, and what that text means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueCandidate {
    pub text: String,
    pub value: Value,
    /// What the value means in plain words (`over 10 kB`, `older than 2
    /// weeks`), for the card and the chip to show in place of the typed form.
    /// The Provider of the kind owns this, since only it knows how a Size or an
    /// Age is spoken (§10.4).
    pub meaning: String,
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
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum CardKey {
    Item(ItemId),
    Action(ActionId),
    Control(ControlId),
    Modifier(ModifierId),
}

/// The surface element that owns an Integrator subscription lease (§6.2).
/// The context panel is a region, deliberately distinct from selectable cards.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeaseElement {
    Card(CardKey),
    ContextPanel,
    Section(SectionId),
    /// The Selection View (§9.3), for a Provider whose whole listing is live
    /// (§7.1). A region, like the context panel, not a Layer or a Scope.
    SelectionView,
}

/// One surface-owned Integrator subscription lease (§6.2), never Layer- or
/// Scope-owned.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lease {
    pub element: LeaseElement,
    pub subscription: SubscriptionName,
}

/// A declarative request transformation proposed by a role (§4.2, §10.1).
/// Its identity is opaque to Core; glyph and label satisfy the Card floor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Modifier {
    pub id: ModifierId,
    /// The form typed to name it, sigil included (`#lua`): what completion
    /// and matching work on, and the text form of the Modifier (§10.4).
    pub label: String,
    pub glyph: String,
    /// What it is called once committed, listed or shown as a chip, in the
    /// plain form it means (`type:lua`). Without one, the typed form less its
    /// sigil stands in.
    pub title: Option<String>,
    /// A line on what it does, shown beside the typed form when it is
    /// offered.
    pub detail: Option<String>,
    /// The kind of value this Modifier needs in parentheses after its name
    /// (§12, §11.3). It never names who supplies it: Core routes to whichever
    /// Provider serves that kind, as it does for a selection requirement.
    pub argument: Option<ValueKind>,
    /// What it means as data, when it can be said that way (`Meaning`). Core
    /// composes and evaluates these for every Provider; without one the
    /// Modifier is opaque and its author alone interprets it.
    pub means: Option<Meaning>,
}

impl Modifier {
    pub fn new(id: ModifierId, label: &str, glyph: &str) -> Self {
        Self {
            id,
            label: label.to_string(),
            glyph: glyph.to_string(),
            title: None,
            detail: None,
            argument: None,
            means: None,
        }
    }

    /// Declares what this Modifier means, so that Core evaluates it.
    pub fn meaning(mut self, means: Meaning) -> Self {
        self.means = Some(means);
        self
    }

    pub fn taking(mut self, kind: ValueKind) -> Self {
        self.argument = Some(kind);
        self
    }

    pub fn titled(mut self, title: &str) -> Self {
        self.title = Some(title.to_string());
        self
    }

    pub fn about(mut self, detail: &str) -> Self {
        self.detail = Some(detail.to_string());
        self
    }

    /// The name a committed chip or a listing shows.
    pub fn name(&self) -> &str {
        self.title
            .as_deref()
            .unwrap_or_else(|| self.label.strip_prefix(['#', '@']).unwrap_or(&self.label))
    }
}

/// An addressable thing (§3, §3.2). Carries no actions and no styling.
///
/// Seven things, and conflating any two of them is the failure §3.2 exists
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
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The field is private so only this crate can construct one from a
    /// bare string; a role registering an attribute name still needs to
    /// name it, so a public constructor is required for the registration
    /// mechanism (§3.2) to compile outside this crate.
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

/// An open, registered relation vocabulary name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RelationName(String);

impl RelationName {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }
}

/// An inert edge a Provider offers on an Item (§3.0). Core validates the name
/// and asks the offering Provider to resolve it only while presenting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationOffer {
    pub name: RelationName,
    pub label: String,
    /// The answer changes while the Item stays the same, so it is asked for
    /// each time and never kept: what is on a workspace, not what a
    /// repository is.
    pub volatile: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unit(String);

impl Unit {
    pub fn new(unit: impl Into<String>) -> Self {
        Self(unit.into())
    }
}

/// A named value about an Item, whether or not anything acts on it.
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
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Unavailable {
    NotInstalled,
    NotRunning,
    Disabled,
    TimedOut,
    Failed,
    NotApplicable,
}

/// What a false premise says about the action (§11.1). This is separate
/// from `Unavailable`: a false premise may mean the action does not apply,
/// or that it applies but cannot run in the current world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PremiseFailure {
    NotRelevant,
    Unavailable,
}

impl Unavailable {
    /// The text-safe form every Frontend can render (§10.4, §11.5).
    pub fn text(&self) -> &'static str {
        match self {
            Self::NotInstalled => "not installed",
            Self::NotRunning => "not running",
            Self::Disabled => "disabled",
            Self::TimedOut => "timed out",
            Self::Failed => "failed",
            Self::NotApplicable => "not applicable",
        }
    }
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
    /// Nothing was done: something must be unlocked first (§11.3). Core asks
    /// for the secret and invokes the action again with it.
    NeedsSecret(SecretPrompt),
    /// The action succeeded, and what it changed is in a window of one of
    /// these applications that was already open, so nothing else will bring
    /// it forward. The identities are the ones windows declare for
    /// themselves (§11).
    ShownIn(Vec<String>),
    /// The action succeeded and produced this text, which belongs on the
    /// clipboard. Core asks for that, as it asks for a window to be raised:
    /// whoever produced the text does not reach the clipboard itself (§5.1).
    Copy(String),
    /// The action produced an address to open. Core routes it to the usual
    /// URL handler (§11), so its producer needn't know about the browser.
    OpenUrl(String),
}

/// What Core asks, of whoever manages windows, after `Outcome::ShownIn`:
/// focus the most recently used window of any of these applications. It lives
/// here rather than with other requests because Core is who makes it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RaiseApplicationRequest {
    pub applications: Vec<String>,
}

/// Put `text` on the clipboard. Here, like the request above, because Core
/// makes it too (after [`Outcome::Copy`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CopyTextRequest {
    pub text: String,
}

/// A rectangle in a compositor's logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// The window the session was invoked from (§8.3).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Attachment {
    /// Opaque to everyone but the Integrator that issued it.
    pub window: String,
    /// The application identity the window declares for itself.
    pub application: String,
    /// Where the window is on its output.
    pub area: Area,
    /// That output's size.
    pub output: (i32, i32),
}

/// What Core asks, of whoever manages windows, when an invocation attaches
/// (§8.3). The answer is an `Option<Attachment>`: there may be no window.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AttachmentRequest;

/// What is being asked for, in the words of the Integrator that is locked
/// out: only it knows what the secret opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecretPrompt {
    /// What giving it does, as a heading.
    pub purpose: &'static str,
    /// What to type.
    pub secret: &'static str,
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
/// A comparable value supplied with an opaque premise payload. Adapters build
/// it from their concrete request before erasing that request, so Core can
/// cache premise answers by request value (§6.2) without inspecting payloads.
pub struct PremiseCacheKey(Box<dyn PremiseCacheKeyValue>);

trait PremiseCacheKeyValue: Send + Sync {
    fn as_any(&self) -> &dyn std::any::Any;
    fn clone_box(&self) -> Box<dyn PremiseCacheKeyValue>;
    fn clone_payload(&self) -> Box<dyn std::any::Any + Send + Sync>;
    fn compare(&self, other: &dyn PremiseCacheKeyValue) -> std::cmp::Ordering;
}

impl<T> PremiseCacheKeyValue for T
where
    T: std::any::Any + Clone + Ord + Send + Sync,
{
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn clone_box(&self) -> Box<dyn PremiseCacheKeyValue> {
        Box::new(self.clone())
    }

    fn clone_payload(&self) -> Box<dyn std::any::Any + Send + Sync> {
        Box::new(self.clone())
    }

    fn compare(&self, other: &dyn PremiseCacheKeyValue) -> std::cmp::Ordering {
        other.as_any().downcast_ref::<T>().map_or_else(
            || self.type_id().cmp(&other.as_any().type_id()),
            |other| self.cmp(other),
        )
    }
}

impl PremiseCacheKey {
    /// Creates a value key from the concrete request before it is erased.
    pub fn new<T>(value: T) -> Self
    where
        T: std::any::Any + Clone + Ord + Send + Sync,
    {
        Self(Box::new(value))
    }
}

impl std::fmt::Debug for PremiseCacheKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PremiseCacheKey(..)")
    }
}

impl Clone for PremiseCacheKey {
    fn clone(&self) -> Self {
        Self(self.0.clone_box())
    }
}

impl PartialEq for PremiseCacheKey {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for PremiseCacheKey {}

impl PartialOrd for PremiseCacheKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PremiseCacheKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.compare(&*other.0)
    }
}

/// What an Adapter declares an action needs verified about the world before
/// that action may be offered or invoked (§6.1, §11.1): the same
/// domain-terms-only shape as `InvocationRequest`, one step earlier in the
/// pipeline — a premise is a question, not a command, so answering it changes
/// nothing outside the process. Produced once, by the Adapter, at bid time
/// (`Adapter::actions`), and carried on `Action::premise` rather than
/// recomputed later: the same request is what both checkpoints (§6.1) resolve.
///
/// `Box<dyn Any>` is an internal, erased execution representation for
/// compile-time-linked Integrators. It is not a plugin ABI. A future
/// dynamically-loaded plugin boundary is a separate, unspecified design
/// question and must not be assumed solved by this mechanism.
pub struct PremiseRequest {
    /// The declared request name Core uses to select an Integrator.
    pub kind: RequestKind,
    /// Whether a failed answer omits the action or presents it unavailable
    /// (§11.1). No default: the Adapter must declare the meaning.
    pub failure: PremiseFailure,
    /// The comparable request value Core uses for its freshness cache (§6.2).
    cache_key: PremiseCacheKey,
    /// The concrete premise request, interpreted only by its Integrator.
    pub payload: Box<dyn std::any::Any + Send + Sync>,
}

/// What a Provider asks Core to retrieve from an Integrator (§4.2). The
/// Provider names the domain question and Core resolves the Integrator; no
/// Provider names a concrete program or depends on an Integrator crate.
///
/// `Box<dyn Any>` is an internal, erased execution representation for
/// compile-time-linked Integrators. It is not a plugin ABI. A future
/// dynamically-loaded plugin boundary is a separate, unspecified design
/// question and must not be assumed solved by this mechanism.
pub struct SourceRequest {
    /// The declared request name Core uses to select an Integrator.
    pub kind: RequestKind,
    /// The concrete source request, interpreted only by its Integrator.
    pub payload: Box<dyn std::any::Any + Send + Sync>,
}

impl std::fmt::Debug for SourceRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SourceRequest")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// A source answer returned from an Integrator through Core to a Provider.
/// Core routes this opaque payload but does not inspect its domain data.
/// Like `SourceRequest`, it is an internal representation for compile-time-
/// linked roles, not a plugin ABI.
pub struct SourceResponse {
    /// The concrete source response, interpreted only by the requesting Provider.
    pub payload: Box<dyn std::any::Any + Send + Sync>,
}

impl PremiseRequest {
    /// Builds a premise and its value cache key from the same concrete value
    /// before the payload is erased.
    pub fn new<T>(kind: RequestKind, failure: PremiseFailure, payload: T) -> Self
    where
        T: std::any::Any + Clone + Ord + Send + Sync,
    {
        Self {
            kind,
            failure,
            cache_key: PremiseCacheKey::new(payload.clone()),
            payload: Box::new(payload),
        }
    }
}

impl std::fmt::Debug for PremiseRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PremiseRequest")
            .field("kind", &self.kind)
            .field("cache_key", &self.cache_key)
            .finish_non_exhaustive()
    }
}

impl Clone for PremiseRequest {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind.clone(),
            failure: self.failure,
            cache_key: self.cache_key.clone(),
            payload: self.cache_key.0.clone_payload(),
        }
    }
}

impl PartialEq for PremiseRequest {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.cache_key == other.cache_key
    }
}

impl Eq for PremiseRequest {}

impl PartialOrd for PremiseRequest {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PremiseRequest {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.kind
            .cmp(&other.kind)
            .then_with(|| self.cache_key.cmp(&other.cache_key))
    }
}

/// What an Adapter hands Core in order to invoke one of its own actions
/// (§4.2): domain terms only — what is wanted, and on what — never a program,
/// a binary, or a concrete Integrator. Produced lazily, at the moment of
/// invocation, the same way `Provider::commit` is asked lazily rather than
/// precomputed for a whole result set: most bids are never invoked, so
/// building a request for each would be work `§1.2` does not need done.
///
/// `Box<dyn Any>` is an internal, erased execution representation for
/// compile-time-linked Integrators. It is not a plugin ABI. A future
/// dynamically-loaded plugin boundary is a separate, unspecified design
/// question and must not be assumed solved by this mechanism.
pub struct InvocationRequest {
    /// The declared request name Core uses to select an Integrator.
    pub kind: RequestKind,
    /// The concrete capability request, interpreted only by its Integrator.
    pub payload: Box<dyn std::any::Any + Send + Sync>,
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

/// What an Action requests after invocation completes (§11.1). This is
/// intentionally distinct from `CoreEffect::Dismiss`, which belongs to a
/// Control that abandons the session rather than an Action that completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    Stay,
    Dismiss,
    DismissOnSuccess,
}

/// Where an Adapter-declared action may be offered (§11.2). This is closed,
/// with no default, for the same reason as `Disposition`: every action author
/// must state its semantic choice instead of inheriting one accidentally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exposure {
    /// Offer after Core opens an action Layer for the action's Item subject.
    ActionLayer,
    /// Also offer directly in this declared Selection View section.
    SelectionViewSection(SectionId),
    /// Also bind to a key, preferably this one, on a Layer whose standing
    /// subject this action acts on (§9.5). A preference only: the Adapter is
    /// never told which key, if any, it received.
    Shortcut(Key),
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
    /// Replace the Entry with the query text the subject Item carries in its
    /// [`QUERY_ATTRIBUTE`] attribute (§12): the Modifiers in it committed, as
    /// if typed and completed, and the rest left as editable text. Core owns
    /// the query grammar, so reading query text is Core's business and no
    /// Provider's; a text that does not resolve is refused as a whole.
    ApplyQuery,
    /// Keep the subject Items in the daemon's pinned set (§9.1): they stay in
    /// the bar after the prompt closes, live. Only an Item that says it is live
    /// is offered this (`LIVE_FACET`).
    Pin,
    /// Take the subject Items out of the pinned set.
    Unpin,
}

/// The facet an Item carries when its card has bound values that keep changing
/// (§10.5) and so is worth keeping in view. The Provider declares it; what
/// carries a secret or a one-time value never does, so it cannot be pinned.
pub const LIVE_FACET: &str = "live";

/// How many Items may be pinned. The bar is a line of status, not a dashboard
/// (§16), and each pin holds a lease while the bar is up (§6.2).
pub const MAX_PINS: usize = 6;

/// The Items the user has pinned. One book is shared by every session of the
/// daemon: pinning in a launcher shows in the bar, which is another session.
/// It holds the Items themselves, whose bound values are re-read from their
/// Integrators while shown, and nothing from a Frontend: a Frontend cannot name
/// what to pin, only ask Core to pin what Core is showing it. In memory only.
#[derive(Clone, Default)]
pub struct PinBook(std::sync::Arc<std::sync::Mutex<Vec<Item>>>);

impl PinBook {
    fn items_locked(&self) -> std::sync::MutexGuard<'_, Vec<Item>> {
        // A panic elsewhere must not take the pins with it.
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Pins `item`, newest last. Pinning what is pinned changes nothing, and
    /// a full book refuses (returns false) rather than dropping an older pin
    /// the user did not choose to lose.
    pub fn pin(&self, item: &Item) -> bool {
        let mut items = self.items_locked();
        if items.iter().any(|pinned| pinned.identity == item.identity) {
            return true;
        }
        if items.len() >= MAX_PINS {
            return false;
        }
        items.push(item.clone());
        true
    }

    pub fn unpin(&self, identity: &ItemId) {
        self.items_locked()
            .retain(|pinned| pinned.identity != *identity);
    }

    pub fn contains(&self, identity: &ItemId) -> bool {
        self.items_locked()
            .iter()
            .any(|pinned| pinned.identity == *identity)
    }

    pub fn items(&self) -> Vec<Item> {
        self.items_locked().clone()
    }
}

/// The attribute that holds an Item's query text, for [`CoreEffect::ApplyQuery`].
/// A name Core and a Provider both have to know, which is why it is here and
/// not in either.
pub const QUERY_ATTRIBUTE: &str = "query";

/// The facet that says an Item carries [`QUERY_ATTRIBUTE`], so that an Adapter
/// can match the shape and not the Provider.
pub const QUERY_FACET: &str = "query";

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
    /// Words typed into the entry, which starts holding `initial`.
    Text { initial: String },
    /// Typed text that is never shown. Not declared by an Adapter: Core asks
    /// for it when an outcome says it is needed.
    Secret(SecretPrompt),
}

/// What filled an [`ArgumentRequirement`], handed to the Adapter that
/// declared it. A confirmation fills nothing, so it passes none.
#[derive(Debug, Clone, Copy)]
pub enum Argument<'a> {
    Item(&'a Item),
    Text(&'a str),
    Secret(&'a str),
}

/// Something that can be done to a subject (§3, §11). Declares semantics
/// only, never appearance — glyph here is a semantic marker in the same
/// sense as an Item's, not a formatting decision.
///
/// `performer`, `disposition`, `exposure`, `premise` and `argument` are the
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
    /// Whether Core exits after this invocation completes (§11.1).
    pub disposition: Disposition,
    /// Whether this action remains in its action Layer or is also surfaced
    /// directly in a Selection View section (§11.2).
    pub exposure: Exposure,
    /// What must be true of the world before this action may be offered
    /// or invoked (§6.1, §11.1). `None` for an action whose premise is
    /// about shape, not the world (§11.1: FileAdapter's copy and delete
    /// stay silent rather than declaring themselves — their premise, if
    /// any, is already checked by the facet match `Adapter::actions`
    /// itself performs) — such an action is offered unconditionally by
    /// this checkpoint's own logic, never by a premise that always
    /// answers true.
    pub premises: Vec<PremiseRequest>,
    /// The first premise checkpoint's result (§6.1), attached by Core.
    pub unavailable: Option<Unavailable>,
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
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
    /// A domain addressed with `@` (§8.3). Also a Modifier, but one that
    /// says where to look and not how to narrow, so a Frontend can tell the
    /// two apart: `@files` and `#lua` are different kinds of thing.
    Scope,
    /// An Item committed as the subject of what follows (§12.4). Its identity
    /// is the token's `CardKey`, so the binding survives two items sharing a
    /// name; the text is only what is shown for it.
    Item,
}

/// What two sources can be talking about at once, compared exactly.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum IdentityKey {
    Path(std::path::PathBuf),
    Link(String),
}

/// How a source saw a thing (`docs/notes/sightings-and-things.md`): `Raw` says
/// where something is, `Recognised` says what it is. A source says this of its
/// own items and never names another source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sighting {
    Raw(IdentityKey),
    Recognised(IdentityKey),
}

/// A binding Core has resolved, for a Frontend's hint bar (§9.5).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PresentedHint {
    pub key: Key,
    pub label: String,
    pub glyph: String,
    pub unavailable: Option<Unavailable>,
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

    #[test]
    fn premise_requests_compare_by_the_adapter_supplied_value_key() {
        let first = PremiseRequest::new(
            RequestKind("test".into()),
            PremiseFailure::Unavailable,
            vec!["one".to_string()],
        );
        let identical = first.clone();
        let different = PremiseRequest::new(
            RequestKind("test".into()),
            PremiseFailure::Unavailable,
            vec!["two".to_string()],
        );

        assert_eq!(first, identical);
        assert_ne!(first, different);
        assert_eq!(
            identical.payload.downcast_ref::<Vec<String>>(),
            Some(&vec!["one".to_string()])
        );
    }
}

#[cfg(test)]
mod gauge_tests {
    use super::*;

    #[test]
    fn thousandths_are_whole_numbers_up_to_a_thousand() {
        assert_eq!(parse_permille("370"), Some(370));
        assert_eq!(parse_permille(" 1000 "), Some(1000));
        assert_eq!(parse_permille("1001"), None);
        assert_eq!(parse_permille("0.37"), None);
        assert_eq!(parse_permille("-1"), None);
    }

    #[test]
    fn a_series_with_one_bad_value_is_not_used_at_all() {
        assert_eq!(parse_samples("100,400,370"), Some(vec![100, 400, 370]));
        assert_eq!(parse_samples(""), Some(Vec::new()));
        assert_eq!(parse_samples("100,x,370"), None);
        assert_eq!(parse_samples("100,,370"), None);
        let long = (0..300).map(|n| (n % 1000).to_string()).collect::<Vec<_>>();
        let kept = parse_samples(&long.join(",")).unwrap();
        assert_eq!(kept.len(), MAX_SAMPLES);
        // The newest are kept.
        assert_eq!(*kept.last().unwrap(), 299);
    }

    #[test]
    fn a_status_level_round_trips_through_its_name() {
        for level in [
            StatusLevel::Good,
            StatusLevel::Active,
            StatusLevel::Warning,
            StatusLevel::Critical,
            StatusLevel::Inactive,
        ] {
            assert_eq!(StatusLevel::from_name(level.name()), Some(level));
        }
        assert_eq!(StatusLevel::from_name("fine"), None);
    }

    #[test]
    fn a_gauge_without_its_text_marker_is_dropped() {
        let gauges = Gauges {
            meter: Some(Meter {
                permille: 500,
                text: 1,
            }),
            series: None,
            status: Some(Status {
                level: StatusLevel::Good,
                text: 0,
            }),
        };
        let kept = gauges.within(1);
        assert!(kept.meter.is_none() && kept.status.is_some());
    }
}

#[cfg(test)]
mod subscription_name_tests {
    use super::*;

    #[test]
    fn a_name_is_a_family_and_the_members_that_say_which() {
        let name = SubscriptionName::of("system.temp", ["hwmon3", "temp1"]).unwrap();
        assert_eq!(name.0, "system.temp/hwmon3/temp1");
        assert_eq!(name.family(), "system.temp");
        assert_eq!(name.members().collect::<Vec<_>>(), ["hwmon3", "temp1"]);
        assert!(name.is_well_formed());
        // A fixed name is a family with no members.
        let fixed = SubscriptionName("system.memory".into());
        assert_eq!(fixed.family(), "system.memory");
        assert_eq!(fixed.members().count(), 0);
        assert!(fixed.is_well_formed());
    }

    #[test]
    fn a_member_that_could_walk_out_or_be_confused_is_refused() {
        for bad in ["", ".", "..", "a/b", "a\0b", "a\nb"] {
            assert!(
                SubscriptionName::of("system.io", [bad]).is_none(),
                "{bad:?}"
            );
        }
        assert!(SubscriptionName::of("", ["x"]).is_none());
        assert!(SubscriptionName::of("two words", ["x"]).is_none());
        // Names that arrive from outside are held to the same.
        for bad in [
            "system.temp/../hwmon1/temp1",
            "system.temp//temp1",
            "system.temp/",
            "/hwmon1",
            "",
        ] {
            assert!(!SubscriptionName(bad.into()).is_well_formed(), "{bad:?}");
        }
    }
}

#[cfg(test)]
mod pin_book_tests {
    use super::*;

    fn item(name: &str) -> Item {
        Item {
            identity: ItemId::from_str(name),
            kind: "Reading".to_string(),
            facets: Default::default(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: PresentationHints::default(),
        }
    }

    #[test]
    fn pinning_twice_keeps_one_and_a_full_book_refuses_instead_of_dropping() {
        let book = PinBook::default();
        assert!(book.pin(&item("a")));
        assert!(book.pin(&item("a")));
        assert_eq!(book.items().len(), 1);
        for index in 1..MAX_PINS {
            assert!(book.pin(&item(&format!("n{index}"))));
        }
        assert!(!book.pin(&item("one too many")));
        assert!(book.contains(&ItemId::from_str("a")), "the oldest is kept");
        book.unpin(&ItemId::from_str("a"));
        assert!(book.pin(&item("one too many")));
    }

    #[test]
    fn every_handle_sees_the_same_book() {
        let book = PinBook::default();
        let other = book.clone();
        book.pin(&item("x"));
        assert!(other.contains(&ItemId::from_str("x")));
    }
}
