//! A Provider of typed values (§11.3, §12). It finds no Items. Asked to
//! complete the text inside `#size(` it answers what that text could mean, so
//! that every requirer of a Size or an Age gets one parser and one set of
//! completions, and none of them knows this crate exists (§4.1, §5.2).
//!
//! What can be typed after the parenthesis, for any kind:
//!
//! | typed | means |
//! |---|---|
//! | `>10MB`, `<10MB` | more than, less than |
//! | `10MB..1GB` | between, both ends included |
//! | `1kB,2kB,4kB` | any of these |
//! | `!` before any of them | everything but |
//!
//! They all become one `Choice`, so a requirer handles a range or a negation
//! exactly as it handles a bound.
//!
//! Everything here is a pure function of the typed text. Candidates are
//! generated on every keystroke from free context only (§11.2), so this reads
//! no clock and touches no filesystem: an Age stays *relative* ("older than
//! two weeks"), and whoever compares it to a file measures from its own now.

use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{Choice, ModifierId, Value, ValueCandidate, ValueKind};

pub struct ValuesProvider;

impl Provider for ValuesProvider {
    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult::default()
    }
}

impl manifold_provider::Completes for ValuesProvider {
    fn value_candidates(&self, kind: ValueKind, partial: &str) -> Vec<ValueCandidate> {
        let (units, examples) = match kind {
            ValueKind::Size => (SIZE_UNITS, SIZE_EXAMPLES),
            ValueKind::Age => (AGE_UNITS, AGE_EXAMPLES),
            ValueKind::Number => (NUMBER_UNITS, NUMBER_EXAMPLES),
        };
        complete(kind, partial, units, examples)
    }
}

/// Each unit's spellings, shortest first, and what one of it is worth.
type Units = &'static [(&'static [&'static str], u64)];

const SIZE_UNITS: Units = &[
    (&["b"], 1),
    (&["k", "kb"], 1_000),
    (&["m", "mb"], 1_000_000),
    (&["g", "gb"], 1_000_000_000),
];

/// A number has one spelling, which is no spelling at all.
const NUMBER_UNITS: Units = &[(&[""], 1)];

const AGE_UNITS: Units = &[
    (&["s"], 1),
    (&["min", "m"], 60),
    (&["h"], 3_600),
    (&["d"], 86_400),
    (&["w"], 604_800),
    (&["mo"], 2_592_000),
    (&["y"], 31_536_000),
];

/// What is offered before anything is typed after the side: a few values worth
/// reaching for, so that `#size(` is a menu to move through and not a blank.
const SIZE_EXAMPLES: &[&str] = &["100kB", "10MB", "1GB"];
const AGE_EXAMPLES: &[&str] = &["1h", "1d", "1w", "1mo"];
const NUMBER_EXAMPLES: &[&str] = &["10", "100", "1000"];

/// The value in plain words. Only this crate knows how a Size or an Age is
/// spoken, so the card and the chip that show it never format one themselves.
fn meaning(kind: ValueKind, choice: &Choice) -> String {
    let say = |amount: u64| match kind {
        ValueKind::Size => say_size(amount),
        ValueKind::Age => say_age(amount),
        ValueKind::Number => amount.to_string(),
    };
    match choice {
        Choice::Above(amount) => match kind {
            ValueKind::Size | ValueKind::Number => format!("over {}", say(*amount)),
            ValueKind::Age => format!("older than {}", say(*amount)),
        },
        Choice::Below(amount) => match kind {
            ValueKind::Size | ValueKind::Number => format!("under {}", say(*amount)),
            ValueKind::Age => format!("newer than {}", say(*amount)),
        },
        Choice::Between(low, high) => format!("between {} and {}", say(*low), say(*high)),
        Choice::OneOf(amounts) => {
            let said: Vec<_> = amounts.iter().map(|amount| say(*amount)).collect();
            match said.split_last() {
                Some((last, [])) => format!("exactly {last}"),
                Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
                None => String::new(),
            }
        }
        Choice::Not(inner) => format!("not {}", meaning(kind, inner)),
    }
}

/// `1500` is `1.5 kB`, matching how the files card shows a size.
fn say_size(bytes: u64) -> String {
    let (name, per_unit) = [("GB", 1_000_000_000), ("MB", 1_000_000), ("kB", 1_000)]
        .into_iter()
        .find(|(_, per_unit)| bytes >= *per_unit)
        .unwrap_or(("B", 1));
    let (whole, thousandths) = (bytes / per_unit, (bytes % per_unit) * 1000 / per_unit);
    if thousandths == 0 {
        format!("{whole} {name}")
    } else {
        let fraction = format!("{thousandths:03}");
        format!("{whole}.{} {name}", fraction.trim_end_matches('0'))
    }
}

/// The largest unit that divides it evenly: two weeks, not fourteen days.
fn say_age(seconds: u64) -> String {
    let (name, per_unit) = [
        ("year", 31_536_000),
        ("month", 2_592_000),
        ("week", 604_800),
        ("day", 86_400),
        ("hour", 3_600),
        ("minute", 60),
    ]
    .into_iter()
    .find(|(_, per_unit)| seconds != 0 && seconds.is_multiple_of(*per_unit))
    .unwrap_or(("second", 1));
    let count = seconds / per_unit;
    format!("{count} {name}{}", if count == 1 { "" } else { "s" })
}

/// Splits `5.5MB` into thousandths and `MB`. Fixed-point, never a float
/// (§3.2): `1.5` is 1500 thousandths, and anything past three places is not
/// a value this offers.
fn number(text: &str) -> Option<(u64, &str)> {
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (digits, unit) = text.split_at(end);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty() || fraction.len() > 3 || digits.matches('.').count() > 1 {
        return None;
    }
    let fraction = format!("{fraction:0<3}");
    let thousandths = whole
        .parse::<u64>()
        .ok()?
        .checked_mul(1000)?
        .checked_add(fraction.parse().ok()?)?;
    Some((thousandths, unit))
}

fn amount(thousandths: u64, per_unit: u64) -> Option<u64> {
    Some(thousandths.checked_mul(per_unit)? / 1000)
}

/// How the amounts typed relate to one another.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Above,
    Below,
    Range,
    Set,
    /// One amount and no side: `10MB` does not say whether more or less.
    Bare,
}

