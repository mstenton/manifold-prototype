//! qutebrowser (§4, §5.1): its files, its session format, its control socket
//! and its commands.

use std::{
    io::{ErrorKind, Write},
    os::unix::{net::UnixStream, process::CommandExt},
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use manifold_integrator::Integrator;
use manifold_integrator::PerLaunch;
use manifold_protocols::{
    BrowserHistoryRequest, BrowserPages, BrowserPagesRequest, BrowserPrepareRequest,
    LaunchBrowserRequest, OpenTarget, Page, PlaceUrlRequest, Tab, TabOperation, TabRequest,
};
use manifold_vocab::{
    InvocationRequest, Outcome, PremiseRequest, RequestKind, SourceRequest, SourceResponse,
    Unavailable,
};
use serde::Deserialize;

/// A leading underscore keeps it out of the person's own list of sessions.
const SESSION: &str = "_manifold";
/// What this browser's windows call themselves to the compositor.
const WINDOW_APPLICATIONS: [&str; 2] = ["qutebrowser", "org.qutebrowser.qutebrowser"];
/// How long a first look at the tabs waits for the browser to have written
/// them. Past this the previous record is shown (§1.2).
const SAVE_WAIT: Duration = Duration::from_millis(40);
/// The most visited pages read.
const HISTORY_LIMIT: u32 = 20_000;

pub struct QutebrowserIntegrator {
    config: PathBuf,
    data: PathBuf,
    /// Where the running browser listens.
    runtime: PathBuf,
    program: String,
    /// When a record of the open tabs was asked for.
    asked: Mutex<Option<(SystemTime, Instant)>>,
    pages: PerLaunch<BrowserPages>,
    history: PerLaunch<Vec<Page>>,
}

#[derive(Deserialize)]
struct Session {
    #[serde(default)]
    windows: Vec<SessionWindow>,
}

#[derive(Deserialize)]
struct SessionWindow {
    #[serde(default)]
    tabs: Vec<SessionTab>,
}

#[derive(Deserialize)]
struct SessionTab {
    #[serde(default)]
    active: bool,
    #[serde(default)]
    history: Vec<Visit>,
}

#[derive(Deserialize)]
struct Visit {
    #[serde(default)]
    active: bool,
    title: Option<String>,
    url: Option<String>,
}

fn page(title: &str, url: &str) -> Page {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    Page {
        visited: None,
        title: if title.is_empty() {
            url.to_string()
        } else {
            title
        },
        url: url.to_string(),
    }
}

fn session_tabs(session: &str) -> Vec<Tab> {
    let Ok(session) = serde_yaml::from_str::<Session>(session) else {
        return Vec::new();
    };
    let mut tabs = Vec::new();
    for (window, listed) in (0..).zip(session.windows) {
        for (index, tab) in (1..).zip(listed.tabs) {
            let shown = tab
                .history
                .iter()
                .find(|visit| visit.active)
                .or_else(|| tab.history.last());
            let Some(url) = shown.and_then(|visit| visit.url.as_deref()) else {
                continue;
            };
            let title = shown.and_then(|visit| visit.title.as_deref());
            tabs.push(Tab {
                window,
                index,
                current: tab.active,
                page: page(title.unwrap_or_default(), url),
            });
        }
    }
    tabs
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// `url title`, the title optional.
fn bookmarks(text: &str) -> Vec<Page> {
    lines(text)
        .map(|line| {
            let (url, title) = line.split_once(' ').unwrap_or((line, ""));
            page(title, url)
        })
        .collect()
}

/// `name url`, the name possibly several words.
fn quickmarks(text: &str) -> Vec<Page> {
    lines(text)
        .filter_map(|line| line.rsplit_once(' '))
        .map(|(name, url)| page(name, url))
        .collect()
}

fn read_history(path: &std::path::Path) -> rusqlite::Result<Vec<Page>> {
    let database =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    database.busy_timeout(Duration::from_millis(20))?;
    let mut statement = database.prepare(
        "SELECT url, title, last_atime FROM CompletionHistory WHERE url NOT LIKE 'qute://%' \
         ORDER BY last_atime DESC LIMIT ?1",
    )?;
    let rows = statement.query_map([HISTORY_LIMIT], |row| {
        let url: String = row.get(0)?;
        let title: Option<String> = row.get(1)?;
        Ok(Page {
            visited: row.get(2)?,
            ..page(&title.unwrap_or_default(), &url)
        })
    })?;
    rows.collect()
}

/// `;;` separates commands, so a URL carrying it must not reach a command line
/// as written.
fn for_command(url: &str) -> String {
    url.replace(";;", "%3B%3B").replace(['\n', '\r'], "")
}

impl QutebrowserIntegrator {
    pub fn from_environment() -> Self {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let directory = |variable: &str, fallback: &str| {
            std::env::var_os(variable)
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(fallback))
                .join("qutebrowser")
        };
        Self::at(
            directory("XDG_CONFIG_HOME", ".config"),
            directory("XDG_DATA_HOME", ".local/share"),
            directory("XDG_RUNTIME_DIR", ".cache"),
            "qutebrowser",
        )
    }

    fn at(config: PathBuf, data: PathBuf, runtime: PathBuf, program: &str) -> Self {
        Self {
            config,
            data,
            runtime,
            program: program.to_string(),
            asked: Mutex::new(None),
            pages: PerLaunch::default(),
            history: PerLaunch::default(),
        }
    }

    /// The running instance's control socket. Its name carries a hash of the
    /// user's, so it is found rather than computed.
    fn socket(&self) -> Option<UnixStream> {
        std::fs::read_dir(&self.runtime)
            .ok()?
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("ipc-"))
            .find_map(|entry| UnixStream::connect(entry.path()).ok())
    }

    /// Hands `arguments` to the running instance as its command line would.
    /// `false` if none is listening.
    fn tell(&self, arguments: &[&str], target: &str) -> bool {
        let Some(mut socket) = self.socket() else {
            return false;
        };
        let mut message = serde_json::json!({
            "args": arguments,
            "target_arg": target,
            "version": "0",
            "protocol_version": 1,
            "cwd": "/",
        })
        .to_string();
        message.push('\n');
        let _ = socket.set_write_timeout(Some(SAVE_WAIT));
        socket.write_all(message.as_bytes()).is_ok()
    }

    fn start(&self, arguments: &[&str]) -> Result<Outcome, Unavailable> {
        manifold_integrator::environment::command(&self.program)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map(|child| {
                manifold_integrator::environment::detached(child);
                Outcome::Succeeded
            })
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => Unavailable::NotInstalled,
                _ => Unavailable::Failed,
            })
    }

    fn prepare(&self) {
        let save = format!(":session-save --quiet --force --no-history {SESSION}");
        if let Ok(mut asked) = self.asked.lock()
            && asked.is_none()
        {
            let now = (SystemTime::now(), Instant::now());
            if self.tell(&[&save], "") {
                *asked = Some(now);
            }
        }
    }

    /// The tabs as last recorded, having given a record just asked for a
    /// moment to appear.
    fn tabs(&self) -> Vec<Tab> {
        let path = self.data.join("sessions").join(format!("{SESSION}.yml"));
        let asked = self.asked.lock().ok().and_then(|asked| *asked);
        if let Some((wall, started)) = asked {
            // File times are coarser than the clock; allow for it.
            let after = wall - Duration::from_millis(20);
            let written = || {
                std::fs::metadata(&path)
                    .and_then(|file| file.modified())
                    .is_ok_and(|modified| modified >= after)
            };
            while !written() && started.elapsed() < SAVE_WAIT {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        std::fs::read_to_string(path)
            .map(|session| session_tabs(&session))
            .unwrap_or_default()
    }

    fn pages(&self) -> Arc<BrowserPages> {
        self.pages.get_or_read(|| {
            self.prepare();
            let running = self.socket().is_some();
            let read =
                |name: &str| std::fs::read_to_string(self.config.join(name)).unwrap_or_default();
            BrowserPages {
                running,
                window_applications: WINDOW_APPLICATIONS.map(String::from).to_vec(),
                // A record left by a browser that has closed is not open tabs.
                tabs: if running { self.tabs() } else { Vec::new() },
                quickmarks: quickmarks(&read("quickmarks")),
                bookmarks: bookmarks(&read("bookmarks/urls")),
            }
        })
    }

    fn history(&self) -> Arc<Vec<Page>> {
        self.history
            .get_or_read(|| read_history(&self.data.join("history.sqlite")).unwrap_or_default())
    }

    fn open(&self, url: &str, target: OpenTarget) -> Result<Outcome, Unavailable> {
        // A leading colon would be read as a command.
        if url.is_empty() || url.starts_with(':') {
            return Err(Unavailable::NotApplicable);
        }
        let told = match target {
            OpenTarget::NewTab => self.tell(&[url], "tab"),
            OpenTarget::NewWindow => self.tell(&[url], "window"),
            OpenTarget::CurrentTab => self.tell(&[&format!(":open {}", for_command(url))], ""),
        };
        if !told {
            // A browser that starts, like a new window, is focused as it
            // appears.
            return self.start(&[url]);
        }
        Ok(match target {
            // The running browser cannot bring itself forward.
            OpenTarget::NewTab | OpenTarget::CurrentTab => {
                Outcome::ShownIn(WINDOW_APPLICATIONS.map(String::from).to_vec())
            }
            OpenTarget::NewWindow => Outcome::Succeeded,
        })
    }

    fn tab(&self, request: &TabRequest) -> Result<Outcome, Unavailable> {
        let by_index = format!(":tab-focus {}", request.index);
        let select = match &request.url {
            Some(url) if !url.contains(";;") => format!(":tab-select {}", for_command(url)),
            _ => by_index,
        };
        let then = match request.operation {
            TabOperation::Focus => None,
            TabOperation::Reload => Some(":reload"),
            TabOperation::Close => Some(":tab-close"),
        };
        let commands: Vec<&str> = std::iter::once(select.as_str()).chain(then).collect();
        if self.tell(&commands, "") {
            Ok(Outcome::Succeeded)
        } else {
            Err(Unavailable::NotRunning)
        }
    }
}

impl Integrator for QutebrowserIntegrator {
    fn end_launch(&self) {
        self.pages.forget();
        self.history.forget();
        // The next launch asks the browser for a record of its tabs again.
        if let Ok(mut asked) = self.asked.lock() {
            *asked = None;
        }
    }

    fn serves(&self) -> Vec<RequestKind> {
        [
            "browser-prepare",
            "browser-pages",
            "browser-history",
            "url-place",
            "tab-operate",
            "browser-launch",
        ]
        .map(|kind| RequestKind(kind.into()))
        .into()
    }

    fn probes(&self) -> Vec<RequestKind> {
        vec![RequestKind("url-placeable".into())]
    }

    /// Somewhere to open into means a browser that is running.
    fn probe(&self, _: &PremiseRequest) -> Result<bool, Unavailable> {
        Ok(self.socket().is_some())
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let payload = &request.payload;
        if payload.is::<BrowserPrepareRequest>() {
            self.prepare();
            return Ok(SourceResponse {
                payload: Box::new(()),
            });
        }
        if payload.is::<BrowserPagesRequest>() {
            return Ok(SourceResponse {
                payload: Box::new(self.pages()),
            });
        }
        if payload.is::<BrowserHistoryRequest>() {
            return Ok(SourceResponse {
                payload: Box::new(self.history()),
            });
        }
        Err(Unavailable::Failed)
    }

    fn invoke(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        let payload = &request.payload;
        if let Some(request) = payload.downcast_ref::<PlaceUrlRequest>() {
            return self.open(&request.url, request.target);
        }
        if let Some(request) = payload.downcast_ref::<TabRequest>() {
            return self.tab(request);
        }
        if payload.is::<LaunchBrowserRequest>() {
            return self.start(&[]);
        }
        Err(Unavailable::Failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        io::{BufRead, BufReader},
        os::unix::net::UnixListener,
    };

    fn root(test: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("manifold-qb-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for directory in ["config/bookmarks", "data/sessions", "run"] {
            fs::create_dir_all(root.join(directory)).unwrap();
        }
        root
    }

    fn integrator(root: &std::path::Path) -> QutebrowserIntegrator {
        QutebrowserIntegrator::at(
            root.join("config"),
            root.join("data"),
            root.join("run"),
            "/no/such/browser",
        )
    }

    const SESSION_FILE: &str = "
windows:
- active: true
  tabs:
  - history:
    - url: https://old.example/
      title: Old
    - active: true
      url: https://one.example/
      title: One
  - active: true
    history:
    - active: true
      url: https://two.example/
      title: Two
";

    #[test]
    fn there_is_somewhere_to_open_into_only_while_the_browser_runs() {
        let root = root("placeable");
        let browser = integrator(&root);
        let ask = || {
            browser.probe(&PremiseRequest::new(
                RequestKind("url-placeable".into()),
                manifold_vocab::PremiseFailure::NotRelevant,
                manifold_protocols::PlaceableUrlRequest,
            ))
        };
        assert_eq!(ask(), Ok(false));
        let _listening = UnixListener::bind(root.join("run/ipc-test")).unwrap();
        assert_eq!(ask(), Ok(true));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_session_gives_each_tab_the_page_it_is_showing() {
        let tabs = session_tabs(SESSION_FILE);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].page, page("One", "https://one.example/"));
        assert_eq!((tabs[0].index, tabs[0].current), (1, false));
        assert_eq!((tabs[1].index, tabs[1].current), (2, true));
    }

    #[test]
    fn marks_are_read_in_their_two_orders() {
        assert_eq!(
            bookmarks("https://a.example/ A page\n\nhttps://b.example/\n"),
            [
                page("A page", "https://a.example/"),
                page("", "https://b.example/")
            ]
        );
        assert_eq!(
            quickmarks("two words https://c.example/\n"),
            [page("two words", "https://c.example/")]
        );
    }

    #[test]
    fn history_is_newest_first_without_internal_pages() {
        let root = root("history");
        let path = root.join("data/history.sqlite");
        let database = rusqlite::Connection::open(&path).unwrap();
        database
            .execute_batch(
                "CREATE TABLE CompletionHistory (url TEXT, title TEXT, last_atime INTEGER);
                 INSERT INTO CompletionHistory VALUES ('https://old.example/', 'Old', 1),
                   ('qute://history/', 'Internal', 3), ('https://new.example/', NULL, 2);",
            )
            .unwrap();
        drop(database);
        let urls: Vec<_> = integrator(&root)
            .history()
            .iter()
            .map(|page| page.url.clone())
            .collect();
        assert_eq!(urls, ["https://new.example/", "https://old.example/"]);
    }

    /// A listener stands in for the browser, so what it would be sent can be
    /// read back.
    #[test]
    fn a_running_browser_is_told_and_urls_cannot_smuggle_commands() {
        let root = root("socket");
        let listener = UnixListener::bind(root.join("run/ipc-test")).unwrap();
        let browser = integrator(&root);
        let heard = std::thread::spawn(move || {
            listener
                .incoming()
                .flatten()
                .filter_map(|stream| {
                    let mut line = String::new();
                    BufReader::new(stream).read_line(&mut line).ok()?;
                    serde_json::from_str::<serde_json::Value>(&line).ok()
                })
                .next()
                .unwrap()
        });
        let opened = browser
            .open("https://a.example/;;quit", OpenTarget::CurrentTab)
            .unwrap();
        assert!(matches!(opened, Outcome::ShownIn(_)), "{opened:?}");
        let message = heard.join().unwrap();
        assert_eq!(message["args"][0], ":open https://a.example/%3B%3Bquit");
        assert_eq!(message["protocol_version"], 1);
        assert_eq!(
            browser.open(":quit", OpenTarget::NewTab),
            Err(Unavailable::NotApplicable)
        );
    }

    #[test]
    fn with_no_browser_running_there_are_marks_but_no_tabs() {
        let root = root("closed");
        fs::write(root.join("data/sessions/_manifold.yml"), SESSION_FILE).unwrap();
        fs::write(root.join("config/quickmarks"), "a https://a.example/\n").unwrap();
        let pages = integrator(&root).pages();
        assert!(!pages.running);
        assert!(pages.tabs.is_empty());
        assert_eq!(pages.quickmarks.len(), 1);
    }

    #[test]
    fn a_later_launch_reads_the_browser_again() {
        let root = root("relaunch");
        fs::write(root.join("config/quickmarks"), "a https://a.example/\n").unwrap();
        let browser = integrator(&root);
        assert_eq!(browser.pages().quickmarks.len(), 1);
        fs::write(
            root.join("config/quickmarks"),
            "a https://a.example/\nb https://b.example/\n",
        )
        .unwrap();
        assert_eq!(browser.pages().quickmarks.len(), 1, "once a launch");
        browser.end_launch();
        assert_eq!(browser.pages().quickmarks.len(), 2);
    }
}
