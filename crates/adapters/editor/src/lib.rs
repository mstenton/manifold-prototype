//! What an editor's shapes afford (§4.1): an open buffer, a text file, an
//! agenda entry, something about to be captured. Which editor is not known
//! here (§4.2).

use manifold_adapter::Adapter;
use manifold_protocols::{
    BufferOperation, BufferRequest, CaptureRequest, CompleteEntryRequest, EditPathRequest,
    EditorPlace, ForgetRecentRequest, OpenEditorPlaceRequest,
};
use manifold_vocab::{
    Action, ActionId, ArgumentRequirement, Attribute, AttributeName, Disposition, Exposure, Facet,
    InvocationRequest, Item, Key, Performer, RequestKind,
};

const SWITCH: &str = "switch-buffer";
const SAVE: &str = "save-buffer";
const CLOSE: &str = "close-buffer";
const BROWSE: &str = "browse-folder";
const FORGET: &str = "forget-recent";
const VISIT: &str = "visit-entry";
const DONE: &str = "complete-entry";
const CAPTURE: &str = "capture";
const AGENDA: &str = "editor-agenda";
const SCRATCH: &str = "editor-scratch";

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

fn staying(mut action: Action) -> Action {
    action.disposition = Disposition::Stay;
    action
}

fn has(item: &Item, facet: &str) -> bool {
    item.facets.contains(&Facet(facet.to_string()))
}

fn text<'a>(item: &'a Item, name: &str) -> Option<&'a str> {
    match item.attributes.get(&AttributeName::new(name)) {
        Some(Attribute::Text(value)) => Some(value),
        _ => None,
    }
}

fn path<'a>(item: &'a Item, name: &str) -> Option<&'a std::path::PathBuf> {
    match item.attributes.get(&AttributeName::new(name)) {
        Some(Attribute::Path(value)) => Some(value),
        _ => None,
    }
}

fn request<T: Send + Sync + 'static>(kind: &str, payload: T) -> InvocationRequest {
    InvocationRequest {
        kind: RequestKind(kind.into()),
        payload: Box::new(payload),
    }
}

pub struct EditorAdapter;

impl Adapter for EditorAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let [item] = subject else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        if has(item, "buffer") {
            actions.push(action(SWITCH, "Switch to", "\u{f061}"));
            if has(item, "unsaved") {
                actions.push(staying(action(SAVE, "Save", "\u{f0c7}")));
            }
            let mut close = staying(action(CLOSE, "Close buffer", "\u{f00d}"));
            close.argument = Some(ArgumentRequirement::Confirmation);
            actions.push(close);
        }
        if has(item, "agenda-entry") {
            actions.push(action(VISIT, "Visit", "\u{f124}"));
            actions.push(staying(action(DONE, "Mark done", "\u{f00c}")));
        }
        if has(item, "capture") {
            actions.push(action(CAPTURE, "Capture", "\u{f0fe}"));
        }
        // Any text file, whoever found it.
        if has(item, "text-file") && has(item, "path") {
            actions.push(action(BROWSE, "Folder in editor", "\u{f07c}"));
        }
        if has(item, "editor-recent") {
            actions.push(staying(action(FORGET, "Forget from recent", "\u{f1f8}")));
        }
        if has(item, "editor-hub") {
            for (id, label, glyph, key) in [
                (AGENDA, "Agenda", "\u{f073}", 'g'),
                (SCRATCH, "Scratch", "\u{f044}", 's'),
            ] {
                let mut shortcut = action(id, label, glyph);
                shortcut.exposure = Exposure::Shortcut(Key::char(key).with_control());
                actions.push(shortcut);
            }
        }
        actions
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let [item] = subject else {
            return Vec::new();
        };
        let is = |id: &str| action_id == &ActionId::from_str(id);
        let place = |place| request("editor-place", OpenEditorPlaceRequest { place });
        let buffer = |operation| {
            text(item, "buffer-name").map(|name| {
                request(
                    "buffer-act",
                    BufferRequest {
                        name: name.to_string(),
                        operation,
                    },
                )
            })
        };
        let entry = || {
            Some((
                path(item, "agenda-file")?.clone(),
                text(item, "agenda-line")?.parse::<u64>().ok()?,
            ))
        };
        let made = if is(SWITCH) {
            buffer(BufferOperation::Show)
        } else if is(SAVE) {
            buffer(BufferOperation::Save)
        } else if is(CLOSE) {
            buffer(BufferOperation::Close)
        } else if is(BROWSE) {
            path(item, "path")
                .and_then(|file| file.parent())
                .map(|folder| place(EditorPlace::Directory(folder.to_path_buf())))
        } else if is(FORGET) {
            path(item, "path")
                .map(|file| request("recent-forget", ForgetRecentRequest { path: file.clone() }))
        } else if is(VISIT) {
            entry().map(|(path, line)| {
                request(
                    "path-edit",
                    EditPathRequest {
                        path,
                        line: Some(line),
                    },
                )
            })
        } else if is(DONE) {
            entry().map(|(file, line)| {
                request(
                    "agenda-complete",
                    CompleteEntryRequest {
                        file,
                        line,
                        title: item.presentation_hints.primary.clone(),
                    },
                )
            })
        } else if is(CAPTURE) {
            let given = |name| text(item, name).unwrap_or_default().to_string();
            Some(request(
                "capture",
                CaptureRequest {
                    target: given("capture-target"),
                    title: given("capture-title"),
                    body: given("capture-body"),
                    when: text(item, "capture-when").map(str::to_string),
                    tags: given("capture-tags")
                        .split(':')
                        .filter(|tag| !tag.is_empty())
                        .map(str::to_string)
                        .collect(),
                },
            ))
        } else if is(AGENDA) {
            Some(place(EditorPlace::Agenda))
        } else if is(SCRATCH) {
            Some(place(EditorPlace::Scratch))
        } else {
            None
        };
        made.into_iter().collect()
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        [("Buffer", SWITCH), ("Agenda", VISIT), ("Capture", CAPTURE)]
            .map(|(kind, id)| (kind.to_string(), ActionId::from_str(id)))
            .to_vec()
    }
}
