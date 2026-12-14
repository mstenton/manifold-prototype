//! Searching YouTube end to end (§7.1): a search that takes seconds is never
//! waited for. The typed text's own card is there at once, the entry says what
//! is still coming, and the videos arrive into the list beneath it when the
//! answer lands, with nothing moving under the cursor (§5.12).

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use manifold_adapter_web::UrlAdapter;
use manifold_core::{Core, Intent};
use manifold_integrator_youtube::YoutubeIntegrator;
use manifold_protocols::Video;
use manifold_provider_web::SearchProvider;
use manifold_vocab::Unavailable;

fn video(id: &str, title: &str) -> Video {
    Video {
        id: id.to_string(),
        title: title.to_string(),
        channel: Some("Chan".to_string()),
        seconds: Some(754),
        views: Some(1_234_567),
        published: Some("2y ago".to_string()),
        url: format!("https://www.youtube.com/watch?v={id}"),
        thumbnail: None,
        picture: None,
    }
}

struct Searches {
    asked: Arc<AtomicUsize>,
    text: Arc<Mutex<Vec<String>>>,
}

fn core_answering(answer: Result<Vec<Video>, Unavailable>) -> (Core, Searches) {
    let asked = Arc::new(AtomicUsize::new(0));
    let text = Arc::new(Mutex::new(Vec::new()));
    let (count, said) = (Arc::clone(&asked), Arc::clone(&text));
    let integrator = YoutubeIntegrator::with(
        Arc::new(move |typed: &str| {
            count.fetch_add(1, Ordering::Relaxed);
            said.lock().unwrap().push(typed.to_string());
            // The time a real search takes, at a scale a test can afford.
            std::thread::sleep(Duration::from_millis(150));
            answer.clone()
        }),
        Arc::new(|_, _| false),
        std::env::temp_dir().join("manifold-core-youtube-none"),
    );
    let core = video_core(integrator);
    (core, Searches { asked, text })
}

fn video_core(integrator: YoutubeIntegrator) -> Core {
    let mut core = Core::new(
        vec![Box::new(SearchProvider::new(
            "https://general.example/?q={query}".into(),
            false,
            Some("https://www.youtube.com/results?search_query={query}"),
        ))],
        vec![Box::new(UrlAdapter)],
        vec![Box::new(integrator)],
    )
    .unwrap();
    core.begin("@web #youtube");
    core
}

fn primaries(core: &mut Core) -> Vec<String> {
    core.render()
        .cards
        .iter()
        .map(|card| card.spec.primary.clone())
        .collect()
}

fn busy(core: &mut Core) -> Option<String> {
    core.render().entry.busy.map(str::to_string)
}

/// Lets what has arrived reach Core, until nothing is awaited or time is up.
fn until_arrived(
    core: &mut Core,
    events: &std::sync::mpsc::Receiver<manifold_vocab::IntegratorEvent>,
) {
    let until = Instant::now() + Duration::from_secs(10);
    while busy(core).is_some() && Instant::now() < until {
        if let Ok(event) = events.recv_timeout(Duration::from_millis(200)) {
            core.handle_event(event);
        }
    }
}

#[test]
fn the_first_frame_does_not_wait_and_the_videos_arrive_beneath_the_typed_card() {
    let (mut core, searches) = core_answering(Ok(vec![video("a1", "One"), video("b2", "Two")]));
    let events = core.take_event_receiver().expect("one receiver");

    let started = Instant::now();
    core.set_buffer("rust");
    let first = primaries(&mut core);
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "the keystroke is answered at once, not after the search: {:?}",
        started.elapsed()
    );
    // Only the typed text's card, which Enter can already use, and the entry
    // says what is still coming. Empty is not what this is.
    assert_eq!(first, ["Search YouTube for rust"]);
    assert_eq!(busy(&mut core).as_deref(), Some("searching YouTube…"));

    until_arrived(&mut core, &events);

    assert_eq!(
        primaries(&mut core),
        ["Search YouTube for rust", "One", "Two"],
        "the typed card stays first and the videos come in beneath it"
    );
    assert_eq!(busy(&mut core), None, "nothing is awaited once it landed");
    assert_eq!(searches.asked.load(Ordering::Relaxed), 1);
}

#[test]
fn only_the_text_typing_stopped_at_is_searched() {
    let (mut core, searches) = core_answering(Ok(vec![video("a1", "One")]));
    let events = core.take_event_receiver().expect("one receiver");
    for text in ["rus", "rust", "rust t", "rust tu"] {
        core.set_buffer(text);
        core.render();
    }
    until_arrived(&mut core, &events);
    assert_eq!(*searches.text.lock().unwrap(), ["rust tu"]);
    assert_eq!(primaries(&mut core), ["Search YouTube for rust tu", "One"]);
}

#[test]
fn text_too_short_to_be_worth_sending_asks_nothing_and_is_not_awaited() {
    let (mut core, searches) = core_answering(Ok(Vec::new()));
    core.set_buffer("ru");
    assert_eq!(primaries(&mut core), ["Search YouTube for ru"]);
    assert_eq!(busy(&mut core), None);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(searches.asked.load(Ordering::Relaxed), 0);
}

