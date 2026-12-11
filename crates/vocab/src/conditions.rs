//! What a request asks of the things it finds, as data rather than as code a
//! Provider interprets (§4.2, §10.1).
//!
//! A Modifier that narrows is a *predicate* over a facet or an attribute.
//! Predicates compose by intersection, which is the only operation Core needs
//! in order to give contradictions, negation, ranges and sets one answer for
//! every Provider:
//!
//! - an integer test is a **set of integers** kept as sorted, disjoint, closed
//!   intervals. A bound is one interval, a range is one interval, a set of
//!   values is a run of single points, and "not" is the complement. They are
//!   all the same type, so adding one never touches the code that composes
//!   them;
//! - a text test is a finite set of words, or everything *except* a finite set
//!   (the complement of the first), so negation stays total and finite;
//! - a facet test is present or absent.
//!
//! Integers only, for the reasons in `docs/notes/attribute-value-kinds.md`.
//! Nothing here reads a clock or a file: a relative Age is turned into an
//! absolute test by whoever composes, so the clock lives in one place.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::{Attribute, AttributeName, Facet, Item, Unit};

/// A set of integers: sorted, disjoint, closed intervals, none touching
/// another. The normal form is what makes equality, emptiness and
/// intersection plain comparisons instead of case analysis.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Integers(Vec<(i64, i64)>);

impl Integers {
    pub fn none() -> Self {
        Self(Vec::new())
    }

    pub fn all() -> Self {
        Self(vec![(i64::MIN, i64::MAX)])
    }

    /// `low..=high`, or nothing if they cross.
    pub fn between(low: i64, high: i64) -> Self {
        if low > high {
            Self::none()
        } else {
            Self(vec![(low, high)])
        }
    }

    pub fn at_least(low: i64) -> Self {
        Self::between(low, i64::MAX)
    }

    pub fn at_most(high: i64) -> Self {
        Self::between(i64::MIN, high)
    }

    /// Strictly more than `bound`.
    pub fn above(bound: i64) -> Self {
        bound.checked_add(1).map_or_else(Self::none, Self::at_least)
    }

    /// Strictly less than `bound`.
    pub fn below(bound: i64) -> Self {
        bound.checked_sub(1).map_or_else(Self::none, Self::at_most)
    }

    /// Exactly these values: a set is a run of single points.
    pub fn one_of(values: impl IntoIterator<Item = i64>) -> Self {
        Self::normalised(values.into_iter().map(|value| (value, value)).collect())
    }

    fn normalised(mut spans: Vec<(i64, i64)>) -> Self {
        spans.sort_unstable();
        let mut merged: Vec<(i64, i64)> = Vec::with_capacity(spans.len());
        for (low, high) in spans {
            match merged.last_mut() {
                // Overlapping, or touching with no integer between them.
                Some((_, end)) if low <= end.saturating_add(1) => *end = (*end).max(high),
                _ => merged.push((low, high)),
            }
        }
        Self(merged)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn contains(&self, value: i64) -> bool {
        // Intervals are sorted, so the only one that can hold `value` is the
        // last that starts at or before it.
        let at = self.0.partition_point(|(low, _)| *low <= value);
        at.checked_sub(1).is_some_and(|at| value <= self.0[at].1)
    }

    pub fn intersect(&self, other: &Self) -> Self {
        let (mut ours, mut theirs) = (self.0.iter().peekable(), other.0.iter().peekable());
        let mut shared = Vec::new();
        while let (Some(&&(a_low, a_high)), Some(&&(b_low, b_high))) = (ours.peek(), theirs.peek())
        {
            let (low, high) = (a_low.max(b_low), a_high.min(b_high));
            if low <= high {
                shared.push((low, high));
            }
            // The interval that ends first cannot meet anything further.
            if a_high < b_high {
                ours.next();
            } else {
                theirs.next();
            }
        }
        Self(shared)
    }

    pub fn union(&self, other: &Self) -> Self {
        Self::normalised(self.0.iter().chain(&other.0).copied().collect())
    }

    /// Everything this does not hold. Negation of any test is this.
    pub fn complement(&self) -> Self {
        let mut gaps = Vec::with_capacity(self.0.len() + 1);
        let mut next = Some(i64::MIN);
        for &(low, high) in &self.0 {
            if let Some(start) = next
                && start < low
            {
                gaps.push((start, low - 1));
            }
            next = high.checked_add(1);
        }
        if let Some(start) = next {
            gaps.push((start, i64::MAX));
        }
        Self(gaps)
    }

    /// Each `x` becomes `about - x`. How a *relative* quantity ("older than two
    /// weeks", seconds back from now) becomes a test on the absolute attribute
    /// it was measured from: `about` is now, so the clock enters here and
    /// nowhere else.
    pub fn reflected(&self, about: i64) -> Self {
        Self::normalised(
            self.0
                .iter()
                .map(|&(low, high)| {
                    // An open end stays open: "older than a week" has no
                    // oldest, so it must not become an arbitrary earliest.
                    let from = if high == i64::MAX {
                        i64::MIN
                    } else {
                        about.saturating_sub(high)
                    };
                    let to = if low == i64::MIN {
                        i64::MAX
                    } else {
                        about.saturating_sub(low)
                    };
                    (from, to)
                })
                .collect(),
        )
    }

    /// The smallest and largest member, for a Provider that can prune a walk
    /// by a range even where it cannot by a set.
    pub fn bounds(&self) -> Option<(i64, i64)> {
        Some((self.0.first()?.0, self.0.last()?.1))
    }
}

/// A set of words, finite or the complement of a finite one, so that "not
/// these" is as total as "these".
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Words {
    Only(BTreeSet<String>),
    Except(BTreeSet<String>),
}

impl Words {
    pub fn only<I: IntoIterator<Item = S>, S: Into<String>>(words: I) -> Self {
        Self::Only(words.into_iter().map(Into::into).collect())
    }

