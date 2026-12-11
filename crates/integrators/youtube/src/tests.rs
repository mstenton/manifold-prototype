use std::sync::{Condvar, mpsc};

use manifold_vocab::{LeaseElement, SectionId};

use super::*;

fn video(id: &str, title: &str) -> Video {
    Video {
        id: id.to_string(),
        title: title.to_string(),
        channel: None,
        seconds: None,
        views: None,
        published: None,
        url: format!("https://www.youtube.com/watch?v={id}"),
        thumbnail: None,
        picture: None,
    }
}

fn lease(subscription: &str) -> Lease {
    Lease {
        element: LeaseElement::Section(SectionId("s".to_string())),
        subscription: SubscriptionName(subscription.to_string()),
    }
}

fn no_download() -> Arc<Download> {
    Arc::new(|_, _| false)
}

fn nowhere() -> PathBuf {
    std::env::temp_dir().join("manifold-youtube-test-nowhere")
}

#[test]
fn only_the_text_typing_stopped_at_is_searched_and_its_arrival_is_announced() {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&sent);
    let integrator = YoutubeIntegrator::with(
        Arc::new(move |text: &str| {
            record.lock().unwrap().push(text.to_string());
            Ok(vec![video("abc", &format!("about {text}"))])
        }),
        no_download(),
        nowhere(),
    );
    let (sender, events) = mpsc::channel();
    integrator.set_event_sender(sender);
    integrator.grant_lease(&lease(SEARCH_SUBSCRIPTION));
    // A lease on pictures is not told of searches.
    integrator.grant_lease(&lease(THUMBNAIL_SUBSCRIPTION));

    for text in ["r", "ru", "rus"] {
        assert_eq!(
            integrator.known(text),
            Ok(VideoSearch::Searching),
            "never waits"
        );
    }
    let told = events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        matches!(told, IntegratorEvent::Invalidate(l) if l.subscription.0 == SEARCH_SUBSCRIPTION)
    );
    assert!(events.recv_timeout(Duration::from_millis(100)).is_err());
    assert_eq!(
        integrator.known("rus"),
        Ok(VideoSearch::Found(vec![video("abc", "about rus")]))
    );
    assert_eq!(*sent.lock().unwrap(), ["rus"]);
}

#[test]
fn a_failure_is_said_and_asked_again_once_it_has_stood_long_enough() {
    let calls = Arc::new(Mutex::new(0));
    let count = Arc::clone(&calls);
    let integrator = YoutubeIntegrator::with(
        Arc::new(move |_: &str| {
            *count.lock().unwrap() += 1;
            Err(Unavailable::TimedOut)
        }),
        no_download(),
        nowhere(),
    );
    let (sender, events) = mpsc::channel();
    integrator.set_event_sender(sender);
    integrator.grant_lease(&lease(SEARCH_SUBSCRIPTION));

    assert_eq!(integrator.known("rust"), Ok(VideoSearch::Searching));
    events.recv_timeout(Duration::from_secs(5)).unwrap();
    // Said, and not asked for again within the time it is believed.
    assert_eq!(integrator.known("rust"), Err(Unavailable::TimedOut));
    assert_eq!(integrator.known("rust"), Err(Unavailable::TimedOut));
    assert_eq!(*calls.lock().unwrap(), 1);

    // Past it, the same text is searched again and not told the old failure.
    integrator
        .shared
        .state
        .lock()
        .unwrap()
        .answers
        .get_mut("rust")
        .unwrap()
        .0 = Instant::now() - FAILURE_STANDS - Duration::from_secs(1);
    assert_eq!(integrator.known("rust"), Ok(VideoSearch::Searching));
    events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(*calls.lock().unwrap(), 2);
}