/// What one typed amount could be completed to: the text it becomes and what
/// it is worth. With `exact`, only the unit it already names, for an amount
/// that has been followed by another and so is no longer being typed.
fn amounts(text: &str, units: Units, exact: bool) -> Vec<(String, u64)> {
    let Some((thousandths, unit)) = number(text) else {
        return Vec::new();
    };
    let unit_lower = unit.to_lowercase();
    let digits = &text[..text.len() - unit.len()];
    let mut spellings: Vec<(String, String, u64)> = Vec::new();
    for (names, per_unit) in units {
        for name in *names {
            let wanted = if exact {
                *name == unit_lower
            } else {
                unit.is_empty() || name.starts_with(&unit_lower)
            };
            if !wanted {
                continue;
            }
            let Some(total) = amount(thousandths, *per_unit) else {
                continue;
            };
            // A bare number is whole: `1.5` of nothing is not a quantity.
            if name.is_empty() && thousandths % 1000 != 0 {
                continue;
            }
            // Keep what was typed when it already names the unit; an
            // unspecified unit is completed, never defaulted.
            let spelled = if *name == unit_lower { unit } else { name };
            spellings.push(((*name).to_string(), format!("{digits}{spelled}"), total));
        }
    }
    // A typed unit that spells itself exactly leads, so the Cursor starts on
    // what was typed (§12).
    spellings.sort_by_key(|(name, ..)| *name != unit_lower);
    spellings
        .into_iter()
        .map(|(_, text, total)| (text, total))
        .collect()
}

