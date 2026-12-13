//! What the user's own commands afford (§4, §4.1): an action on every item of
//! the kind the command was written for, named as the user named it.
//!
//! Named after the capability, never after a program (§4.1): which programs
//! there are is the user's file, and this crate has none of them in it.
//!
//! A command is a program and a list of arguments. `{path}` and `{name}` in an
//! argument are filled in from the item and become part of that one argument;
//! nothing is split afterwards, so what an item is called cannot add arguments or
//! run anything. An action is offered only when every placeholder in it can be
//! filled for the item, so a command that needs a path is not offered on an item
//! with none.

use std::ffi::OsString;

use manifold_adapter::Adapter;
use manifold_protocols::{AfterRun, RunCommandRequest};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, InvocationRequest, Item,
    Performer, RequestKind,
};

const PATH_ATTRIBUTE: &str = "path";
const PREFIX: &str = "user:";

/// One command as the config wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub name: String,
    pub kind: String,
    pub argv: Vec<String>,
    pub then: After,
}

/// What the file asked to be done with what the command prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum After {
    #[default]
    Run,
    Copy,
    Show,
}

pub struct CommandAdapter {
    commands: Vec<Spec>,
}

impl CommandAdapter {
    pub fn new(commands: Vec<Spec>) -> Self {
        Self { commands }
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

impl Adapter for CommandAdapter {
    /// One item at a time: what several items would mean to a program (one run
    /// each, or all at once) is a decision this does not make for the user.
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let [item] = subject else {
            return Vec::new();
        };
        self.commands
            .iter()
            .filter(|spec| spec.kind == item.kind && fill(&spec.argv, item).is_some())
            .map(|spec| Action {
                id: ActionId::from_str(&format!("{PREFIX}{}", spec.name)),
                label: spec.name.clone(),
                glyph: "\u{f120}".to_string(),
                performer: Performer::Integrator,
                disposition: Disposition::DismissOnSuccess,
                exposure: Exposure::ActionLayer,
                premises: Vec::new(),
                unavailable: None,
                argument: None,
            })
            .collect()
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let [item] = subject else {
            return Vec::new();
        };
        self.commands
            .iter()
            .find(|spec| ActionId::from_str(&format!("{PREFIX}{}", spec.name)) == *action_id)
            .filter(|spec| spec.kind == item.kind)
            .and_then(|spec| Some((spec, fill(&spec.argv, item)?)))
            .map(|(spec, argv)| {
                let then = match spec.then {
                    After::Run => AfterRun::Nothing,
                    After::Copy => AfterRun::Copy,
                    After::Show => AfterRun::Show {
                        title: spec.name.clone(),
                    },
                };
                vec![InvocationRequest {
                    kind: RequestKind("command-run".into()),
                    payload: Box::new(RunCommandRequest { argv, then }),
                }]
            })
            .unwrap_or_default()
    }
}

/// `argv` with each placeholder filled from `item`, or `None` if one cannot be.
fn fill(argv: &[String], item: &Item) -> Option<Vec<OsString>> {
    argv.iter()
        .map(|argument| fill_one(argument, item))
        .collect()
}

fn fill_one(argument: &str, item: &Item) -> Option<OsString> {
    let mut filled = OsString::new();
    let mut rest = argument;
    while let Some(open) = rest.find('{') {
        filled.push(&rest[..open]);
        let close = rest[open..].find('}')? + open;
        match &rest[open + 1..close] {
            "path" => match item.attributes.get(&AttributeName::new(PATH_ATTRIBUTE)) {
                Some(Attribute::Path(path)) => filled.push(path.as_os_str()),
                _ => return None,
            },
            "name" => filled.push(&item.presentation_hints.primary),
            _ => return None,
        }
        rest = &rest[close + 1..];
    }
    filled.push(rest);
    Some(filled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::{ItemId, PresentationHints};
    use std::path::PathBuf;

    fn item(kind: &str, name: &str, path: Option<&str>) -> Item {
        Item {
            identity: ItemId::from_str(name),
            kind: kind.to_string(),
            facets: Default::default(),
            attributes: path
                .map(|path| {
                    (
                        AttributeName::new(PATH_ATTRIBUTE),
                        Attribute::Path(PathBuf::from(path)),
                    )
                })
                .into_iter()
                .collect(),
            provenance: "test".to_string(),
            presentation_hints: PresentationHints {
                primary: name.to_string(),
                ..Default::default()
            },
        }
    }

    fn adapter() -> CommandAdapter {
        CommandAdapter::new(vec![
            Spec {
                name: "Open in Zed".to_string(),
                kind: "Repository".to_string(),
                argv: vec!["zed".to_string(), "{path}".to_string()],
                then: After::Run,
            },
            Spec {
                name: "Say name".to_string(),
                kind: "Repository".to_string(),
                argv: vec!["notify-send".to_string(), "repo: {name}".to_string()],
                then: After::Run,
            },
        ])
    }

    fn argv(request: &InvocationRequest) -> Vec<String> {
        request
            .payload
            .downcast_ref::<RunCommandRequest>()
            .unwrap()
            .argv
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_command_is_offered_on_its_kind_under_the_name_the_user_gave() {
        let actions = adapter().actions(&[item("Repository", "manifold", Some("/r/manifold"))]);
        let labels: Vec<_> = actions.iter().map(|action| action.label.as_str()).collect();
        assert_eq!(labels, ["Open in Zed", "Say name"]);
    }

    #[test]
    fn it_is_not_offered_on_another_kind() {
        assert!(
            adapter()
                .actions(&[item("File", "a", Some("/a"))])
                .is_empty()
        );
    }

    #[test]
    fn a_command_that_needs_a_path_is_not_offered_where_there_is_none() {
        let actions = adapter().actions(&[item("Repository", "manifold", None)]);
        let labels: Vec<_> = actions.iter().map(|action| action.label.as_str()).collect();
        assert_eq!(labels, ["Say name"]);
    }

    #[test]
    fn several_items_get_no_command_because_what_that_means_is_not_decided() {
        let two = [
            item("Repository", "a", Some("/a")),
            item("Repository", "b", Some("/b")),
        ];
        assert!(adapter().actions(&two).is_empty());
    }

    #[test]
    fn placeholders_are_filled_into_the_argument_they_are_in() {
        let subject = [item("Repository", "manifold", Some("/r/manifold"))];
        let requests = adapter().invoke(&ActionId::from_str("user:Open in Zed"), &subject, None);
        assert_eq!(argv(&requests[0]), ["zed", "/r/manifold"]);
        let requests = adapter().invoke(&ActionId::from_str("user:Say name"), &subject, None);
        assert_eq!(argv(&requests[0]), ["notify-send", "repo: manifold"]);
    }

    #[test]
    fn what_an_item_is_called_cannot_add_arguments() {
        // A name with spaces, quotes and a semicolon stays inside its argument.
        let subject = [item("Repository", "x y\" ; rm -rf ~", Some("/r/a b"))];
        let requests = adapter().invoke(&ActionId::from_str("user:Say name"), &subject, None);
        assert_eq!(
            argv(&requests[0]),
            ["notify-send", "repo: x y\" ; rm -rf ~"]
        );
        let requests = adapter().invoke(&ActionId::from_str("user:Open in Zed"), &subject, None);
        assert_eq!(argv(&requests[0]), ["zed", "/r/a b"], "still two arguments");
    }

    #[test]
    fn an_action_it_does_not_have_runs_nothing() {
        let subject = [item("Repository", "manifold", Some("/r/manifold"))];
        assert!(
            adapter()
                .invoke(&ActionId::from_str("user:Nope"), &subject, None)
                .is_empty()
        );
        // Nor on a kind it was not written for, even by a correct name.
        let file = [item("File", "a", Some("/a"))];
        assert!(
            adapter()
                .invoke(&ActionId::from_str("user:Open in Zed"), &file, None)
                .is_empty()
        );
    }

    #[test]
    fn a_path_that_is_not_utf8_reaches_the_program_unchanged() {
        use std::os::unix::ffi::OsStrExt;
        let raw = std::ffi::OsStr::from_bytes(b"/r/\xff\xfe");
        let mut repository = item("Repository", "odd", None);
        repository.attributes.insert(
            AttributeName::new(PATH_ATTRIBUTE),
            Attribute::Path(PathBuf::from(raw)),
        );
        let requests =
            adapter().invoke(&ActionId::from_str("user:Open in Zed"), &[repository], None);
        let sent = &requests[0]
            .payload
            .downcast_ref::<RunCommandRequest>()
            .unwrap()
            .argv[1];
        assert_eq!(sent.as_os_str(), raw);
    }
}
