use std::sync::mpsc;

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
    let told = events.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        matches!(told, IntegratorEvent::Invalidate(l) if l.subscription.0 == THUMBNAIL_SUBSCRIPTION)
    );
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
fn pictures_are_in_hand_before_the_answer_is_announced() {
    let directory = std::env::temp_dir().join(format!("manifold-yt-fill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let integrator = YoutubeIntegrator::with(
        Arc::new(|_: &str| {
            let with = |id: &str| Video {
                thumbnail: Some(format!("https://i.ytimg.com/vi/{id}/hq.jpg")),
                ..video(id, id)
            };
            Ok(vec![with("good"), with("bad")])
        }),
        // One picture can be fetched and one cannot.
        Arc::new(|url: &str, to: &Path| {
            url.contains("/good/") && std::fs::write(to, b"jpeg").is_ok()
        }),
        directory.clone(),
    );
    let (sender, events) = mpsc::channel();
    integrator.set_event_sender(sender);
    integrator.grant_lease(&lease(SEARCH_SUBSCRIPTION));
    assert_eq!(integrator.known("rust"), Ok(VideoSearch::Searching));
    events.recv_timeout(Duration::from_secs(5)).unwrap();

    let Ok(VideoSearch::Found(found)) = integrator.known("rust") else {
        panic!("answered")
    };
    // At the moment of the announcement the file is already there.
    assert_eq!(found[0].picture, Some(directory.join("good.jpg")));
    assert!(directory.join("good.jpg").is_file());
    // A picture that could not be fetched leaves the card without one.
    assert_eq!(found[1].picture, None);
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn the_age_is_read_from_the_results_page_and_given_to_the_videos_it_names() {
    let page = br#"<html><script>var ytInitialData = {"contents": [
        {"videoRenderer": {"videoId": "abc", "publishedTimeText": {"simpleText": "2y ago"}}},
        {"x": [{"videoRenderer": {"videoId": "live1"}}]},
        {"videoRenderer": {"videoId": "../x", "publishedTimeText": {"simpleText": "1d ago"}}}
    ]};</script><script>var other = {"videoRenderer": {"videoId": "no"}};</script></html>"#;
    let found = published_ages(page);
    assert_eq!(found.len(), 1);
    assert_eq!(found["abc"], "2y ago");
    // A page that is not what was expected is no ages, never a failure.
    assert!(published_ages(b"<html>blocked</html>").is_empty());
    assert!(published_ages(b"var ytInitialData = nonsense").is_empty());

    let integrator = YoutubeIntegrator::with(
        Arc::new(|_: &str| Ok(vec![video("abc", "One"), video("zzz", "Two")])),
        no_download(),
        nowhere(),
    )
    .with_ages(Arc::new(|_: &str| {
        BTreeMap::from([("abc".to_string(), "2y ago".to_string())])
    }));
    let (sender, events) = mpsc::channel();
    integrator.set_event_sender(sender);
    integrator.grant_lease(&lease(SEARCH_SUBSCRIPTION));
    assert_eq!(integrator.known("rust"), Ok(VideoSearch::Searching));
    events.recv_timeout(Duration::from_secs(5)).unwrap();
    let Ok(VideoSearch::Found(found)) = integrator.known("rust") else {
        panic!("answered")
    };
    assert_eq!(found[0].published.as_deref(), Some("2y ago"));
    assert_eq!(found[1].published, None, "a video the page did not list");
}
