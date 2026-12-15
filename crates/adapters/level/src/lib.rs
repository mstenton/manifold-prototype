//! Three independent actionable shapes. Only the declared capability bids (§4.1).
use manifold_adapter::Adapter;
use manifold_protocols::{
    AUDIO_COMMAND, AudioCommand, AudioRequest, AudioTarget, LiveObject, NodeKey,
};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, RequestKind,
};

pub enum ControlAdapter {
    Level,
    Mute,
    Default,
}

fn text<'a>(item: &'a Item, key: &str) -> Option<&'a str> {
    match item.attributes.get(&AttributeName::new(key))? {
        Attribute::Text(t) => Some(t),
        _ => None,
    }
}

impl ControlAdapter {
    fn offers(
        &self,
        subject: &[Item],
    ) -> Vec<(&'static str, &'static str, &'static str, AudioCommand)> {
        let [item] = subject else { return vec![] };
        let facet = match self {
            Self::Level => "level",
            Self::Mute => "mute",
            Self::Default => "default",
        };
        if !item.facets.contains(&Facet(facet.into())) {
            return vec![];
        }
        let holds = |s: &str| {
            text(item, "output-state")
                .unwrap_or_default()
                .split(',')
                .any(|v| v == s)
        };
        match self {
            Self::Default if !holds("default") => vec![(
                "output-default",
                "Use this output",
                "\u{f00c}",
                AudioCommand::MakeDefault,
            )],
            Self::Mute => {
                let (label, glyph) = if holds("muted") {
                    ("Unmute", "\u{f028}")
                } else {
                    ("Mute", "\u{f026}")
                };
                vec![("output-mute", label, glyph, AudioCommand::ToggleMute)]
            }
            Self::Level => [
                (!holds("full")).then_some((
                    "output-louder",
                    "Louder",
                    "\u{f067}",
                    AudioCommand::StepLevel(5000),
                )),
                (!holds("silent")).then_some((
                    "output-quieter",
                    "Quieter",
                    "\u{f068}",
                    AudioCommand::StepLevel(-5000),
                )),
            ]
            .into_iter()
            .flatten()
            .collect(),
            _ => vec![],
        }
    }
}

fn target(item: &Item) -> Option<AudioTarget> {
    Some(AudioTarget {
        key: NodeKey(text(item, "output-id")?.into()),
        live: LiveObject {
            generation: text(item, "audio-generation")?.parse().ok()?,
            serial: text(item, "audio-serial")?.parse().ok()?,
        },
    })
}

impl Adapter for ControlAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        self.offers(subject)
            .into_iter()
            .map(|(id, label, glyph, _)| Action {
                id: ActionId::from_str(id),
                label: label.into(),
                glyph: glyph.into(),
                performer: Performer::Integrator,
                disposition: Disposition::Stay,
                exposure: Exposure::ActionLayer,
                premises: vec![],
                unavailable: None,
                argument: None,
            })
            .collect()
    }
    fn invoke(
        &self,
        action: &ActionId,
        subject: &[Item],
        _: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        self.offers(subject)
            .into_iter()
            .find(|(id, ..)| action == &ActionId::from_str(id))
            .and_then(|(_, _, _, command)| {
                Some(InvocationRequest {
                    kind: RequestKind(AUDIO_COMMAND.into()),
                    payload: Box::new(AudioRequest {
                        target: target(&subject[0])?,
                        command,
                    }),
                })
            })
            .into_iter()
            .collect()
    }
    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        if matches!(self, Self::Default) {
            vec![("AudioOutput".into(), ActionId::from_str("output-default"))]
        } else {
            vec![]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bids_and_requests_require_the_individual_capability() {
        let mut item = Item {
            identity: manifold_vocab::ItemId::from_str("o"),
            kind: "AudioOutput".into(),
            facets: [Facet("level".into())].into(),
            attributes: [
                ("output-id", "sink"),
                ("audio-serial", "2"),
                ("audio-generation", "3"),
                ("output-state", "full"),
            ]
            .map(|(k, v)| (AttributeName::new(k), Attribute::Text(v.into())))
            .into(),
            provenance: "test".into(),
            presentation_hints: Default::default(),
        };
        let one = std::slice::from_ref(&item);
        assert!(ControlAdapter::Mute.actions(one).is_empty());
        assert!(ControlAdapter::Default.actions(one).is_empty());
        let bids = ControlAdapter::Level.actions(one);
        assert_eq!(bids.len(), 1);
        let requests = ControlAdapter::Level.invoke(&bids[0].id, one, None);
        let r = requests[0].payload.downcast_ref::<AudioRequest>().unwrap();
        assert_eq!(r.command, AudioCommand::StepLevel(-5000));
        assert_eq!(
            r.target.live,
            LiveObject {
                serial: 2,
                generation: 3
            }
        );
        item.facets.insert(Facet("mute".into()));
        assert_eq!(ControlAdapter::Mute.actions(&[item])[0].label, "Mute");
    }
}