#[test]
fn a_flat_search_is_read_into_videos() {
    let body = br#"{"entries": [
        {"id": "abc_-1", "title": "One", "channel": "Chan", "duration": 754.0,
         "view_count": 1234567, "thumbnails": [
            {"url": "https://i.ytimg.com/vi/abc_-1/small.jpg"},
            {"url": "https://i.ytimg.com/vi/abc_-1/large.jpg"}]},
        {"id": "live1", "title": "Live", "uploader": "Someone", "duration": null,
         "view_count": null},
        {"id": "../x", "title": "Not an id"},
        {"id": "nope", "title": ""},
        {"title": "No id"}
    ]}"#;
    let found = parse(body).unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].title, "One");
    assert_eq!(found[0].channel.as_deref(), Some("Chan"));
    assert_eq!(found[0].seconds, Some(754));
    assert_eq!(found[0].views, Some(1_234_567));
    assert_eq!(found[0].url, "https://www.youtube.com/watch?v=abc_-1");
    assert_eq!(
        found[0].thumbnail.as_deref(),
        Some("https://i.ytimg.com/vi/abc_-1/large.jpg")
    );
    // A live stream has no length, and the uploader stands in for the channel.
    assert_eq!(found[1].seconds, None);
    assert_eq!(found[1].channel.as_deref(), Some("Someone"));
    assert_eq!(parse(b"<html>"), Err(Unavailable::Failed));
    assert_eq!(parse(b"{}"), Err(Unavailable::Failed));
}

#[test]
fn only_the_sites_own_image_host_is_fetched_from() {
    for good in [
        "https://i.ytimg.com/vi/abc/hq.jpg",
        "https://i9.ytimg.com/vi/abc/hq.jpg?sqp=x",
    ] {
        assert!(picture_address(good), "{good}");
    }
    for bad in [
        "http://i.ytimg.com/vi/abc/hq.jpg",
        "https://ytimg.com.evil.example/x.jpg",
        "https://evil.example/i.ytimg.com/x.jpg",
        "https://i.ytimg.com@evil.example/x.jpg",
        "https://i.ytimg.com:8080/x.jpg",
        "https://evilytimg.com/x.jpg",
        "file:///etc/passwd",
        "https://i.ytimg.com/a b.jpg",
        "-o /etc/x",
        "",
    ] {
        assert!(!picture_address(bad), "{bad}");
    }
    for bad in ["", "..", "a/b", "a b", "a\0b"] {
        assert!(!plain_id(bad), "{bad:?}");
    }
    assert!(plain_id("dQw4w9WgXcQ"));
}

