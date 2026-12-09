//! A bound value that changes flashes toward a highlight colour and settles
//! back, so a live card's movement is seen without being watched for (§10.5).
//! Only paint changes: no width or shape does, so nothing reflows (§5.12).

use std::collections::BTreeSet;

use manifold_frontend::PresentedCard;
use manifold_vocab::{CardSlot, CardSpec};

use crate::theme::{PULSE, Rgba};

/// How much of the highlight a changed card's bound slots carry now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pulse {
    /// 255 as the value changes, falling to nothing.
    pub strength: u8,
    pub slots: BTreeSet<CardSlot>,
}

impl Pulse {
    /// `base`, moved toward the highlight if `slot` is one that changed.
    pub(crate) fn tint(&self, slot: &CardSlot, base: Rgba) -> Rgba {
        if self.slots.contains(slot) {
            base.mixed(PULSE, self.strength)
        } else {
            base
        }
    }
}

/// What a slot currently shows. None where the card has no such slot.
fn slot_text<'a>(spec: &'a CardSpec, slot: &CardSlot) -> Option<&'a str> {
    match slot {
        CardSlot::Glyph => Some(&spec.glyph),
        CardSlot::Primary => Some(&spec.primary),
        CardSlot::Marker(index) => spec.markers.get(*index).map(String::as_str),
        CardSlot::Supporting(index) => spec.supporting.get(*index).map(String::as_str),
        // A gauge moves on every sample; flashing it would be noise.
        CardSlot::Meter | CardSlot::Series | CardSlot::Status => None,
    }
}

/// What each of a card's bound slots shows now.
pub(crate) fn bound_values(card: &PresentedCard) -> Vec<(CardSlot, String)> {
    // The marker a gauge speaks through changes with every reading, so
    // flashing it would flash the card forever.
    let gauges = &card.spec.gauges;
    let spoken: Vec<usize> = [
        gauges.meter.as_ref().map(|gauge| gauge.text),
        gauges.series.as_ref().map(|gauge| gauge.text),
        gauges.status.as_ref().map(|gauge| gauge.text),
    ]
    .into_iter()
    .flatten()
    .collect();
    card.spec
        .bound_slots
        .iter()
        .filter(|bound| !matches!(bound.slot, CardSlot::Marker(index) if spoken.contains(&index)))
        .filter_map(|bound| {
            let text = slot_text(&card.spec, &bound.slot)?;
            Some((bound.slot.clone(), text.to_string()))
        })
        .collect()
}

/// The slots whose text differs between two readings of one card.
pub(crate) fn changed(
    before: &[(CardSlot, String)],
    after: &[(CardSlot, String)],
) -> BTreeSet<CardSlot> {
    after
        .iter()
        .filter(|(slot, text)| {
            before
                .iter()
                .find(|(was, _)| was == slot)
                .is_some_and(|(_, was)| was != text)
        })
        .map(|(slot, _)| slot.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(values: &[(CardSlot, &str)]) -> Vec<(CardSlot, String)> {
        values
            .iter()
            .map(|(slot, text)| (slot.clone(), text.to_string()))
            .collect()
    }

    #[test]
    fn only_a_slot_whose_text_moved_is_reported() {
        let before = reading(&[(CardSlot::Primary, "Song"), (CardSlot::Marker(0), "1:00")]);
        let after = reading(&[(CardSlot::Primary, "Song"), (CardSlot::Marker(0), "1:01")]);
        assert_eq!(
            changed(&before, &after),
            BTreeSet::from([CardSlot::Marker(0)])
        );
        assert!(changed(&after, &after).is_empty());
    }

    #[test]
    fn a_slot_seen_for_the_first_time_is_not_a_change() {
        let after = reading(&[(CardSlot::Primary, "Song")]);
        assert!(changed(&[], &after).is_empty());
    }

    #[test]
    fn a_pulse_tints_only_the_slots_it_names() {
        let pulse = Pulse {
            strength: 255,
            slots: BTreeSet::from([CardSlot::Primary]),
        };
        let base = Rgba(100, 100, 100, 255);
        assert_ne!(pulse.tint(&CardSlot::Primary, base).2, base.2);
        assert_eq!(pulse.tint(&CardSlot::Glyph, base).2, base.2);
        let done = Pulse {
            strength: 0,
            ..pulse
        };
        assert_eq!(done.tint(&CardSlot::Primary, base).2, base.2);
    }

    #[test]
    fn the_marker_a_gauge_speaks_through_is_not_watched_for_changes() {
        use manifold_vocab::{BoundSlot, Gauges, Meter, SubscriptionName};
        let bind = |slot| BoundSlot {
            slot,
            subscription: SubscriptionName("system.memory".into()),
            field: "x".into(),
        };
        let mut card = crate::fixtures::card("Memory");
        card.spec.markers = vec!["40%".into(), "other".into()];
        card.spec.bound_slots = vec![
            bind(CardSlot::Marker(0)),
            bind(CardSlot::Marker(1)),
            bind(CardSlot::Primary),
        ];
        card.spec.gauges = Gauges {
            meter: Some(Meter {
                permille: 400,
                text: 0,
            }),
            ..Gauges::default()
        };
        let watched: Vec<_> = bound_values(&card)
            .into_iter()
            .map(|(slot, _)| slot)
            .collect();
        // Marker 0 moves with every reading; the rest still flash.
        assert_eq!(watched, [CardSlot::Marker(1), CardSlot::Primary]);
    }
}