    pub fn except<I: IntoIterator<Item = S>, S: Into<String>>(words: I) -> Self {
        Self::Except(words.into_iter().map(Into::into).collect())
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Only(words) if words.is_empty())
    }

    pub fn contains(&self, word: &str) -> bool {
        match self {
            Self::Only(words) => words.contains(word),
            Self::Except(words) => !words.contains(word),
        }
    }

    pub fn complement(&self) -> Self {
        match self {
            Self::Only(words) => Self::Except(words.clone()),
            Self::Except(words) => Self::Only(words.clone()),
        }
    }

    pub fn intersect(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Only(a), Self::Only(b)) => Self::Only(a.intersection(b).cloned().collect()),
            (Self::Only(only), Self::Except(except)) | (Self::Except(except), Self::Only(only)) => {
                Self::Only(only.difference(except).cloned().collect())
            }
            (Self::Except(a), Self::Except(b)) => Self::Except(a.union(b).cloned().collect()),
        }
    }
}

/// What a Modifier requires, over one facet or one attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Predicate {
    /// The facet is there, or is not (§3.2: absence is "no", never a flag).
    Facet { facet: Facet, present: bool },
    /// An integer attribute, in the unit it is declared in, lies in the set.
    Integer {
        attribute: AttributeName,
        unit: Unit,
        within: Integers,
    },
    /// A text attribute is one of the words.
    Text {
        attribute: AttributeName,
        among: Words,
    },
    /// A text attribute *is* this word. Unlike every other predicate, two of
    /// these on one attribute **join** instead of intersecting: a thing has one
    /// category, so `#gpu #cpu` can only mean either, and intersecting them
    /// would be empty by construction. It is what a family of names over one
    /// attribute (a class, a folder, a source) declares.
    Is {
        attribute: AttributeName,
        word: String,
    },
}

/// What a predicate is *about*: two predicates on one subject compose, and two
/// on different subjects never interact.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Subject {
    Facet(Facet),
    Attribute(AttributeName),
}

impl Predicate {
    pub fn subject(&self) -> Subject {
        match self {
            Self::Facet { facet, .. } => Subject::Facet(facet.clone()),
            Self::Integer { attribute, .. }
            | Self::Text { attribute, .. }
            | Self::Is { attribute, .. } => Subject::Attribute(attribute.clone()),
        }
    }