#[test]
fn a_search_that_failed_says_so_and_stops_being_awaited() {
    let (mut core, _) = core_answering(Err(Unavailable::TimedOut));
    let events = core.take_event_receiver().expect("one receiver");
    core.set_buffer("rust");
    core.render();
    until_arrived(&mut core, &events);

    assert_eq!(busy(&mut core), None);
    let frame = core.render();
    assert_eq!(frame.cards.len(), 1);
    assert_eq!(frame.cards[0].spec.supporting, ["Videos timed out"]);
}

#[test]
fn nothing_found_is_an_answer_and_is_not_the_busy_state() {
    let (mut core, _) = core_answering(Ok(Vec::new()));
    let events = core.take_event_receiver().expect("one receiver");
    core.set_buffer("zzzzzz");
    assert!(busy(&mut core).is_some());
    until_arrived(&mut core, &events);
    assert_eq!(busy(&mut core), None);
    assert_eq!(primaries(&mut core), ["Search YouTube for zzzzzz"]);
}

#[test]
fn a_video_offers_what_an_address_offers_and_plays_by_default() {
    let (mut core, _) = core_answering(Ok(vec![video("a1", "One")]));
    let events = core.take_event_receiver().expect("one receiver");
    core.set_buffer("rust");
    core.render();
    until_arrived(&mut core, &events);

    core.handle_intent(Intent::CursorDown);
    core.handle_intent(Intent::ShowActions);
    let frame = core.render();
    let labels: Vec<_> = frame
        .cards
        .iter()
        .map(|card| card.spec.primary.as_str())
        .collect();
    for wanted in ["Open", "Copy URL"] {
        assert!(labels.contains(&wanted), "{wanted} in {labels:?}");
    }
    // The panel is the video's: its name and what is known of it.
    let panel = frame.panel.expect("an item Layer has a panel");
    assert_eq!(panel.spec.heading.value, "One");
    let rows: Vec<_> = panel
        .spec
        .fields
        .iter()
        .map(|field| (field.label.as_str(), field.value.value.as_str()))
        .collect();
    assert!(rows.contains(&("Channel", "Chan")), "{rows:?}");
    assert!(rows.contains(&("Length", "12:34")), "{rows:?}");
    assert!(rows.contains(&("Views", "1.2M views")), "{rows:?}");
}

#[test]
fn cards_are_shown_before_their_pictures_and_keep_their_shape_when_they_land() {
    let directory = std::env::temp_dir().join(format!("manifold-core-yt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    // Holds downloads until the test lets them go.
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let held = Arc::clone(&gate);
    let integrator = YoutubeIntegrator::with(
        Arc::new(|_: &str| {
            Ok(["a1", "b2"]
                .map(|id| Video {
                    thumbnail: Some(format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")),
                    ..video(id, id)
                })
                .to_vec())
        }),
        Arc::new(move |_: &str, to: &std::path::Path| {
            let (open, changed) = &*held;
            drop(changed.wait_while(open.lock().unwrap(), |open| !*open));
            std::fs::write(to, b"jpeg").is_ok()
        }),
        directory.clone(),
    );
    let mut core = video_core(integrator);
    let events = core.take_event_receiver().expect("one receiver");
    core.set_buffer("rust");
    core.render();
    until_arrived(&mut core, &events);

    // The videos are up and no picture is: each card already has the place its
    // picture will fill, so that it does not change shape when it lands.
    let shapes = |core: &mut Core| -> Vec<_> {
        core.render()
            .cards
            .iter()
            .map(|card| {
                (
                    card.spec.primary.clone(),
                    card.spec.supporting.clone(),
                    card.spec.visual.clone(),
                )
            })
            .collect()
    };
    let before = shapes(&mut core);
    let wells: Vec<_> = before
        .iter()
        .skip(1)
        .map(|(_, _, visual)| visual.as_ref().map(|visual| visual.image.clone()))
        .collect();
    assert_eq!(
        wells,
        [
            Some(directory.join("a1.jpg")),
            Some(directory.join("b2.jpg"))
        ]
    );
    assert!(!directory.join("a1.jpg").exists());

    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    let until = Instant::now() + Duration::from_secs(10);
    let mut redrawn = false;
    while !redrawn && Instant::now() < until {
        if let Ok(event) = events.recv_timeout(Duration::from_millis(100)) {
            redrawn |= core.handle_event(event);
        }
        redrawn |= core.run_due_live_reruns();
    }
    assert!(redrawn, "Core asked for a frame when a picture landed");
    std::thread::sleep(Duration::from_millis(250));
    core.run_due_live_reruns();

    assert!(directory.join("a1.jpg").is_file() && directory.join("b2.jpg").is_file());
    // The same cards: what a Frontend lays out from is untouched.
    assert_eq!(shapes(&mut core), before);
    let _ = std::fs::remove_dir_all(&directory);
}
