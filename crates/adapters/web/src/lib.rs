//! What a web address affords, and what an open tab affords (§4.1). Which
//! browser does any of it is not known here (§4.2).

use manifold_adapter::Adapter;
use manifold_protocols::{
    FocusWindowRequest, LaunchBrowserRequest, OpenTarget, OpenUrlRequest, PlaceUrlRequest,
    PlaceableUrlRequest, PlayUrlRequest, PlayableUrlRequest, TabOperation, TabRequest,
};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, CopyTextRequest, Disposition, Exposure, Facet,
    InvocationRequest, Item, Performer, PremiseFailure, PremiseRequest, RequestKind,
};

const URL_FACET: &str = "url";
const TAB_FACET: &str = "tab";
/// A browser that is not running and could be started.
const HOST_FACET: &str = "browser-host";
/// Declared by a tab whose position alone identifies it, because there is only
/// one window for it to be a position in.
const SOLE_WINDOW_FACET: &str = "sole-window";
const URL_ATTRIBUTE: &str = "url";
/// A kept copy of something, which can already be copied back.
const CLIPPING_FACET: &str = "clipping";
const INDEX_ATTRIBUTE: &str = "tab-index";
/// Optional on a tab: the window to bring forward for it.
const WINDOW_ATTRIBUTE: &str = "window-id";

const OPEN: &str = "open-url";
const OPEN_HERE: &str = "open-url-here";
const OPEN_WINDOW: &str = "open-url-window";
const COPY_URL: &str = "copy-url";
const PLAY: &str = "play-url";
const LAUNCH: &str = "launch-browser";
const FOCUS_TAB: &str = "focus-tab";
const RELOAD_TAB: &str = "reload-tab";
const DUPLICATE_TAB: &str = "duplicate-tab";
const CLOSE_TAB: &str = "close-tab";

fn has(item: &Item, facet: &str) -> bool {
    item.facets.contains(&Facet(facet.to_string()))
}

fn text<'a>(item: &'a Item, name: &str) -> Option<&'a str> {
    match item.attributes.get(&AttributeName::new(name)) {
        Some(Attribute::Text(value)) => Some(value),
        _ => None,
    }
}

fn url(item: &Item) -> Option<&str> {
    has(item, URL_FACET)
        .then(|| text(item, URL_ATTRIBUTE))
        .flatten()
}

fn tab_index(item: &Item) -> Option<u32> {
    if !has(item, TAB_FACET) {
        return None;
    }
    match item.attributes.get(&AttributeName::new(INDEX_ATTRIBUTE)) {
        Some(Attribute::Integer { value, .. }) => u32::try_from(*value).ok(),
        _ => None,
    }
}

fn action(id: &str, label: &str, glyph: &str) -> Action {
    Action {
        id: ActionId::from_str(id),
        label: label.to_string(),
        glyph: glyph.to_string(),
        performer: Performer::Integrator,
        disposition: Disposition::DismissOnSuccess,
        exposure: Exposure::ActionLayer,
        premises: Vec::new(),
        unavailable: None,
        argument: None,
    }
}

fn request(kind: &str, payload: impl std::any::Any + Send + Sync) -> InvocationRequest {
    InvocationRequest {
        kind: RequestKind(kind.into()),
        payload: Box::new(payload),
    }
}

fn opening(url: &str) -> InvocationRequest {
    request(
        "url-open",
        OpenUrlRequest {
            url: url.to_string(),
        },
    )
}

fn placing(url: &str, target: OpenTarget) -> InvocationRequest {
    request(
        "url-place",
        PlaceUrlRequest {
            url: url.to_string(),
            target,
        },
    )
}

/// An action that says where in a browser to open, offered only while there is
/// one to say it to.
fn placed(id: &str, label: &str, glyph: &str) -> Action {
    let mut action = action(id, label, glyph);
    action.premises = vec![PremiseRequest::new(
        RequestKind("url-placeable".into()),
        PremiseFailure::NotRelevant,
        PlaceableUrlRequest,
    )];
    action
}

pub struct UrlAdapter;

impl Adapter for UrlAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if let [item] = subject
            && has(item, HOST_FACET)
        {
            return vec![action(LAUNCH, "Launch", "\u{f04b}")];
        }
        if subject.is_empty() || !subject.iter().all(|item| url(item).is_some()) {
            return Vec::new();
        }
        let mut actions = vec![placed(OPEN_WINDOW, "Open in new window", "\u{f2d0}")];
        // Copying one clipping is already offered; several addresses joined
        // one to a line is not.
        if !matches!(subject, [item] if has(item, CLIPPING_FACET)) {
            actions.push(action(COPY_URL, "Copy URL", "\u{f0c1}"));
        }
        // An open tab is already open; what it affords instead is its own.
        if !subject.iter().any(|item| has(item, TAB_FACET)) {
            actions.push(action(OPEN, "Open", "\u{f08e}"));
            if subject.len() == 1 {
                actions.push(placed(OPEN_HERE, "Open here", "\u{f061}"));
            }
        }
        // Whether anything can play an address is asked of whoever would
        // (§6.1); a page that is not media simply does not offer it. Every
        // member has to pass (§4.4).
        let mut play = action(PLAY, "Play", "\u{f04b}");
        play.premises = subject
            .iter()
            .filter_map(url)
            .map(|url| {
                PremiseRequest::new(
                    RequestKind("url-playable".into()),
                    PremiseFailure::NotRelevant,
                    PlayableUrlRequest {
                        url: url.to_string(),
                    },
                )
            })
            .collect();
        actions.push(play);
        actions
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let is = |id: &str| action_id == &ActionId::from_str(id);
        if is(LAUNCH) {
            return vec![request("browser-launch", LaunchBrowserRequest)];
        }
        let urls: Vec<&str> = subject.iter().filter_map(url).collect();
        if is(COPY_URL) {
            // One clipboard, so several addresses are one to a line.
            let text = urls.join("\n");
            return vec![request("text-copy", CopyTextRequest { text })];
        }
        if is(PLAY) {
            return urls
                .into_iter()
                .map(|url| {
                    let url = url.to_string();
                    request("url-play", PlayUrlRequest { url })
                })
                .collect();
        }
        if is(OPEN) {
            return urls.into_iter().map(opening).collect();
        }
        let target = if is(OPEN_HERE) {
            OpenTarget::CurrentTab
        } else if is(OPEN_WINDOW) {
            OpenTarget::NewWindow
        } else {
            return Vec::new();
        };
        urls.into_iter().map(|url| placing(url, target)).collect()
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![
            ("Page".to_string(), ActionId::from_str(OPEN)),
            // A video result is for watching; a page is for reading.
            ("Video".to_string(), ActionId::from_str(PLAY)),
            ("BrowserHost".to_string(), ActionId::from_str(LAUNCH)),
        ]
    }
}