    /// The opposite test over the same subject. Negation is not a separate
    /// mechanism: it is whatever the set algebra says is left over.
    pub fn negated(&self) -> Self {
        match self {
            Self::Facet { facet, present } => Self::Facet {
                facet: facet.clone(),
                present: !present,
            },
            Self::Integer {
                attribute,
                unit,
                within,
            } => Self::Integer {
                attribute: attribute.clone(),
                unit: unit.clone(),
                within: within.complement(),
            },
            Self::Text { attribute, among } => Self::Text {
                attribute: attribute.clone(),
                among: among.complement(),
            },
            Self::Is { attribute, word } => Self::Text {
                attribute: attribute.clone(),
                among: Words::except([word.clone()]),
            },
        }
    }
}

/// How a request asks for its results to be ordered: by one attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub by: AttributeName,
    pub descending: bool,
}

impl Order {
    /// Items without the attribute sort last whichever way it runs: a sort
    /// must not hide what it cannot rank, and "unknown" is not "smallest".
    pub fn compare(&self, a: &Item, b: &Item) -> Ordering {
        match (key(a, &self.by), key(b, &self.by)) {
            (Some(a), Some(b)) => {
                if self.descending {
                    b.cmp(&a)
                } else {
                    a.cmp(&b)
                }
            }
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }
}

fn key(item: &Item, attribute: &AttributeName) -> Option<(Option<i64>, Option<String>)> {
    match item.attributes.get(attribute)? {
        Attribute::Integer { value, .. } => Some((Some(*value), None)),
        Attribute::Text(text) => Some((None, Some(text.to_lowercase()))),
        Attribute::Path(_) => None,
    }
}

/// Two predicates that could not both hold, and which one the composition kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Superseded {
    pub subject: Subject,
}

/// Every predicate a request carries, composed: at most one test per subject,
/// each the intersection of everything asked of it. Built by Core and handed to
/// Providers as data, so none of them reads, composes or contradicts a
/// Modifier on its own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conditions {
    facets: BTreeMap<Facet, bool>,
    integers: BTreeMap<AttributeName, (Unit, Integers)>,
    words: BTreeMap<AttributeName, Words>,
    /// What each attribute may be, from the names asked of it (`Predicate::Is`).
    either: BTreeMap<AttributeName, BTreeSet<String>>,
    order: Option<Order>,
}

impl Conditions {
    /// Composes `predicates` in the order they were asked.
    ///
    /// **Where two cannot both hold, the later one replaces what it
    /// contradicts** and the subject is reported back. `#dir #file` asks for
    /// a thing to be and not be a container; an empty screen would say nothing
    /// about why, and refusing the second would make the order typed
    /// irrelevant to which was meant. Predicates that overlap compose:
    /// `#size(>1MB) #size(<5MB)` is the range between them.
    pub fn compose(
        predicates: impl IntoIterator<Item = Predicate>,
        order: Option<Order>,
    ) -> (Self, Vec<Superseded>) {
        let mut conditions = Self {
            order,
            ..Self::default()
        };
        let mut superseded = Vec::new();
        for predicate in predicates {
            let subject = predicate.subject();
            if !conditions.require(predicate) {
                superseded.push(Superseded { subject });
            }
        }
        (conditions, superseded)
    }

