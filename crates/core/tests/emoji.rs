//! An emoji's item Layer (§9.4, §13.3): the panel leads with the glyph, and
//! its skin tones and similar emoji are the related cards.

use manifold_core::{Core, Intent};
use manifold_provider_emoji::EmojiProvider;
use manifold_vocab::VisualProminence;

fn core(test: &str) -> Core {
    let recent =
        std::env::temp_dir().join(format!("manifold-emoji-core-{}-{test}", std::process::id()));
    std::fs::write(&recent, "").unwrap();
    Core::new(
        vec![Box::new(EmojiProvider::new(recent))],
        Vec::new(),
        Vec::new(),
    )
    .unwrap()
}

#[test]
fn the_layer_of_an_emoji_leads_with_it_and_relates_its_tones_and_neighbours() {
    let mut core = core("layer");
    let cards = core.set_buffer("waving hand").cards;
    assert_eq!(cards[0].spec.glyph, "👋");
    core.handle_intent(Intent::Complete);

    let frame = core.render();
    let panel = frame.panel.expect("an item Layer has a panel");
    let visual = panel.spec.visual.as_ref().expect("a visual");
    assert_eq!(visual.glyph, "👋");
    assert_eq!(visual.prominence, VisualProminence::Dominant);
    assert!(
        panel
            .spec
            .fields
            .iter()
            .any(|field| field.label == "Code points" && field.value.value == "U+1F44B")
    );

    // Each relation is a section under its own name, not one list of both.
    let glyphs = |heading: &str| -> Vec<String> {
        frame
            .sections
            .iter()
            .find(|section| section.heading.as_deref() == Some(heading))
            .unwrap_or_else(|| panic!("a {heading} section"))
            .cards
            .iter()
            .map(|card| card.spec.glyph.clone())
            .collect()
    };
    let headings: Vec<_> = frame
        .sections
        .iter()
        .filter_map(|section| section.heading.as_deref())
        .collect();
    assert_eq!(headings, ["Skin tones", "Similar"]);
    // The five tones, in sequence, and then neighbours of their own.
    assert_eq!(
        glyphs("Skin tones"),
        ["👋🏻", "👋🏼", "👋🏽", "👋🏾", "👋🏿"].map(String::from)
    );
    assert!(!glyphs("Similar").is_empty());
}
