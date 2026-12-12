//! §10.1, §12: one request, several Providers that can answer it. `#running`
//! is offered by apps and by games and means the same thing to both, so it is
//! one card, committing it asks both, and what it leaves out of the result it
//! also leaves out of what is offered next.

use manifold_core::{Core, Intent};
use manifold_provider::{Provider, SearchResult, SigilCandidate, SourceAccess};
use manifold_vocab::{
    Item, ItemId, Modifier, ModifierId, PresentationHints, Registrations, ScopeName,
};

/// A domain that offers the Modifier names it is given and, for a request, shows
/// one item per thing it has that the active Modifiers allow. A Modifier is
/// honoured by being its own: it shows its `running` things only under
/// `<name>:running`, and refuses anything else it is handed.
struct Domain {
    name: &'static str,
    modifiers: &'static [&'static str],
    all: &'static [&'static str],
    running: &'static [&'static str],
}

impl Domain {
    fn id(&self, modifier: &str) -> ModifierId {
        ModifierId::from_str(&format!("{}:{modifier}", self.name))
    }
}

fn item(name: &str) -> Item {
    Item {
        identity: ItemId::from_str(name),
        kind: "Thing".to_string(),
        facets: Default::default(),
        attributes: Default::default(),
        provenance: "test".to_string(),
        presentation_hints: PresentationHints {
            primary: name.to_string(),
            ..Default::default()
        },
    }
}

impl Provider for Domain {
    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            scope: Some(ScopeName(self.name.to_string())),
            ..Registrations::default()
        }
    }

    fn search(&self, _: &str, modifiers: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        // Handed an identity that is not its own, a Provider would be broken:
        // Core is meant to forward each only what it authored.
        assert!(
            modifiers
                .iter()
                .all(|m| m.members().is_none() && self.modifiers.iter().any(|n| *m == self.id(n))),
            "{} was handed {modifiers:?}",
            self.name
        );
        let things = if modifiers.contains(&self.id("running")) {
            self.running
        } else {
            self.all
        };
        SearchResult {
            items: things.iter().map(|name| item(name)).collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Completes for Domain {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        self.modifiers
            .iter()
            .filter(|name| name.starts_with(partial))
            .map(|name| {
                SigilCandidate::Modifier(Modifier::new(self.id(name), &format!("#{name}"), "#"))
            })
            .collect()
    }
}

fn core() -> Core {
    Core::new(
        vec![
            Box::new(Domain {
                name: "apps",
                modifiers: &["running", "pinned"],
                all: &["firefox", "kitty", "vlc"],
                running: &["firefox", "kitty"],
            }),
            Box::new(Domain {
                name: "games",
                modifiers: &["running", "installed"],
                all: &["doom", "celeste"],
                running: &["doom"],
            }),
            Box::new(Domain {
                name: "files",
                modifiers: &["size"],
                all: &["notes.txt"],
                running: &[],
            }),
        ],
        Vec::new(),
        Vec::new(),
    )
    .unwrap()
}

fn type_in(core: &mut Core, text: &str) {
    for character in text.chars() {
        core.handle_intent(Intent::Insert(character));
        core.render();
    }
}

fn tokens(core: &mut Core) -> Vec<String> {
    core.render()
        .entry
        .tokens
        .iter()
        .map(|token| token.label.clone())
        .collect()
}

fn shown(core: &mut Core) -> Vec<String> {
    let mut names: Vec<_> = core
        .render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect();
    names.sort();
    names
}

#[test]
fn a_request_two_providers_offer_is_one_card() {
    let mut core = core();
    type_in(&mut core, "#runn");
    assert_eq!(shown(&mut core), ["#running"]);
}

#[test]
fn typing_it_out_commits_it_once() {
    let mut core = core();
    type_in(&mut core, "#running ");
    assert_eq!(tokens(&mut core), ["running"]);
}

#[test]
fn it_asks_every_provider_that_offered_it_and_only_those() {
    let mut core = core();
    type_in(&mut core, "#running ");
    assert_eq!(shown(&mut core), ["doom", "firefox", "kitty"]);
}

#[test]
fn what_is_offered_next_is_only_what_the_remaining_providers_can_answer() {
    let mut core = core();
    type_in(&mut core, "#running ");
    type_in(&mut core, "#");
    let offered = shown(&mut core);
    // Both of the Providers still contributing offer `#running`; the files
    // Provider, which was left out, offers nothing further.
    assert!(offered.contains(&"#pinned".to_string()), "{offered:?}");
    assert!(offered.contains(&"#installed".to_string()), "{offered:?}");
    assert!(!offered.contains(&"#size".to_string()), "{offered:?}");
}

#[test]
fn a_request_only_one_provider_offers_leaves_the_others_out_of_both() {
    let mut core = core();
    type_in(&mut core, "#pinned ");
    assert_eq!(tokens(&mut core), ["pinned"]);
    // Only apps can answer it; games and files neither contribute nor offer.
    assert_eq!(shown(&mut core), ["firefox", "kitty", "vlc"]);
    type_in(&mut core, "#");
    let offered = shown(&mut core);
    assert!(offered.contains(&"#running".to_string()), "{offered:?}");
    assert!(!offered.contains(&"#installed".to_string()), "{offered:?}");
    assert!(!offered.contains(&"#size".to_string()), "{offered:?}");
}

#[test]
fn removing_it_restores_everything_that_was_left_out() {
    let mut core = core();
    type_in(&mut core, "#running ");
    // One Backspace pops the chip back to text; the rest clears the text.
    for _ in 0.."#running".len() + 1 {
        core.handle_intent(Intent::DeleteBackward);
        core.render();
    }
    assert!(tokens(&mut core).is_empty());
    type_in(&mut core, "#");
    let offered = shown(&mut core);
    assert!(offered.contains(&"#size".to_string()), "{offered:?}");
    assert!(offered.contains(&"#installed".to_string()), "{offered:?}");
}

#[test]
fn two_requests_narrow_together() {
    let mut core = core();
    type_in(&mut core, "#running #pinned ");
    assert_eq!(tokens(&mut core), ["running", "pinned"]);
    // Only apps offers both, so only apps answers.
    assert_eq!(shown(&mut core), ["firefox", "kitty"]);
}
