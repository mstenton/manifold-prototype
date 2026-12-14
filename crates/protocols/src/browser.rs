use std::path::PathBuf;

/// Ask the browser, if it is running, to record what it has open. Sent early so
/// that the answer is ready by the time tabs are wanted. Answers `()`.
pub struct BrowserPrepareRequest;

/// Read open tabs and saved pages. The answer is an `Arc<BrowserPages>`.
pub struct BrowserPagesRequest;

/// Read visited pages, most recent first. The answer is an `Arc<Vec<Page>>`.
pub struct BrowserHistoryRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    pub url: String,
    /// When it was last visited, in seconds since the Unix epoch, where the
    /// source records that.
    pub visited: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// Which browser window, counting from zero in the browser's own listing.
    pub window: u32,
    /// Position within its window, counting from one.
    pub index: u32,
    /// Whether its window is showing it.
    pub current: bool,
    pub page: Page,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrowserPages {
    pub running: bool,
    /// The application identities this browser's windows declare, so that they
    /// can be told apart in a window list.
    pub window_applications: Vec<String>,
    pub tabs: Vec<Tab>,
    /// Named shortcuts a person chose.
    pub quickmarks: Vec<Page>,
    pub bookmarks: Vec<Page>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenTarget {
    NewTab,
    CurrentTab,
    NewWindow,
}

/// Open an address in whatever the desktop opens addresses with.
pub struct OpenUrlRequest {
    pub url: String,
}

/// Fill a search URL template with a single URL-encoded query value.
pub fn search_url(template: &str, query: &str) -> String {
    use std::fmt::Write;

    let mut encoded = String::with_capacity(query.len());
    for byte in query.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    template.replace("{query}", &encoded)
}

/// Recognises a YouTube playback URL by authority and resource, regardless of
/// where a URL item was found. A home page or channel is still an ordinary URL.
pub fn youtube_media(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = path.split('#').next().unwrap_or_default();
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let has = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .any(|(key, value)| key == name && !value.is_empty())
    };
    match host.to_ascii_lowercase().as_str() {
        "youtu.be" => !path.is_empty(),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => match path {
            "watch" => has("v"),
            "playlist" => has("list"),
            _ => ["shorts/", "live/", "embed/"]
                .iter()
                .any(|prefix| path.strip_prefix(prefix).is_some_and(|id| !id.is_empty())),
        },
        _ => false,
    }
}

/// Open an address in a particular place in a browser that can be told where.
pub struct PlaceUrlRequest {
    pub url: String,
    pub target: OpenTarget,
}

/// Premise: is there a running browser that can be told where to open? Ordered
/// and cloneable because Core keys its premise cache on the value (§6.2).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlaceableUrlRequest;

/// Play what is at an address, in a media player rather than a browser.
pub struct PlayUrlRequest {
    pub url: String,
}

/// Premise: is there something at this address a player can play? Ordered and
/// cloneable because Core keys its premise cache on the value (§6.2).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlayableUrlRequest {
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabOperation {
    Focus,
    Reload,
    Close,
}

pub struct TabRequest {
    pub operation: TabOperation,
    pub index: u32,
    /// Names the tab where its index alone cannot: with several windows, an
    /// index does not say which.
    pub url: Option<String>,
}

/// Start the browser with nothing in particular to open.
pub struct LaunchBrowserRequest;

/// Open a file or folder with whatever the desktop uses for it.
pub struct OpenPathRequest {
    pub path: PathBuf,
}
