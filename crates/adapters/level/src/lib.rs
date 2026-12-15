//! Three independent actionable shapes. Only the declared capability bids (§4.1).
mod balance;
pub use balance::BalanceAdapter;
use manifold_adapter::Adapter;
use manifold_protocols::{
    AUDIO_COMMAND, AudioCommand, AudioRequest, AudioTarget, LiveObject, NodeKey,
};
use manifold_vocab::{
    Action, ActionId, Argument, ArgumentRequirement, Attribute, AttributeName, Disposition,
    Exposure, Facet, InvocationRequest, Item, Performer, RequestKind,
};

pub enum ControlAdapter {
    Level,
    Left,
    Right,
    Stereo,
    Mute,
    Default,
    Move,
    Device,
    Preference,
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
            Self::Left | Self::Right | Self::Stereo => return vec![],
            Self::Mute => "mute",
            Self::Default => "default",
            Self::Preference => "audio-preference",
            Self::Device => "audio-choice",
            Self::Move => "audio-movable",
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
            Self::Preference => [
                holds("on").then_some((
                    "audio-disable",
                    "Disable for this session",
                    "\u{f204}",
                    AudioCommand::SetPreference(false),
                )),
                holds("off").then_some((
                    "audio-enable",
                    "Enable for this session",
                    "\u{f205}",
                    AudioCommand::SetPreference(true),
                )),
                Some((
                    "audio-reset",
                    "Reset session to default",
                    "\u{f0e2}",
                    AudioCommand::ResetPreference,
                )),
                holds("persistent").then_some((
                    "audio-save",
                    "Save current value for future sessions",
                    "\u{f0c7}",
                    AudioCommand::SavePreference,
                )),
                (holds("persistent") && holds("saved")).then_some((
                    "audio-forget",
                    "Remove saved override",
                    "\u{f1f8}",
                    AudioCommand::ForgetPreference,
                )),
            ]
            .into_iter()
            .flatten()
            .collect(),
            Self::Device => {
                let Some(index) = text(item, "audio-index").and_then(|v| v.parse().ok()) else {
                    return vec![];
                };
                match item.kind.as_str() {
                    "AudioProfile" => vec![(
                        "audio-profile",
                        "Set profile",
                        "\u{f00c}",
                        AudioCommand::SetProfile(index),
                    )],
                    "AudioPort" => text(item, "audio-port-device")
                        .and_then(|v| v.parse().ok())
                        .map(|device| {
                            (
                                "audio-port",
                                "Use port",
                                "\u{f00c}",
                                AudioCommand::SetPort { index, device },
                            )
                        })
                        .into_iter()
                        .collect(),
                    _ => vec![],
                }
            }
            Self::Default if !holds("default") => vec![(
                "output-default",
                if item.kind == "AudioInput" {
                    "Use this input"
                } else {
                    "Use this output"
                },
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

// Parse decimal percentages directly. A leading sign means an adjustment.
fn level(text: &str) -> Option<AudioCommand> {
    let text = text.trim().trim_end_matches('%');
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty()
        || fraction.len() > 3
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let value = whole
        .parse::<u32>()
        .ok()?
        .checked_mul(1000)?
        .checked_add(format!("{fraction:0<3}").parse::<u32>().ok()?)?;
    if value > 100_000 {
        return None;
    }
    Some(match text.as_bytes()[0] {
        b'+' => AudioCommand::StepLevel(value as i32),
        b'-' => AudioCommand::StepLevel(-(value as i32)),
        _ => AudioCommand::SetLevel(value),
    })
}

fn argument_action(adapter: &ControlAdapter, subject: &[Item]) -> Option<Action> {
    let [item] = subject else {
        return None;
    };
    let (id, label, argument) = match adapter {
        ControlAdapter::Left | ControlAdapter::Right | ControlAdapter::Stereo
            if item.facets.contains(&Facet("stereo-level".into())) =>
        {
            let (id, label) = match adapter {
                ControlAdapter::Left => ("level-left", "Set left channel (%)"),
                ControlAdapter::Right => ("level-right", "Set right channel (%)"),
                _ => (
                    "level-stereo",
                    "Stereo balance (−100 left, 0 centre, +100 right)",
                ),
            };
            (
                id,
                label,
                ArgumentRequirement::Text {
                    initial: String::new(),
                },
            )
        }
        ControlAdapter::Preference
            if item.facets.contains(&Facet("audio-preference".into()))
                && text(item, "output-state")?
                    .split(',')
                    .any(|v| v == "percentage") =>
        {
            (
                "audio-set-duck",
                "Set ducking level (%)",
                ArgumentRequirement::Text {
                    initial: String::new(),
                },
            )
        }
        ControlAdapter::Level if item.facets.contains(&Facet("level".into())) => (
            "audio-set-level",
            "Set level (%) or adjust (+/−)",
            ArgumentRequirement::Text {
                initial: String::new(),
            },
        ),
        ControlAdapter::Move if item.facets.contains(&Facet("audio-movable".into())) => {
            let destination = match item.kind.as_str() {
                "PlaybackStream" => "audio-output",
                "CaptureStream" => "audio-input",
                _ => return None,
            };
            (
                "audio-move",
                "Move stream",
                ArgumentRequirement::Selection {
                    facets: [Facet(destination.into())].into(),
                },
            )
        }
        _ => return None,
    };
    Some(Action {
        id: ActionId::from_str(id),
        label: label.into(),
        glyph: "\u{f028}".into(),
        performer: Performer::Integrator,
        disposition: Disposition::Stay,
        exposure: Exposure::ActionLayer,
        premises: vec![],
        unavailable: None,
        argument: Some(argument),
    })
}

fn premises(item: &Item) -> Vec<manifold_vocab::PremiseRequest> {
    let Some(desktop) = text(item, "related-desktop") else {
        return vec![];
    };
    vec![manifold_vocab::PremiseRequest::new(
        RequestKind("player-associated".into()),
        manifold_vocab::PremiseFailure::Unavailable,
        manifold_protocols::PlayerAssociation {
            id: text(item, "related-player").unwrap_or_default().into(),
            owner: text(item, "related-owner").unwrap_or_default().into(),
            desktop: desktop.into(),
        },
    )]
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
            .chain(argument_action(self, subject))
            .map(|mut a| {
                a.premises = premises(&subject[0]);
                a
            })
            .collect()
    }
    fn invoke(
        &self,
        action: &ActionId,
        subject: &[Item],
        argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let command = if argument_action(self, subject).is_some_and(|a| a.id == *action) {
            match (self, argument) {
                (Self::Preference, Some(Argument::Text(input))) => match level(input) {
                    Some(AudioCommand::SetLevel(v)) => Some(AudioCommand::SetDuckLevel(v)),
                    _ => None,
                },
                (Self::Level, Some(Argument::Text(input))) => level(input),
                (Self::Left | Self::Right | Self::Stereo, Some(Argument::Text(input))) => {
                    match (self, level(input)) {
                        (Self::Left, Some(AudioCommand::SetLevel(v))) => {
                            Some(AudioCommand::SetLeft(v))
                        }
                        (Self::Right, Some(AudioCommand::SetLevel(v))) => {
                            Some(AudioCommand::SetRight(v))
                        }
                        (Self::Stereo, Some(AudioCommand::SetLevel(v))) => {
                            Some(AudioCommand::StereoBalance(v as i32))
                        }
                        (Self::Stereo, Some(AudioCommand::StepLevel(v))) => {
                            Some(AudioCommand::StereoBalance(v))
                        }
                        _ => None,
                    }
                }
                (Self::Move, Some(Argument::Item(endpoint))) => {
                    target(endpoint).map(|t| AudioCommand::MoveTo(t.live))
                }
                _ => None,
            }
        } else {
            self.offers(subject)
                .into_iter()
                .find(|(id, ..)| action == &ActionId::from_str(id))
                .map(|(_, _, _, cmd)| cmd)
        };
        command
            .and_then(|command| {
                Some(InvocationRequest {
                    kind: RequestKind(AUDIO_COMMAND.into()),
                    payload: Box::new(AudioRequest {
                        associated_application: text(&subject[0], "related-desktop")
                            .filter(|_| text(&subject[0], "explicit-endpoint").is_none())
                            .map(str::to_owned),
                        group: if subject[0].kind == "AudioApplication" {
                            Some(manifold_protocols::AudioGroup {
                                application: text(&subject[0], "audio-application")?.into(),
                                serials: text(&subject[0], "audio-members")?
                                    .split(',')
                                    .map(str::parse)
                                    .collect::<Result<_, _>>()
                                    .ok()?,
                            })
                        } else {
                            None
                        },
                        target: target(&subject[0])?,
                        command: if subject[0].kind == "AudioApplication"
                            && command == AudioCommand::ToggleMute
                        {
                            AudioCommand::SetMute(
                                !text(&subject[0], "output-state")?
                                    .split(',')
                                    .any(|s| s == "muted"),
                            )
                        } else {
                            command
                        },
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

/// One explicit confirmation covers the entire preview, including its
/// frozen identities. No toggle or relative change can be encoded.
pub struct SceneAdapter;

fn scene(subject: &[Item]) -> Option<manifold_protocols::SceneRequest> {
    let [item] = subject else { return None };
    if !item.facets.contains(&Facet("scene-ready".into())) {
        return None;
    }
    serde_json::from_str(text(item, "scene-changes")?).ok()
}
impl Adapter for SceneAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        let Some(scene) = scene(subject) else {
            return vec![];
        };
        vec![Action {
            id: ActionId::from_str("scene-apply"),
            label: format!(
                "Apply to {} targets (changes may be partial)",
                scene.0.len()
            ),
            glyph: "\u{f00c}".into(),
            performer: Performer::Integrator,
            disposition: Disposition::Stay,
            exposure: Exposure::ActionLayer,
            premises: vec![],
            unavailable: None,
            argument: Some(ArgumentRequirement::Confirmation),
        }]
    }
    fn invoke(
        &self,
        id: &ActionId,
        subject: &[Item],
        _: Option<Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        if *id != ActionId::from_str("scene-apply") {
            return vec![];
        }
        scene(subject)
            .map(|request| InvocationRequest {
                kind: RequestKind(manifold_protocols::AUDIO_SCENE.into()),
                payload: Box::new(request),
            })
            .into_iter()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_levels_are_exact_and_bounded() {
        assert_eq!(level("45.125%"), Some(AudioCommand::SetLevel(45125)));
        assert_eq!(level("-0.5"), Some(AudioCommand::StepLevel(-500)));
        assert_eq!(level("+2"), Some(AudioCommand::StepLevel(2000)));
        for bad in ["NaN", "100.001", "-2.0001", "99999999999", "--1", ""] {
            assert_eq!(level(bad), None);
        }
    }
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
        assert_eq!(bids.len(), 2);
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