pub struct TabAdapter;

impl Adapter for TabAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if subject.is_empty() || !subject.iter().all(|item| tab_index(item).is_some()) {
            return Vec::new();
        }
        let mut actions = Vec::new();
        if subject.len() == 1 {
            actions.push(action(FOCUS_TAB, "Focus", "\u{f061}"));
            actions.push(action(DUPLICATE_TAB, "Duplicate", "\u{f24d}"));
        }
        // These act where the browser last was, so they are offered only
        // where that cannot be the wrong tab.
        if subject.iter().all(|item| has(item, SOLE_WINDOW_FACET)) {
            actions.push(action(RELOAD_TAB, "Reload", "\u{f01e}"));
            actions.push(action(CLOSE_TAB, "Close tab", "\u{f00d}"));
        }
        actions
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let is = |id: &str| action_id == &ActionId::from_str(id);
        if is(DUPLICATE_TAB) {
            return subject
                .iter()
                .filter_map(url)
                .map(|url| placing(url, OpenTarget::NewTab))
                .collect();
        }
        let operation = if is(FOCUS_TAB) {
            TabOperation::Focus
        } else if is(RELOAD_TAB) {
            TabOperation::Reload
        } else if is(CLOSE_TAB) {
            TabOperation::Close
        } else {
            return Vec::new();
        };
        let mut tabs: Vec<(u32, &Item)> = subject
            .iter()
            .filter_map(|item| Some((tab_index(item)?, item)))
            .collect();
        // Closing renumbers what follows, so the last goes first.
        tabs.sort_by_key(|(index, _)| std::cmp::Reverse(*index));
        let mut requests = Vec::new();
        for (index, item) in tabs {
            if operation == TabOperation::Focus
                && let Some(id) = text(item, WINDOW_ATTRIBUTE)
            {
                let id = id.to_string();
                requests.push(request("window-focus", FocusWindowRequest { id }));
            }
            let url = url(item)
                .filter(|_| !has(item, SOLE_WINDOW_FACET))
                .map(str::to_string);
            requests.push(request(
                "tab-operate",
                TabRequest {
                    operation,
                    index,
                    url,
                },
            ));
        }
        requests
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Tab".to_string(), ActionId::from_str(FOCUS_TAB))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::{ItemId, Unit};

    fn tab(index: i64, sole: bool) -> Item {
        let mut item = Item {
            identity: ItemId::from_str(&format!("tab:{index}")),
            kind: "Tab".to_string(),
            facets: [URL_FACET, TAB_FACET]
                .map(|facet| Facet(facet.to_string()))
                .into(),
            attributes: [
                (
                    AttributeName::new(URL_ATTRIBUTE),
                    Attribute::Text(format!("https://{index}.example/")),
                ),
                (
                    AttributeName::new(INDEX_ATTRIBUTE),
                    Attribute::Integer {
                        value: index,
                        unit: Unit::new("position"),
                    },
                ),
            ]
            .into(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        };
        if sole {
            item.facets.insert(Facet(SOLE_WINDOW_FACET.to_string()));
        }
        item
    }

    fn labels(adapter: &dyn Adapter, item: &Item) -> Vec<String> {
        adapter
            .actions(std::slice::from_ref(item))
            .into_iter()
            .map(|action| action.label)
            .collect()
    }

    #[test]
    fn a_tab_among_several_windows_cannot_be_closed_or_reloaded() {
        assert_eq!(labels(&TabAdapter, &tab(1, false)), ["Focus", "Duplicate"]);
        assert_eq!(
            labels(&TabAdapter, &tab(1, true)),
            ["Focus", "Duplicate", "Reload", "Close tab"]
        );
        assert_eq!(
            labels(&UrlAdapter, &tab(1, true)),
            ["Open in new window", "Copy URL", "Play"]
        );
    }

    #[test]
    fn closing_several_tabs_starts_with_the_last() {
        let requests = TabAdapter.invoke(
            &ActionId::from_str(CLOSE_TAB),
            &[tab(1, true), tab(3, true)],
            None,
        );
        let indexes: Vec<_> = requests
            .iter()
            .map(|request| request.payload.downcast_ref::<TabRequest>().unwrap().index)
            .collect();
        assert_eq!(indexes, [3, 1]);
    }
}