#[test]
fn a_picture_is_fetched_once_announced_on_arrival_and_then_found() {
    let directory = std::env::temp_dir().join(format!("manifold-yt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let fetched = Arc::new(Mutex::new(0));
    let count = Arc::clone(&fetched);
    let integrator = YoutubeIntegrator::with(
        Arc::new(|_: &str| Ok(Vec::new())),
        Arc::new(move |_url: &str, to: &Path| {
            *count.lock().unwrap() += 1;
            std::fs::write(to, b"jpeg").is_ok()
        }),
        directory.clone(),
    );
    let (sender, events) = mpsc::channel();
    integrator.set_event_sender(sender);
    integrator.grant_lease(&lease(THUMBNAIL_SUBSCRIPTION));
    integrator.grant_lease(&lease(SEARCH_SUBSCRIPTION));
    let request = VideoThumbnailRequest {
        id: "abc".to_string(),
        url: "https://i.ytimg.com/vi/abc/hq.jpg".to_string(),
    };

    // Not there: it is being fetched, and the answer says it ran out of time.
    assert_eq!(integrator.picture(&request), Err(Unavailable::TimedOut));
    // The cards that declared it and a panel that waits for it are both told.
    let mut told: Vec<_> = (0..2)
        .map(
            |_| match events.recv_timeout(Duration::from_secs(5)).unwrap() {
                IntegratorEvent::Invalidate(lease) => lease.subscription.0,
                other => panic!("{other:?}"),
            },
        )
        .collect();
    told.sort();
    assert_eq!(told, [SEARCH_SUBSCRIPTION, THUMBNAIL_SUBSCRIPTION]);
    assert_eq!(
        integrator.picture(&request),
        Ok(VideoThumbnail {
            path: directory.join("abc.jpg")
        })
    );
    assert_eq!(*fetched.lock().unwrap(), 1, "found, not fetched again");
    assert!(!directory.join("abc.part").exists());

    // What is not the site's is refused before anything is fetched.
    let refused = VideoThumbnailRequest {
        id: "abc".to_string(),
        url: "https://evil.example/x.jpg".to_string(),
    };
    assert_eq!(
        integrator.picture(&refused),
        Err(Unavailable::NotApplicable)
    );
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn a_picture_that_could_not_be_fetched_leaves_nothing_behind_and_announces_nothing() {
    let directory = std::env::temp_dir().join(format!("manifold-yt-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let integrator = YoutubeIntegrator::with(
        Arc::new(|_: &str| Ok(Vec::new())),
        Arc::new(|_: &str, to: &Path| {
            let _ = std::fs::write(to, b"half");
            false
        }),
        directory.clone(),
    );
    let (sender, events) = mpsc::channel();
    integrator.set_event_sender(sender);
    integrator.grant_lease(&lease(THUMBNAIL_SUBSCRIPTION));
    let request = VideoThumbnailRequest {
        id: "abc".to_string(),
        url: "https://i.ytimg.com/vi/abc/hq.jpg".to_string(),
    };
    assert_eq!(integrator.picture(&request), Err(Unavailable::TimedOut));
    assert!(events.recv_timeout(Duration::from_millis(500)).is_err());
    assert!(!directory.join("abc.jpg").exists());
    assert!(!directory.join("abc.part").exists());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_answer_is_said_before_its_pictures_with_their_places_declared_and_each_landing_is_told() {
    let directory = std::env::temp_dir().join(format!("manifold-yt-fill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    // Holds every download until the test lets it go, so what is true before
    // any picture exists can be looked at.
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let held = Arc::clone(&gate);
    let integrator = YoutubeIntegrator::with(
        Arc::new(|_: &str| {
            let with = |id: &str| Video {
                thumbnail: Some(format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")),
                ..video(id, id)
            };
            Ok(vec![with("good"), with("bad"), video("bare", "No picture")])
        }),
        Arc::new(move |url: &str, to: &Path| {
            let (open, changed) = &*held;
            drop(changed.wait_while(open.lock().unwrap(), |open| !*open));
            // One picture can be fetched and one cannot.
            url.contains("/good/") && std::fs::write(to, b"jpeg").is_ok()
        }),
        directory.clone(),
    );
    let (sender, events) = mpsc::channel();
    integrator.set_event_sender(sender);
    integrator.grant_lease(&lease(SEARCH_SUBSCRIPTION));
    assert_eq!(integrator.known("rust"), Ok(VideoSearch::Searching));
    events.recv_timeout(Duration::from_secs(5)).unwrap();

    // The answer is out, and no picture is: the cards can be shown now, each
    // with the place its picture will be, so that none changes shape later.
    let Ok(VideoSearch::Found(found)) = integrator.known("rust") else {
        panic!("answered")
    };
    assert_eq!(found[0].picture, Some(directory.join("good.jpg")));
    assert_eq!(found[1].picture, Some(directory.join("bad.jpg")));
    assert_eq!(found[2].picture, None, "a video with no picture to come");
    assert!(!directory.join("good.jpg").exists());
    assert!(events.recv_timeout(Duration::from_millis(100)).is_err());

    // Let the fetches go: the one that lands is announced, the one that does
    // not is not, and nothing half-written is left.
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    let told = events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        matches!(told, IntegratorEvent::Invalidate(l) if l.subscription.0 == SEARCH_SUBSCRIPTION)
    );
    assert!(
        directory.join("good.jpg").is_file(),
        "announced once it is there"
    );
    assert!(events.recv_timeout(Duration::from_millis(300)).is_err());
    assert!(!directory.join("bad.jpg").exists());
    let parts = std::fs::read_dir(&directory)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|e| e == "part")
        })
        .count();
    assert_eq!(parts, 0);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_results_page_is_read_into_videos_in_the_order_it_lists_them() {
    let page = br#"<html><script>var ytInitialData = {"contents": [
        {"videoRenderer": {"videoId": "abc", "title": {"runs": [{"text": "One "}, {"text": "Two"}]},
          "ownerText": {"runs": [{"text": "Chan"}]}, "lengthText": {"simpleText": "13:59:10"},
          "viewCountText": {"simpleText": "1,368,359 views"},
          "publishedTimeText": {"simpleText": "3y ago"}}},
        {"x": [{"videoRenderer": {"videoId": "live1", "title": {"simpleText": "Live"},
          "viewCountText": {"simpleText": "1,234 watching"}}}]},
        {"adSlotRenderer": {"videoRenderer": {"videoId": "../x", "title": {"simpleText": "Bad id"}}}},
        {"videoRenderer": {"videoId": "notitle"}},
        {"videoRenderer": {"videoId": "none1", "title": {"simpleText": "N"},
          "viewCountText": {"simpleText": "No views"}}}
    ]};</script><script>var other = {"videoRenderer": {"videoId": "no", "title": {"simpleText": "x"}}};</script></html>"#;
    let found = parse_page(page).expect("a page with data");
    let ids: Vec<_> = found.iter().map(|video| video.id.as_str()).collect();
    assert_eq!(ids, ["abc", "live1", "none1"]);
    assert_eq!(found[0].title, "One Two");
    assert_eq!(found[0].channel.as_deref(), Some("Chan"));
    assert_eq!(found[0].seconds, Some(13 * 3600 + 59 * 60 + 10));
    assert_eq!(found[0].views, Some(1_368_359));
    assert_eq!(found[0].published.as_deref(), Some("3y ago"));
    assert_eq!(found[0].url, "https://www.youtube.com/watch?v=abc");
    assert_eq!(
        found[0].thumbnail.as_deref(),
        Some("https://i.ytimg.com/vi/abc/mqdefault.jpg")
    );
    // A live stream has no length, and "watching" is not a view count.
    assert_eq!((found[1].seconds, found[1].views), (None, None));
    assert_eq!(found[2].views, None);
    // A page that is not what was expected is None, which is not "no videos".
    assert_eq!(parse_page(b"<html>blocked</html>"), None);
    assert_eq!(parse_page(b"var ytInitialData = nonsense"), None);
    assert_eq!(
        parse_page(br#"var ytInitialData = {"a": 1};"#),
        Some(Vec::new())
    );
}

#[test]
fn a_page_is_cut_to_the_results_wanted() {
    let one = |id: usize| {
        format!(r#"{{"videoRenderer": {{"videoId": "v{id}", "title": {{"simpleText": "T"}}}}}}"#)
    };
    let all: Vec<_> = (0..20).map(one).collect();
    let page = format!("var ytInitialData = {{\"c\": [{}]}};", all.join(","));
    assert_eq!(parse_page(page.as_bytes()).unwrap().len(), RESULTS);
}

#[test]
fn lengths_and_counts_are_read_as_the_page_says_them() {
    assert_eq!(seconds_of("0:59"), Some(59));
    assert_eq!(seconds_of("12:34"), Some(754));
    assert_eq!(seconds_of("6:10:58"), Some(22258));
    assert_eq!(seconds_of("LIVE"), None);
    assert_eq!(seconds_of(""), None);
    assert_eq!(count_of("1 view"), Some(1));
    assert_eq!(count_of("59,259,468 views"), Some(59_259_468));
    assert_eq!(count_of("No views"), None);
    assert_eq!(count_of("5 watching"), None);
}