    /// Adds one predicate. `false` means it contradicted what was held and
    /// replaced it.
    fn require(&mut self, predicate: Predicate) -> bool {
        match predicate {
            Predicate::Facet { facet, present } => match self.facets.insert(facet, present) {
                Some(before) => before == present,
                None => true,
            },
            Predicate::Integer {
                attribute,
                unit,
                within,
            } => match self.integers.get(&attribute) {
                // The same attribute in another unit cannot be intersected:
                // what was asked last is what is meant.
                Some((held_unit, _)) if *held_unit != unit => {
                    self.integers.insert(attribute, (unit, within));
                    false
                }
                Some((_, held)) => {
                    let narrowed = held.intersect(&within);
                    let agreed = !narrowed.is_empty();
                    self.integers
                        .insert(attribute, (unit, if agreed { narrowed } else { within }));
                    agreed
                }
                None => {
                    self.integers.insert(attribute, (unit, within));
                    true
                }
            },
            Predicate::Is { attribute, word } => {
                // Joining cannot contradict: each name only widens the set.
                self.either.entry(attribute).or_default().insert(word);
                true
            }
            Predicate::Text { attribute, among } => match self.words.get(&attribute) {
                Some(held) => {
                    let narrowed = held.intersect(&among);
                    let agreed = !narrowed.is_empty();
                    self.words
                        .insert(attribute, if agreed { narrowed } else { among });
                    agreed
                }
                None => {
                    self.words.insert(attribute, among);
                    true
                }
            },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.facets.is_empty()
            && self.integers.is_empty()
            && self.words.is_empty()
            && self.either.is_empty()
            && self.order.is_none()
    }

    /// `Some(true)` if the facet is required, `Some(false)` if it must be
    /// absent, `None` if the request says nothing of it.
    pub fn facet(&self, facet: &Facet) -> Option<bool> {
        self.facets.get(facet).copied()
    }

    pub fn facets(&self) -> impl Iterator<Item = (&Facet, bool)> {
        self.facets.iter().map(|(facet, present)| (facet, *present))
    }

    pub fn integer(&self, attribute: &AttributeName) -> Option<(&Unit, &Integers)> {
        self.integers.get(attribute).map(|(unit, set)| (unit, set))
    }

    pub fn integers(&self) -> impl Iterator<Item = (&AttributeName, &Unit, &Integers)> {
        self.integers
            .iter()
            .map(|(attribute, (unit, set))| (attribute, unit, set))
    }

    pub fn words(&self, attribute: &AttributeName) -> Option<&Words> {
        self.words.get(attribute)
    }

    /// The names an attribute may be, if any were asked for it.
    pub fn either(&self, attribute: &AttributeName) -> Option<&BTreeSet<String>> {
        self.either.get(attribute)
    }

    pub fn order(&self) -> Option<&Order> {
        self.order.as_ref()
    }

    /// Whether `item` is *shown not to* satisfy these.
    ///
    /// An attribute registered lazy that is not there is not a failure: it has
    /// not been resolved, and Core does not force it (that would be the stat per
    /// name this exists to avoid). The Provider that can read it is the one that
    /// prunes; this is the backstop for what it returns, so for those it only
    /// ever removes what is plainly out. An eager attribute that is not there
    /// is simply not true of the item.
    pub fn refutes(&self, item: &Item, is_lazy: impl Fn(&AttributeName) -> bool) -> bool {
        let unread = |attribute: &AttributeName| is_lazy(attribute);
        let facet_fails = self
            .facets
            .iter()
            .any(|(facet, present)| item.facets.contains(facet) != *present);
        let integer_fails = self.integers.iter().any(|(attribute, (unit, within))| {
            match item.attributes.get(attribute) {
                Some(Attribute::Integer { value, unit: held }) => {
                    held != unit || !within.contains(*value)
                }
                // Another shape than the one declared is not comparable.
                Some(Attribute::Text(_) | Attribute::Path(_)) => true,
                None => !unread(attribute),
            }
        });
        let word_fails =
            self.words
                .iter()
                .any(|(attribute, among)| match item.attributes.get(attribute) {
                    Some(Attribute::Text(text)) => !among.contains(text),
                    Some(Attribute::Integer { .. } | Attribute::Path(_)) => true,
                    None => !unread(attribute),
                });
        let either_fails =
            self.either
                .iter()
                .any(|(attribute, words)| match item.attributes.get(attribute) {
                    Some(Attribute::Text(text)) => !words.contains(text),
                    Some(Attribute::Integer { .. } | Attribute::Path(_)) => true,
                    None => !unread(attribute),
                });
        facet_fails || integer_fails || word_fails || either_fails
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attribute(name: &str) -> AttributeName {
        AttributeName::new(name)
    }

    fn size(within: Integers) -> Predicate {
        Predicate::Integer {
            attribute: attribute("size"),
            unit: Unit::new("bytes"),
            within,
        }
    }

    fn facet(name: &str, present: bool) -> Predicate {
        Predicate::Facet {
            facet: Facet(name.to_string()),
            present,
        }
    }

    #[test]
    fn a_bound_a_range_and_a_set_are_one_kind_of_thing() {
        let over = Integers::above(10);
        assert!(!over.contains(10) && over.contains(11) && over.contains(i64::MAX));
        let range = Integers::between(5, 9);
        assert!(range.contains(5) && range.contains(9) && !range.contains(10));
        let set = Integers::one_of([3, 7, 7, 1]);
        assert!(set.contains(1) && set.contains(3) && set.contains(7) && !set.contains(2));
    }

    #[test]
    fn touching_intervals_merge_and_equality_is_structural() {
        assert_eq!(
            Integers::between(1, 3).union(&Integers::between(4, 6)),
            Integers::between(1, 6)
        );
        assert_eq!(
            Integers::one_of([1, 2, 3]),
            Integers::between(1, 3),
            "a run of points is the interval it covers"
        );
    }

    #[test]
    fn intersection_of_ranges_is_their_overlap() {
        let narrowed = Integers::above(1_000).intersect(&Integers::below(5_000));
        assert_eq!(narrowed, Integers::between(1_001, 4_999));
        let sparse = Integers::one_of([1, 5, 9]).intersect(&Integers::between(4, 10));
        assert_eq!(sparse, Integers::one_of([5, 9]));
        assert!(Integers::above(5).intersect(&Integers::below(2)).is_empty());
    }

    #[test]
    fn the_complement_is_negation_and_is_its_own_inverse() {
        for set in [
            Integers::none(),
            Integers::all(),
            Integers::above(0),
            Integers::between(-4, 9),
            Integers::one_of([-3, 0, 8]),
            Integers::at_most(i64::MIN),
            Integers::at_least(i64::MAX),
        ] {
            assert_eq!(set.complement().complement(), set, "{set:?}");
            assert!(set.intersect(&set.complement()).is_empty(), "{set:?}");
            assert_eq!(set.union(&set.complement()), Integers::all(), "{set:?}");
        }
        let hole = Integers::between(10, 20).complement();
        assert!(hole.contains(9) && !hole.contains(15) && hole.contains(21));
    }

    #[test]
    fn reflecting_turns_how_long_ago_into_when() {
        // "older than 100 seconds", at now = 1000: modified before 900.
        let age = Integers::above(100);
        assert_eq!(age.reflected(1_000), Integers::at_most(899));
        assert_eq!(
            Integers::between(10, 20).reflected(1_000),
            Integers::between(980, 990)
        );
    }

    #[test]
    fn words_negate_without_becoming_infinite() {
        let these = Words::only(["a", "b"]);
        assert!(these.contains("a") && !these.contains("c"));
        let not = these.complement();
        assert!(!not.contains("a") && not.contains("c"));
        assert_eq!(not.complement(), these);
        assert_eq!(
            these.intersect(&Words::except(["a"])),
            Words::only(["b"]),
            "a set narrowed by a negation"
        );
        assert_eq!(
            Words::except(["a"]).intersect(&Words::except(["b"])),
            Words::except(["a", "b"])
        );
        assert!(these.intersect(&Words::only(["z"])).is_empty());
    }

    #[test]
    fn overlapping_predicates_compose_into_a_range() {
        let (conditions, superseded) = Conditions::compose(
            [
                size(Integers::above(1_000_000)),
                size(Integers::below(5_000_000)),
            ],
            None,
        );
        assert!(superseded.is_empty());
        let (_, within) = conditions.integer(&attribute("size")).unwrap();
        assert_eq!(*within, Integers::between(1_000_001, 4_999_999));
    }

    #[test]
    fn a_contradiction_is_reported_and_the_later_one_stands() {
        let (conditions, superseded) = Conditions::compose(
            [
                size(Integers::above(1_000_000)),
                size(Integers::below(1_000)),
            ],
            None,
        );
        assert_eq!(
            superseded,
            [Superseded {
                subject: Subject::Attribute(attribute("size"))
            }]
        );
        let (_, within) = conditions.integer(&attribute("size")).unwrap();
        assert_eq!(*within, Integers::below(1_000));

        let (conditions, superseded) =
            Conditions::compose([facet("container", true), facet("container", false)], None);
        assert_eq!(superseded.len(), 1);
        assert_eq!(conditions.facet(&Facet("container".into())), Some(false));
    }

    #[test]
    fn a_negated_predicate_composes_like_any_other() {
        let not_small = size(Integers::below(1_000)).negated();
        let (conditions, superseded) =
            Conditions::compose([not_small, size(Integers::below(5_000))], None);
        assert!(superseded.is_empty());
        let (_, within) = conditions.integer(&attribute("size")).unwrap();
        assert_eq!(*within, Integers::between(1_000, 4_999));
    }

    fn item(facets: &[&str], attributes: &[(&str, Attribute)]) -> Item {
        Item {
            identity: crate::ItemId::from_str("x"),
            kind: "thing".into(),
            facets: facets.iter().map(|name| Facet((*name).into())).collect(),
            attributes: attributes
                .iter()
                .map(|(name, value)| (attribute(name), value.clone()))
                .collect(),
            provenance: "test".into(),
            presentation_hints: Default::default(),
        }
    }

    fn bytes(value: i64) -> Attribute {
        Attribute::Integer {
            value,
            unit: Unit::new("bytes"),
        }
    }

    fn lazy(attribute: &AttributeName) -> bool {
        attribute.as_str() == "size"
    }

    fn eager(_: &AttributeName) -> bool {
        false
    }

    #[test]
    fn a_lazy_attribute_that_is_not_there_is_never_refuted() {
        let (conditions, _) = Conditions::compose([size(Integers::above(100))], None);
        assert!(conditions.refutes(&item(&[], &[("size", bytes(5))]), lazy));
        assert!(!conditions.refutes(&item(&[], &[("size", bytes(500))]), lazy));
        assert!(
            !conditions.refutes(&item(&[], &[]), lazy),
            "an unresolved lazy attribute is the Provider's to prune, not Core's to force"
        );
        assert!(
            conditions.refutes(&item(&[], &[]), eager),
            "an eager attribute that is absent is not true of the item"
        );
        assert!(
            conditions.refutes(
                &item(
                    &[],
                    &[(
                        "size",
                        Attribute::Integer {
                            value: 500,
                            unit: Unit::new("pixels")
                        }
                    )]
                ),
                lazy
            ),
            "another unit is not comparable"
        );
    }

    fn is(attribute: &str, word: &str) -> Predicate {
        Predicate::Is {
            attribute: AttributeName::new(attribute),
            word: word.to_string(),
        }
    }

    fn text(attribute: &str, word: &str) -> (String, Attribute) {
        (attribute.to_string(), Attribute::Text(word.to_string()))
    }

    #[test]
    fn names_over_one_attribute_join_instead_of_contradicting() {
        let (conditions, superseded) =
            Conditions::compose([is("class", "gpu"), is("class", "cpu")], None);
        assert!(
            superseded.is_empty(),
            "a thing has one class: this means either"
        );
        let held = |class: &str| {
            let (name, value) = text("class", class);
            !conditions.refutes(&item(&[], &[(name.as_str(), value)]), eager)
        };
        assert!(held("gpu") && held("cpu") && !held("disk"));
        assert!(
            conditions.refutes(&item(&[], &[]), eager),
            "a thing with no class is neither"
        );
    }

    #[test]
    fn a_name_negated_is_everything_else() {
        let not_gpu = is("class", "gpu").negated();
        let (conditions, _) = Conditions::compose([not_gpu], None);
        assert!(conditions.refutes(
            &item(&[], &[("class", Attribute::Text("gpu".into()))]),
            eager
        ));
        assert!(!conditions.refutes(
            &item(&[], &[("class", Attribute::Text("cpu".into()))]),
            eager
        ));
    }

    #[test]
    fn facets_are_tested_by_presence() {
        let (conditions, _) = Conditions::compose([facet("container", false)], None);
        assert!(conditions.refutes(&item(&["container"], &[]), eager));
        assert!(!conditions.refutes(&item(&[], &[]), eager));
    }

    #[test]
    fn order_ranks_what_it_can_and_leaves_the_rest_last() {
        let order = Order {
            by: attribute("size"),
            descending: true,
        };
        let big = item(&[], &[("size", bytes(9))]);
        let small = item(&[], &[("size", bytes(1))]);
        let unknown = item(&[], &[]);
        assert_eq!(order.compare(&big, &small), Ordering::Less);
        assert_eq!(order.compare(&small, &unknown), Ordering::Less);
        assert_eq!(order.compare(&unknown, &big), Ordering::Greater);
        let ascending = Order {
            descending: false,
            ..order
        };
        assert_eq!(ascending.compare(&small, &big), Ordering::Less);
        assert_eq!(ascending.compare(&small, &unknown), Ordering::Less);
    }
}
