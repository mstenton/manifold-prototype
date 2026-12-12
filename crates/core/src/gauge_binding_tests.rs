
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
