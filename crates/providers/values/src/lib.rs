//! A Provider of typed values (§11.3, §12). It finds no Items. Asked to
//! complete the text inside `#size(` it answers what that text could mean, so
//! that every requirer of a Size or an Age gets one parser and one set of
//! completions, and none of them knows this crate exists (§4.1, §5.2).
//!
//! Everything here is a pure function of the typed text. Candidates are
//! generated on every keystroke from free context only (§11.2), so this reads
//! no clock and touches no filesystem: an Age stays *relative* ("older than
//! two weeks"), and whoever compares it to a file measures from its own now.

use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{Comparison, ModifierId, Value, ValueCandidate, ValueKind};

pub struct ValuesProvider;

impl Provider for ValuesProvider {
    fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        SearchResult::default()
    }

    fn value_candidates(&self, kind: ValueKind, partial: &str) -> Vec<ValueCandidate> {
        match kind {
            ValueKind::Size => complete(partial, SIZE_UNITS, SIZE_EXAMPLES, |amount, than| {
                Value::Size {
                    bytes: amount,
                    than,
                }
            }),
            ValueKind::Age => complete(partial, AGE_UNITS, AGE_EXAMPLES, |amount, than| {
                Value::Age {
                    seconds: amount,
                    than,
                }
            }),
        }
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

/// The value in plain words. Only this crate knows how a Size or an Age is
/// spoken, so the card and the chip that show it never format one themselves.
fn meaning(value: &Value) -> String {
    match *value {
        Value::Size { bytes, than } => {
            let side = match than {
                Comparison::Above => "over",
                Comparison::Below => "under",
            };
            format!("{side} {}", say_size(bytes))
        }
        Value::Age { seconds, than } => {
            let side = match than {
                Comparison::Above => "older than",
                Comparison::Below => "newer than",
            };
            format!("{side} {}", say_age(seconds))
        }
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

fn complete(
    partial: &str,
    units: Units,
    examples: &[&str],
    build: impl Fn(u64, Comparison) -> Value + Copy,
) -> Vec<ValueCandidate> {
    let (than, rest) = match partial.chars().next() {
        Some('>') => (Some(Comparison::Above), &partial[1..]),
        Some('<') => (Some(Comparison::Below), &partial[1..]),
        _ => (None, partial),
    };
    // Nothing yet after the side: offer what is worth reaching for.
    if rest.is_empty() {
        let sides = than.map_or(vec!['>', '<'], |side| {
            vec![if side == Comparison::Above { '>' } else { '<' }]
        });
        return sides
            .into_iter()
            .flat_map(|sign| {
                examples
                    .iter()
                    .map(move |example| format!("{sign}{example}"))
            })
            .flat_map(|text| complete(&text, units, &[], build))
            .collect();
    }
    let Some((thousandths, unit)) = number(rest) else {
        return Vec::new();
    };
    let unit_lower = unit.to_lowercase();
    // What this could be completed to, each with the unit it settles on.
    let mut spellings: Vec<(String, u64)> = Vec::new();
    for (names, per_unit) in units {
        for name in *names {
            if unit.is_empty() || name.starts_with(&unit_lower) {
                // Keep what was typed when it already names the unit.
                let text = if *name == unit_lower {
                    unit.to_string()
                } else {
                    name.to_string()
                };
                spellings.push((text, *per_unit));
            }
        }
    }
    // A typed unit that spells itself exactly leads, so the Cursor starts on
    // what was typed (§12).
    spellings.sort_by_key(|(text, _)| text.to_lowercase() != unit_lower);

    // With no side given, both are offered: `10MB` alone does not say
    // whether more or less is wanted.
    let sides = than.map_or(vec![Comparison::Above, Comparison::Below], |side| {
        vec![side]
    });
    let mut candidates = Vec::new();
    for side in sides {
        let sign = match side {
            Comparison::Above => '>',
            Comparison::Below => '<',
        };
        for (spelling, per_unit) in &spellings {
            let Some(total) = amount(thousandths, *per_unit) else {
                continue;
            };
            let digits = &rest[..rest.len() - unit.len()];
            candidates.push(ValueCandidate {
                // An unspecified unit is completed, never defaulted.
                text: format!("{sign}{digits}{spelling}"),
                value: build(total, side),
                meaning: meaning(&build(total, side)),
            });
        }
    }
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(partial: &str) -> Vec<(String, Value)> {
        ValuesProvider
            .value_candidates(ValueKind::Size, partial)
            .into_iter()
            .map(|c| (c.text, c.value))
            .collect()
    }

    fn age(partial: &str) -> Vec<(String, Value)> {
        ValuesProvider
            .value_candidates(ValueKind::Age, partial)
            .into_iter()
            .map(|c| (c.text, c.value))
            .collect()
    }

    #[test]
    fn a_complete_size_resolves_to_itself_first() {
        let found = size(">10MB");
        assert_eq!(found[0].0, ">10MB");
        assert_eq!(
            found[0].1,
            Value::Size {
                bytes: 10_000_000,
                than: Comparison::Above
            }
        );
    }

    #[test]
    fn a_bare_size_is_offered_both_ways() {
        let texts: Vec<_> = size("10MB").into_iter().map(|c| c.0).collect();
        assert_eq!(texts, [">10MB", "<10MB"]);
    }

    #[test]
    fn a_number_alone_is_completed_with_units_not_defaulted() {
        let texts: Vec<_> = size(">10").into_iter().map(|c| c.0).collect();
        assert_eq!(
            texts,
            [">10b", ">10k", ">10kb", ">10m", ">10mb", ">10g", ">10gb"]
        );
    }

    #[test]
    fn a_unit_prefix_completes_and_keeps_what_was_typed_first() {
        let texts: Vec<_> = size(">10M").into_iter().map(|c| c.0).collect();
        assert_eq!(texts, [">10M", ">10mb"]);
    }

    #[test]
    fn fractions_are_fixed_point() {
        assert_eq!(
            size(">1.5k")[0].1,
            Value::Size {
                bytes: 1_500,
                than: Comparison::Above
            }
        );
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
        let texts =
            |partial: &str| -> Vec<String> { size(partial).into_iter().map(|c| c.0).collect() };
        assert_eq!(texts(">"), [">100kB", ">10MB", ">1GB"]);
        assert_eq!(texts("<"), ["<100kB", "<10MB", "<1GB"]);
        assert_eq!(texts("").len(), 6);
        let ages: Vec<_> = age(">").into_iter().map(|c| c.0).collect();
        assert_eq!(ages, [">1h", ">1d", ">1w", ">1mo"]);
    }

    #[test]
    fn nonsense_offers_nothing() {
        assert!(size("MB").is_empty());
        assert!(size(">10xyz").is_empty());
        assert!(size("1.2.3k").is_empty());
    }

    #[test]
    fn an_age_is_relative_seconds() {
        assert_eq!(
            age("<2w")[0].1,
            Value::Age {
                seconds: 1_209_600,
                than: Comparison::Below
            }
        );
        assert_eq!(
            age(">3d")[0].1,
            Value::Age {
                seconds: 259_200,
                than: Comparison::Above
            }
        );
    }

    #[test]
    fn m_is_minutes_for_an_age_and_megabytes_for_a_size() {
        assert_eq!(
            age(">5m")[0].1,
            Value::Age {
                seconds: 300,
                than: Comparison::Above
            }
        );
        assert_eq!(
            size(">5m")[0].1,
            Value::Size {
                bytes: 5_000_000,
                than: Comparison::Above
            }
        );
    }

    #[test]
    fn overflow_is_not_a_value() {
        assert!(size(">99999999999999999999gb").is_empty());
    }

    #[test]
    fn a_value_survives_its_trip_through_a_modifier_identity() {
        let value = Value::Age {
            seconds: 1_209_600,
            than: Comparison::Below,
        };
        let id = ModifierId::from_str("files:modified").with_value(&value);
        assert_eq!(
            id.split_value(),
            Some((ModifierId::from_str("files:modified"), value))
        );
        assert_eq!(ModifierId::from_str("files:dir").split_value(), None);
    }
}
