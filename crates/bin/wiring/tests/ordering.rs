//! "Typing this puts that first" (§10.6), through Core with the real Providers
//! over made-up data, so that a new weighting cannot quietly reorder things.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use manifold_core::Core;
use manifold_desktop_entry::Icons;
use manifold_integrator::Integrator;
use manifold_integrator_filesystem::FilesystemIntegrator;
use manifold_protocols::{BrowserPages, BrowserPagesRequest, Page, Window};
use manifold_provider::Provider;
use manifold_provider_applications::ApplicationsProvider;
use manifold_provider_browser::BrowserProvider;
use manifold_provider_files::FilesProvider;
use manifold_vocab::{
    InvocationRequest, Outcome, RequestKind, SourceRequest, SourceResponse, Unavailable,
};

fn page(title: &str, url: &str, days_ago: Option<u64>) -> Page {
    let visited = days_ago.map(|days| {
        let when = SystemTime::now() - Duration::from_secs(days * 86_400 + 60);
        when.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
    });
    Page {
        title: title.to_string(),
        url: url.to_string(),
        visited,
    }
}

/// A browser with a few saved and visited pages, and no open windows.
struct Browser;

impl Integrator for Browser {
    fn serves(&self) -> Vec<RequestKind> {
        [
            "browser-pages",
            "browser-history",
            "browser-prepare",
            "window-list",
        ]
        .map(|kind| RequestKind(kind.into()))
        .to_vec()
    }

    fn source(&self, request: &SourceRequest) -> Result<SourceResponse, Unavailable> {
        let payload: Box<dyn std::any::Any + Send + Sync> = match request.kind.0.as_str() {
            "browser-pages" if request.payload.is::<BrowserPagesRequest>() => {
                Box::new(Arc::new(BrowserPages {
                    running: true,
                    window_applications: Vec::new(),
                    tabs: Vec::new(),
                    quickmarks: vec![page("zebra quick", "https://q.example/", None)],
                    bookmarks: vec![page("zebra marked", "https://b.example/", None)],
                }))
            }
            "browser-history" => Box::new(Arc::new(vec![
                page("zebra old", "https://old.example/", Some(500)),
                page("zebra today", "https://today.example/", Some(0)),
                page("Somewhere", "https://example.com/quokka", Some(0)),
            ])),
            "window-list" => Box::new(Vec::<Window>::new()),
            _ => Box::new(()),
        };
        Ok(SourceResponse { payload })
    }

    fn invoke(&self, _: &InvocationRequest) -> Result<Outcome, Unavailable> {
        Err(Unavailable::NotApplicable)
    }
}

/// A made-up home folder and applications directory.
struct Machine(PathBuf);

impl Machine {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("manifold-order-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for folder in ["home/deep/er", "applications"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        for file in [
            "home/steam.txt",
            "home/fire",
            "home/quokka-notes.md",
            "home/deep/er/plan-low.md",
            "home/plan-top.md",
        ] {
            std::fs::write(root.join(file), b"").unwrap();
        }
        for application in ["Steam", "Firefox"] {
            std::fs::write(
                root.join(format!("applications/{application}.desktop")),
                format!("[Desktop Entry]\nType=Application\nName={application}\nExec=true\n"),
            )
            .unwrap();
        }
        Self(root)
    }

    /// The names a query lists, best first.
    fn search(&self, scope: &str, query: &str) -> Vec<String> {
        let apps =
            ApplicationsProvider::new(vec![self.0.join("applications")], Icons::from_environment());
        let files = FilesProvider::from_dir(self.0.join("home")).unwrap();
        let browser = BrowserProvider::new(self.0.join("downloads"));
        let providers: Vec<Box<dyn Provider>> =
            vec![Box::new(apps), Box::new(browser), Box::new(files)];
        let integrators: Vec<Box<dyn Integrator>> =
            vec![Box::new(Browser), Box::new(FilesystemIntegrator::default())];
        let mut core = Core::new(providers, Vec::new(), integrators).unwrap();
        // The first search starts the walk; the next sees all of it.
        let _ = core.set_buffer(&format!("{scope}x"));
        std::thread::sleep(Duration::from_millis(200));
        core.set_buffer(&format!("{scope}{query}"))
            .cards
            .iter()
            .map(|card| card.spec.primary.clone())
            .collect()
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[track_caller]
fn assert_order(found: &[String], expected: &[&str]) {
    let places: Vec<usize> = expected
        .iter()
        .map(|name| {
            found
                .iter()
                .position(|found| found == name)
                .unwrap_or_else(|| panic!("{name} is missing from {found:?}"))
        })
        .collect();
    assert!(places.is_sorted(), "{expected:?} out of order in {found:?}");
}

#[test]
fn an_application_leads_a_file_named_after_it() {
    let found = Machine::new("steam").search("", "steam");
    assert_eq!(found[0], "Steam", "{found:?}");
    assert_order(&found, &["Steam", "steam.txt"]);
}

#[test]
fn an_exact_name_leads_a_better_kind_of_thing() {
    let found = Machine::new("exact").search("", "fire");
    assert_order(&found, &["fire", "Firefox"]);
}

#[test]
fn a_name_match_leads_a_page_found_by_its_address() {
    let found = Machine::new("address").search("", "quokka");
    assert_order(&found, &["quokka-notes.md", "Somewhere"]);
}

#[test]
fn chosen_pages_lead_visited_ones_and_recent_lead_old() {
    let found = Machine::new("pages").search("", "zebra");
    assert_order(
        &found,
        &["zebra quick", "zebra marked", "zebra today", "zebra old"],
    );
}

#[test]
fn a_shallow_file_leads_a_deep_one() {
    let found = Machine::new("depth").search("", "plan");
    assert_order(&found, &["plan-top.md", "plan-low.md"]);
}
