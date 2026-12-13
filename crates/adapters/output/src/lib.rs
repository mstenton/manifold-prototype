//! What a place sound can go affords (§4.1).

use manifold_adapter::Adapter;
use manifold_protocols::{AudioOutputCommand, AudioOutputRequest};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, RequestKind,
};

const OUTPUT_FACET: &str = "audio-output";
const ID_ATTRIBUTE: &str = "output-id";
/// Which of `default`, `muted`, `full` and `silent` hold, comma separated.
const STATE_ATTRIBUTE: &str = "output-state";

pub struct OutputAdapter;

fn text<'a>(item: &'a Item, name: &str) -> Option<&'a str> {
    match item.attributes.get(&AttributeName::new(name)) {
        Some(Attribute::Text(text)) => Some(text),
        _ => None,
    }
}

fn one(subject: &[Item]) -> Option<(&str, Vec<&str>)> {
    let [item] = subject else {
        return None;
    };
    if !item.facets.contains(&Facet(OUTPUT_FACET.to_string())) {
        return None;
    }
    let state = text(item, STATE_ATTRIBUTE).unwrap_or_default();
    Some((text(item, ID_ATTRIBUTE)?, state.split(',').collect()))
}

const COMMANDS: [(&str, AudioOutputCommand); 4] = [
    ("output-default", AudioOutputCommand::MakeDefault),
    ("output-mute", AudioOutputCommand::ToggleMute),
    ("output-louder", AudioOutputCommand::Louder),
    ("output-quieter", AudioOutputCommand::Quieter),
];

impl Adapter for OutputAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let Some((_, state)) = one(subject) else {
            return Vec::new();
        };
        let holds = |name: &str| state.contains(&name);
        COMMANDS
            .into_iter()
            .filter_map(|(id, command)| {
                let (label, glyph) = match command {
                    AudioOutputCommand::MakeDefault => {
                        (!holds("default")).then_some(("Use this output", "\u{f00c}"))?
                    }
                    AudioOutputCommand::ToggleMute if holds("muted") => ("Unmute", "\u{f028}"),
                    AudioOutputCommand::ToggleMute => ("Mute", "\u{f026}"),
                    AudioOutputCommand::Louder => {
                        (!holds("full")).then_some(("Louder", "\u{f067}"))?
                    }
                    AudioOutputCommand::Quieter => {
                        (!holds("silent")).then_some(("Quieter", "\u{f068}"))?
                    }
                };
                Some(Action {
                    id: ActionId::from_str(id),
                    label: label.to_string(),
                    glyph: glyph.to_string(),
                    performer: Performer::Integrator,
                    disposition: Disposition::Stay,
                    exposure: Exposure::ActionLayer,
                    premises: Vec::new(),
                    unavailable: None,
                    argument: None,
                })
            })
            .collect()
    }

    fn invoke(
        &self,
        action: &ActionId,
        subject: &[Item],
        _: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let Some((id, _)) = one(subject) else {
            return Vec::new();
        };
        COMMANDS
            .into_iter()
            .find(|(name, _)| action == &ActionId::from_str(name))
            .map(|(_, command)| InvocationRequest {
                kind: RequestKind("audio-output-command".into()),
                payload: Box::new(AudioOutputRequest {
                    id: id.to_string(),
                    command,
                }),
            })
            .into_iter()
            .collect()
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![(
            "AudioOutput".to_string(),
            ActionId::from_str("output-default"),
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(state: &str) -> Item {
        let text = |name: &str, value: &str| {
            (AttributeName::new(name), Attribute::Text(value.to_string()))
        };
        Item {
            identity: manifold_vocab::ItemId::from_str("o"),
            kind: "AudioOutput".to_string(),
            facets: [Facet(OUTPUT_FACET.to_string())].into(),
            attributes: [text(ID_ATTRIBUTE, "sink"), text(STATE_ATTRIBUTE, state)].into(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        }
    }

    #[test]
    fn only_what_would_change_something_is_offered() {
        let labels = |state: &str| {
            OutputAdapter
                .actions(&[output(state)])
                .into_iter()
                .map(|action| action.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(""), ["Use this output", "Mute", "Louder", "Quieter"]);
        assert_eq!(labels("default,muted,full"), ["Unmute", "Quieter"]);
    }
}