fn complete(
    kind: ValueKind,
    partial: &str,
    units: Units,
    examples: &[&str],
) -> Vec<ValueCandidate> {
    let (negated, body) = partial
        .strip_prefix('!')
        .map_or((false, partial), |rest| (true, rest));
    let (form, text) = match body.chars().next() {
        Some('>') => (Form::Above, &body[1..]),
        Some('<') => (Form::Below, &body[1..]),
        _ if body.contains("..") => (Form::Range, body),
        _ if body.contains(',') => (Form::Set, body),
        _ => (Form::Bare, body),
    };
    // Nothing yet to complete: offer what is worth reaching for, so that the
    // parenthesis is a menu to move through and not a blank.
    if text.is_empty() {
        let sides: &[char] = match form {
            Form::Above => &['>'],
            Form::Below => &['<'],
            _ => &['>', '<'],
        };
        let bang = if negated { "!" } else { "" };
        return sides
            .iter()
            .flat_map(|sign| {
                examples
                    .iter()
                    .map(move |example| format!("{bang}{sign}{example}"))
            })
            .flat_map(|typed| complete(kind, &typed, units, &[]))
            .collect();
    }
    let pieces: Vec<&str> = match form {
        Form::Range => text.split("..").collect(),
        Form::Set => text.split(',').collect(),
        _ => vec![text],
    };
    if form == Form::Range && pieces.len() != 2 {
        return Vec::new();
    }
    let Some((last, before)) = pieces.split_last() else {
        return Vec::new();
    };
    // An amount followed by another is finished, so it must name its unit; the
    // one still being typed is the one that completes.
    let mut settled: Vec<(String, u64)> = Vec::new();
    for piece in before {
        match amounts(piece, units, true).into_iter().next() {
            Some(found) => settled.push(found),
            None => return Vec::new(),
        }
    }
    let last = if last.is_empty() {
        // `10kB..` with nothing after: offer the examples for the end.
        examples
            .iter()
            .flat_map(|example| amounts(example, units, false))
            .collect()
    } else {
        amounts(last, units, false)
    };

    let sides: &[Form] = match form {
        Form::Bare => &[Form::Above, Form::Below],
        Form::Above => &[Form::Above],
        Form::Below => &[Form::Below],
        Form::Range => &[Form::Range],
        Form::Set => &[Form::Set],
    };
    let mut candidates = Vec::new();
    for side in sides {
        for (spelling, total) in &last {
            let mut typed: Vec<&(String, u64)> = settled.iter().collect();
            let own = (spelling.clone(), *total);
            typed.push(&own);
            let (text, choice) = match side {
                Form::Above => (format!(">{spelling}"), Choice::Above(*total)),
                Form::Below => (format!("<{spelling}"), Choice::Below(*total)),
                Form::Range => {
                    if typed[0].1 > typed[1].1 {
                        continue;
                    }
                    (
                        format!("{}..{}", typed[0].0, typed[1].0),
                        Choice::Between(typed[0].1, typed[1].1),
                    )
                }
                Form::Set => {
                    let mut worth: Vec<u64> = typed.iter().map(|(_, total)| *total).collect();
                    worth.sort_unstable();
                    worth.dedup();
                    (
                        typed
                            .iter()
                            .map(|(spelled, _)| spelled.as_str())
                            .collect::<Vec<_>>()
                            .join(","),
                        Choice::OneOf(worth),
                    )
                }
                Form::Bare => continue,
            };
            let (text, choice) = if negated {
                (format!("!{text}"), Choice::Not(Box::new(choice)))
            } else {
                (text, choice)
            };
            candidates.push(ValueCandidate {
                text,
                meaning: meaning(kind, &choice),
                value: Value::new(kind, choice),
            });
        }
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_provider::Completes;

    fn offered(kind: ValueKind, partial: &str) -> Vec<(String, Choice)> {
        ValuesProvider
            .value_candidates(kind, partial)
            .into_iter()
            .map(|c| (c.text, c.value.choice))
            .collect()
    }

    fn size(partial: &str) -> Vec<(String, Choice)> {
        offered(ValueKind::Size, partial)
    }

    fn age(partial: &str) -> Vec<(String, Choice)> {
        offered(ValueKind::Age, partial)
    }

    fn texts(found: Vec<(String, Choice)>) -> Vec<String> {
        found.into_iter().map(|(text, _)| text).collect()
    }

    #[test]
    fn a_complete_size_resolves_to_itself_first() {
        let found = size(">10MB");
        assert_eq!(found[0].0, ">10MB");
        assert_eq!(found[0].1, Choice::Above(10_000_000));
    }

    #[test]
    fn a_bare_size_is_offered_both_ways() {
        assert_eq!(texts(size("10MB")), [">10MB", "<10MB"]);
    }

    #[test]
    fn a_number_alone_is_completed_with_units_not_defaulted() {
        assert_eq!(
            texts(size(">10")),
            [">10b", ">10k", ">10kb", ">10m", ">10mb", ">10g", ">10gb"]
        );
    }

    #[test]
    fn a_unit_prefix_completes_and_keeps_what_was_typed_first() {
        assert_eq!(texts(size(">10M")), [">10M", ">10mb"]);
    }

    #[test]
    fn fractions_are_fixed_point() {
        assert_eq!(size(">1.5k")[0].1, Choice::Above(1_500));
        assert!(
            size(">1.5555k").is_empty(),
            "past three places is not offered"
        );
    }

    #[test]
    fn a_value_is_spoken_in_plain_words() {
        let said = |kind, partial| {
            ValuesProvider.value_candidates(kind, partial)[0]
                .meaning
                .clone()
        };
        assert_eq!(said(ValueKind::Size, ">10MB"), "over 10 MB");
        assert_eq!(said(ValueKind::Size, "<1.5k"), "under 1.5 kB");
        assert_eq!(said(ValueKind::Size, ">500b"), "over 500 B");
        assert_eq!(said(ValueKind::Age, "<2w"), "newer than 2 weeks");
        assert_eq!(said(ValueKind::Age, ">1d"), "older than 1 day");
        assert_eq!(said(ValueKind::Age, ">90min"), "older than 90 minutes");
    }

    #[test]
    fn nothing_typed_after_the_side_offers_examples_to_move_through() {
        assert_eq!(texts(size(">")), [">100kB", ">10MB", ">1GB"]);
        assert_eq!(texts(size("<")), ["<100kB", "<10MB", "<1GB"]);
        assert_eq!(size("").len(), 6);
        assert_eq!(texts(age(">")), [">1h", ">1d", ">1w", ">1mo"]);
    }

    #[test]
    fn nonsense_offers_nothing() {
        assert!(size("MB").is_empty());
        assert!(size(">10xyz").is_empty());
        assert!(size("1.2.3k").is_empty());
    }

    #[test]
    fn an_age_is_relative_seconds() {
        assert_eq!(age("<2w")[0].1, Choice::Below(1_209_600));
        assert_eq!(age(">3d")[0].1, Choice::Above(259_200));
    }

    #[test]
    fn m_is_minutes_for_an_age_and_megabytes_for_a_size() {
        assert_eq!(age(">5m")[0].1, Choice::Above(300));
        assert_eq!(size(">5m")[0].1, Choice::Above(5_000_000));
    }

    #[test]
    fn overflow_is_not_a_value() {
        assert!(size(">99999999999999999999gb").is_empty());
    }

    #[test]
    fn a_range_runs_between_two_amounts_both_ends_included() {
        let found = size("10kB..1MB");
        assert_eq!(found[0].0, "10kB..1MB");
        assert_eq!(found[0].1, Choice::Between(10_000, 1_000_000));
        // Still being typed: the last amount completes, the first is settled.
        assert_eq!(texts(size("10kB..1M")), ["10kB..1M", "10kB..1mb"]);
        // Nothing after the dots yet: examples, minus those that run backwards.
        assert_eq!(texts(age("1d..")), ["1d..1d", "1d..1w", "1d..1mo"]);
    }

    #[test]
    fn a_range_that_runs_backwards_or_has_an_unfinished_start_is_not_offered() {
        assert!(size("1MB..10kB").is_empty());
        assert!(
            size("10..1MB").is_empty(),
            "the first amount must say its unit"
        );
        assert!(size("1kB..2kB..3kB").is_empty());
    }

    #[test]
    fn a_set_is_any_of_its_amounts() {
        let found = size("1kB,2kB,4kB");
        assert_eq!(found[0].0, "1kB,2kB,4kB");
        assert_eq!(found[0].1, Choice::OneOf(vec![1_000, 2_000, 4_000]));
        assert_eq!(
            size("4kB,1kB,4kB")[0].1,
            Choice::OneOf(vec![1_000, 4_000]),
            "a set has no order and no repeats"
        );
    }

    #[test]
    fn a_bang_asks_for_everything_but() {
        let found = size("!10kB..1MB");
        assert_eq!(found[0].0, "!10kB..1MB");
        assert_eq!(
            found[0].1,
            Choice::Not(Box::new(Choice::Between(10_000, 1_000_000)))
        );
        assert_eq!(
            size("!>1GB")[0].1,
            Choice::Not(Box::new(Choice::Above(1_000_000_000)))
        );
        assert_eq!(
            texts(size("!")),
            ["!>100kB", "!>10MB", "!>1GB", "!<100kB", "!<10MB", "!<1GB"]
        );
    }

    #[test]
    fn ranges_sets_and_negations_are_spoken_plainly() {
        let said = |kind, partial| {
            ValuesProvider.value_candidates(kind, partial)[0]
                .meaning
                .clone()
        };
        assert_eq!(said(ValueKind::Size, "10kB..1MB"), "between 10 kB and 1 MB");
        assert_eq!(said(ValueKind::Size, "1kB,2kB,4kB"), "1 kB, 2 kB or 4 kB");
        assert_eq!(
            said(ValueKind::Size, "!10kB..1MB"),
            "not between 10 kB and 1 MB"
        );
        assert_eq!(said(ValueKind::Age, "!<1w"), "not newer than 1 week");
    }

    #[test]
    fn a_value_survives_its_trip_through_a_modifier_identity() {
        for choice in [
            Choice::Below(1_209_600),
            Choice::Above(7),
            Choice::Between(10, 20),
            Choice::OneOf(vec![1, 2, 3]),
            Choice::Not(Box::new(Choice::Between(10, 20))),
            Choice::Not(Box::new(Choice::Not(Box::new(Choice::OneOf(vec![5]))))),
        ] {
            let value = Value::new(ValueKind::Age, choice);
            let id = ModifierId::from_str("files:modified").with_value(&value);
            assert_eq!(
                id.split_value(),
                Some((ModifierId::from_str("files:modified"), value.clone())),
                "{value:?}"
            );
        }
        assert_eq!(ModifierId::from_str("files:dir").split_value(), None);
    }
}

#[cfg(test)]
mod number_tests {
    use super::*;
    use manifold_provider::Completes;

    fn number(partial: &str) -> Vec<(String, Choice)> {
        ValuesProvider
            .value_candidates(ValueKind::Number, partial)
            .into_iter()
            .map(|c| (c.text, c.value.choice))
            .collect()
    }

    #[test]
    fn a_plain_number_takes_bounds_ranges_sets_and_negation() {
        assert_eq!(number(">120")[0], (">120".to_string(), Choice::Above(120)));
        assert_eq!(
            number("60..90")[0],
            ("60..90".to_string(), Choice::Between(60, 90))
        );
        assert_eq!(number("80,100,120")[0].1, Choice::OneOf(vec![80, 100, 120]));
        assert_eq!(
            number("!>120")[0].1,
            Choice::Not(Box::new(Choice::Above(120)))
        );
        assert_eq!(number("120").len(), 2, "a bare number is offered both ways");
    }

    #[test]
    fn a_number_is_whole_and_has_no_unit() {
        assert!(number(">1.5").is_empty());
        assert!(number(">12kb").is_empty());
        assert!(number(">").len() >= 3);
        let said = &ValuesProvider.value_candidates(ValueKind::Number, "60..90")[0];
        assert_eq!(said.meaning, "between 60 and 90");
    }
}
