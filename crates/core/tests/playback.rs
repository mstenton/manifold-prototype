use std::{
    collections::BTreeSet,
    fs,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use manifold_adapter::Adapter;
use manifold_adapter_media::MediaAdapter;
use manifold_core::{Core, Intent};
use manifold_integrator::Integrator;
use manifold_protocols::{
    PlaybackAvailabilityRequest, PlaybackStateRequest, PlaybackTransportRequest,
};
use manifold_provider::{Provider, SearchResult, SourceAccess};
use manifold_vocab::{
    Action, ActionId, CardKey, Exposure, IntegratorEvent, Item, ItemId, Lease, LeaseElement,
    LiveOrdering, LiveResultSet, Outcome, PremiseRequest, PresentationHints, RequestKind, Section,
    SectionId, SubscriptionName, Unavailable,
};

const AVAILABILITY_REQUEST: &str = "playback-available";
const STATE_REQUEST: &str = "playback-state";
const TRANSPORT_REQUEST: &str = "playback-transport";
const PLAYER_SUBSCRIPTION: &str = "music.mpd.player";

/// The media Adapter with its transport promoted into a section (§11.2). It
/// suggests keys instead; promotion remains part of the model, so it is still
/// exercised here.
struct Promoted;

impl Adapter for Promoted {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let mut actions = MediaAdapter.actions(subject);
        for action in &mut actions {
            action.exposure = Exposure::SelectionViewSection(SectionId("playback".to_string()));
        }
        // The order these tests walk.
        actions.sort_by_key(|action| {
            ["play", "pause", "next", "previous"]
                .iter()
                .position(|id| action.id == ActionId::from_str(id))
        });
        actions
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<manifold_vocab::InvocationRequest> {
        MediaAdapter.invoke(action_id, subject, argument)
    }
}

struct PlaybackProvider;

impl Provider for PlaybackProvider {
    fn arranges(&self) -> Option<&dyn manifold_provider::Arranges> {
        Some(self)
    }

    fn search(
        &self,
        _: &str,
        _: &[manifold_vocab::ModifierId],
        _: &dyn SourceAccess,
    ) -> SearchResult {
        SearchResult {
            items: vec![player(), queue_entry()],
            reason: None,
        }
    }
}

impl manifold_provider::Arranges for PlaybackProvider {
    fn sections(&self) -> Vec<Section> {
        vec![
            Section {
                id: SectionId("playback".to_string()),
                heading: "Playback".to_string(),
                holds_in_search: false,
            },
            Section {
                id: SectionId("queue".to_string()),
                heading: "Queue".to_string(),
                holds_in_search: false,
            },
        ]
    }
    fn section_for(&self, item: &Item) -> Option<SectionId> {
        if item
            .facets
            .contains(&manifold_vocab::Facet("media".to_string()))
        {
            Some(SectionId("playback".to_string()))
        } else {
            Some(SectionId("queue".to_string()))
        }
    }
    fn live_result_sets(&self) -> Vec<LiveResultSet> {
        vec![LiveResultSet {
            section: Some(SectionId("playback".to_string())),
            subscription: SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
            ordering: LiveOrdering::Stable,
        }]
    }
}

fn player() -> Item {
    Item {
        identity: ItemId::from_str("player"),
        kind: "Player".to_string(),
        facets: BTreeSet::from([
            manifold_vocab::Facet("media".to_string()),
            manifold_vocab::Facet("audio".to_string()),
        ]),
        attributes: Default::default(),
        provenance: "test".to_string(),
        presentation_hints: PresentationHints::default(),
    }
}

fn queue_entry() -> Item {
    Item {
        identity: ItemId::from_str("queue-entry"),
        kind: "Track".to_string(),
        facets: BTreeSet::from([manifold_vocab::Facet("queue-entry".to_string())]),
        attributes: Default::default(),
        provenance: "test".to_string(),
        presentation_hints: PresentationHints::default(),
    }
}

struct FlakyPlaybackIntegrator {
    available: Arc<Mutex<bool>>,
    probes: Arc<AtomicUsize>,
    invoked: Arc<Mutex<bool>>,
}

impl Integrator for FlakyPlaybackIntegrator {
    fn serves(&self) -> Vec<RequestKind> {
        vec![RequestKind(TRANSPORT_REQUEST.to_string())]
    }

    fn invoke(&self, request: &manifold_vocab::InvocationRequest) -> Result<Outcome, Unavailable> {
        if request
            .payload
            .downcast_ref::<PlaybackTransportRequest>()
            .is_none()
        {
            return Err(Unavailable::Failed);
        }
        *self.invoked.lock().unwrap() = true;
        Ok(Outcome::Succeeded)
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![
            RequestKind(AVAILABILITY_REQUEST.to_string()),
            RequestKind(STATE_REQUEST.to_string()),
        ]
    }

    fn subscriptions(&self) -> Vec<SubscriptionName> {
        vec![SubscriptionName(PLAYER_SUBSCRIPTION.to_string())]
    }

    fn probe(&self, request: &PremiseRequest) -> Result<bool, Unavailable> {
        self.probes.fetch_add(1, Ordering::Relaxed);
        if request
            .payload
            .downcast_ref::<PlaybackAvailabilityRequest>()
            .is_none()
            && request
                .payload
                .downcast_ref::<PlaybackStateRequest>()
                .is_none()
        {
            return Err(Unavailable::Failed);
        }
        Ok(*self.available.lock().unwrap())
    }

    fn probe_freshness(&self, kind: RequestKind) -> std::time::Duration {
        if kind == RequestKind(STATE_REQUEST.to_string()) {
            std::time::Duration::from_millis(100)
        } else {
            std::time::Duration::from_secs(1)
        }
    }
}

#[test]
fn adapter_source_and_manifest_do_not_name_the_program_integrator() {
    let adapter = format!("{}/../adapters/media", env!("CARGO_MANIFEST_DIR"));
    let forbidden = "mpd";
    for path in ["src/lib.rs", "Cargo.toml"] {
        let source = fs::read_to_string(format!("{adapter}/{path}")).unwrap();
        assert!(!source.to_ascii_lowercase().contains(forbidden));
    }
}

#[test]
fn transport_is_routed_by_serves_and_rechecked_before_invocation() {
    let available = Arc::new(Mutex::new(true));
    let invoked = Arc::new(Mutex::new(false));
    let mut core = Core::new(
        vec![Box::new(PlaybackProvider)],
        vec![Box::new(Promoted)],
        vec![Box::new(FlakyPlaybackIntegrator {
            available: Arc::clone(&available),
            probes: Arc::new(AtomicUsize::new(0)),
            invoked: Arc::clone(&invoked),
        })],
    )
    .unwrap();

    let presentation = core.render();
    assert_eq!(
        presentation
            .sections
            .iter()
            .map(|section| section.heading.as_deref())
            .collect::<Vec<_>>(),
        [Some("Playback"), Some("Queue")]
    );
    assert!(
        !*invoked.lock().unwrap(),
        "the first checkpoint only offers the action"
    );

    core.handle_intent(Intent::Activate);
    core.render();
    *available.lock().unwrap() = false;
    std::thread::sleep(std::time::Duration::from_secs(1));
    core.handle_intent(Intent::Activate);
    assert_eq!(core.last_outcome(), Some(&Err(Unavailable::NotApplicable)));
    assert!(
        !*invoked.lock().unwrap(),
        "the failed second checkpoint must not invoke transport"
    );
}

#[test]
fn cursor_traverses_cards_in_their_section_render_order() {
    let probes = Arc::new(AtomicUsize::new(0));
    let mut core = Core::new(
        vec![Box::new(PlaybackProvider)],
        vec![Box::new(Promoted)],
        vec![Box::new(FlakyPlaybackIntegrator {
            available: Arc::new(Mutex::new(true)),
            probes: Arc::clone(&probes),
            invoked: Arc::new(Mutex::new(false)),
        })],
    )
    .unwrap();

    let expected = [
        CardKey::Item(ItemId::from_str("player")),
        CardKey::Action(ActionId::from_str("play")),
        CardKey::Action(ActionId::from_str("pause")),
        CardKey::Action(ActionId::from_str("next")),
        CardKey::Action(ActionId::from_str("previous")),
        CardKey::Item(ItemId::from_str("queue-entry")),
    ];

    for (index, expected) in expected.into_iter().enumerate() {
        let before = probes.load(Ordering::Relaxed);
        let presentation = core.render();
        let cursor = presentation
            .sections
            .iter()
            .flat_map(|section| &section.cards)
            .find(|card| card.cursor)
            .map(|card| card.key.clone());
        assert_eq!(cursor, Some(expected));
        if index > 0 {
            assert_eq!(
                probes.load(Ordering::Relaxed),
                before,
                "cursor-only render adds no probes"
            );
        }
        core.handle_intent(Intent::CursorDown);
    }
}

#[test]
fn player_invalidation_keeps_the_cursor_on_a_promoted_action() {
    let mut core = Core::new(
        vec![Box::new(PlaybackProvider)],
        vec![Box::new(Promoted)],
        vec![Box::new(FlakyPlaybackIntegrator {
            available: Arc::new(Mutex::new(true)),
            probes: Arc::new(AtomicUsize::new(0)),
            invoked: Arc::new(Mutex::new(false)),
        })],
    )
    .unwrap();
    core.render();
    for _ in 0..4 {
        core.handle_intent(Intent::CursorDown);
    }
    assert!(core.handle_event(IntegratorEvent::Invalidate(Lease {
        element: LeaseElement::Section(SectionId("playback".to_string())),
        subscription: SubscriptionName(PLAYER_SUBSCRIPTION.to_string()),
    })));
    std::thread::sleep(std::time::Duration::from_millis(110));
    let presentation = core.render();
    assert!(
        presentation
            .sections
            .iter()
            .flat_map(|section| &section.cards)
            .any(|card| card.cursor && card.key == CardKey::Action(ActionId::from_str("previous")))
    );
}
