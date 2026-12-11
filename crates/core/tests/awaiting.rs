//! A Provider whose answer is still on its way says so, and the entry says what
//! is being waited for (§7.1). It is the third state beside a list with
//! something in it and one that is empty, and it is cleared by the answer and
//! by nothing else (§5.10).

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use manifold_core::Core;
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{Item, ItemId, ModifierId, PresentationHints, Unavailable};

/// Lists one item and, while `slow` is set, says it is waiting for more.
struct Slow {
    name: &'static str,
    waiting: Arc<AtomicBool>,
    fails: bool,
}

impl Provider for Slow {
    fn search(&self, query: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
        if query.is_empty() {
            return SearchResult::default();
        }
        SearchResult {
            items: vec![Item {
                identity: ItemId::from_str(self.name),
                kind: "Thing".to_string(),
                facets: Default::default(),
                attributes: Default::default(),
                provenance: self.name.to_string(),
                presentation_hints: PresentationHints {
                    found_in: None,
                    gauges: Default::default(),
                    glyph: "*".to_string(),
                    primary: self.name.to_string(),
                    supporting: Vec::new(),
                    bound_slots: Vec::new(),
                    trailing: Vec::new(),
                    visual: None,
                },
            }],
            reason: self.fails.then_some(Unavailable::TimedOut),
        }
    }

    fn awaiting(&self, query: &str, _: &dyn SourceAccess) -> Option<String> {
        (!query.is_empty() && self.waiting.load(Ordering::Relaxed)).then(|| self.name.to_string())
    }
}

fn core_of(providers: Vec<Slow>) -> Core {
    Core::new(
        providers
            .into_iter()
            .map(|slow| Box::new(slow) as Box<dyn Provider>)
            .collect(),
        Vec::new(),
        Vec::new(),
    )
    .unwrap()
}

fn busy(core: &mut Core) -> Option<String> {
    core.render().entry.busy.map(str::to_string)
}

#[test]
fn a_provider_still_waiting_is_named_in_the_entry_until_it_is_not() {
    let waiting = Arc::new(AtomicBool::new(true));
    let mut core = core_of(vec![Slow {
        name: "Alpha",
        waiting: Arc::clone(&waiting),
        fails: false,
    }]);

    assert_eq!(busy(&mut core), None, "nothing is asked of an empty entry");
    core.set_buffer("x");
    assert_eq!(busy(&mut core).as_deref(), Some("searching Alpha…"));
    // It is a note in the entry. The list is what the Provider returned.
    assert_eq!(core.render().cards.len(), 1);

    waiting.store(false, Ordering::Relaxed);
    core.set_buffer("xy");
    assert_eq!(busy(&mut core), None);
}

#[test]
fn several_providers_waiting_are_all_named_once_and_in_order() {
    let waiting = Arc::new(AtomicBool::new(true));
    let provider = |name| Slow {
        name,
        waiting: Arc::clone(&waiting),
        fails: false,
    };
    let mut core = core_of(vec![provider("Alpha"), provider("Beta")]);
    core.set_buffer("x");
    assert_eq!(busy(&mut core).as_deref(), Some("searching Alpha, Beta…"));
}

#[test]
fn a_search_that_has_already_failed_is_not_also_said_to_be_waiting() {
    let waiting = Arc::new(AtomicBool::new(true));
    let mut core = core_of(vec![Slow {
        name: "Alpha",
        waiting,
        fails: true,
    }]);
    core.set_buffer("x");
    assert_eq!(busy(&mut core), None);
}
