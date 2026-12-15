//! Explicit hardware catalogue. A client cannot submit a scope or provider list.
use manifold_core::Core;
use manifold_session::surface::{Domain, Schema};
use manifold_vocab::{Attribute, AttributeName, Item};

fn text(i: &Item, k: &str) -> Option<String> {
    match i.attributes.get(&AttributeName::new(k))? {
        Attribute::Text(t) if !t.is_empty() => Some(t.clone()),
        _ => None,
    }
}
fn endpoint(i: &Item) -> Option<(String, String)> {
    if i.provenance != "audio" || !matches!(i.kind.as_str(), "AudioInput" | "AudioOutput") {
        return None;
    }
    Some((
        text(i, "output-id")?,
        format!(
            "{}:{}",
            text(i, "audio-generation")?,
            text(i, "audio-serial")?
        ),
    ))
}
fn audio(start: &str) -> Core {
    let mut core = manifold_wiring::core_for("audio");
    core.begin(start);
    core
}
const LEVEL: &[(&str, Schema)] = &[
    ("audio-set-level", Schema::Delta),
    ("output-default", Schema::None),
    ("output-mute", Schema::None),
];
const TRANSPORT: &[(&str, Schema)] = &[
    ("play-pause", Schema::None),
    ("player-next", Schema::None),
    ("player-previous", Schema::None),
    ("player-louder", Schema::None),
    ("player-quieter", Schema::None),
];
fn player(i: &Item) -> Option<(String, String)> {
    if i.provenance != "audio" || i.kind != "MediaPlayer" {
        return None;
    }
    let stable = text(i, "player-desktop").or_else(|| text(i, "player-id"))?;
    Some((
        stable,
        format!("{}:{}", text(i, "player-owner")?, text(i, "player-id")?),
    ))
}
pub fn domain(name: &str) -> Option<Domain> {
    Some(match name {
        "outputs" => Domain {
            open: || audio("@audio #outputs"),
            identify: endpoint,
            actions: LEVEL,
        },
        "inputs" => Domain {
            open: || audio("@audio #inputs"),
            identify: endpoint,
            actions: LEVEL,
        },
        // The user chooses one existing stream. A shared destination can
        // never satisfy this domain, even if it has the same name.
        "playback" => Domain {
            open: || audio("@audio #streams"),
            identify: |i| {
                if i.provenance != "audio" || i.kind != "PlaybackStream" {
                    return None;
                }
                let app = text(i, "audio-stream-application")?;
                let name = text(i, "output-id")?;
                Some((
                    format!("{}:{app}{name}", app.len()),
                    format!(
                        "{}:{}",
                        text(i, "audio-generation")?,
                        text(i, "audio-serial")?
                    ),
                ))
            },
            actions: &[
                ("audio-set-level", Schema::Delta),
                ("output-mute", Schema::None),
            ],
        },
        "players" => Domain {
            open: || audio("@audio #players"),
            identify: player,
            actions: TRANSPORT,
        },
        "last-player" => Domain {
            open: || audio("@audio #last"),
            identify: |i| {
                if !i
                    .facets
                    .contains(&manifold_vocab::Facet("audio-last".into()))
                {
                    return None;
                }
                Some(("last-player".into(), player(i)?.1))
            },
            actions: TRANSPORT,
        },
        "scenes" => {
            Domain {
                open: || audio("@audio #scenes"),
                identify: |i| {
                    let card = &i.presentation_hints;
                    // A confirmation must always show the complete preview.
                    if i.provenance != "audio"
                        || i.kind != "AudioScene"
                        || card.supporting.len() > 4
                        || card.supporting.iter().chain([&card.primary]).any(|line| {
                            line.chars().count() > 96 || line.contains(char::is_control)
                        })
                    {
                        return None;
                    }
                    Some((
                        card.primary.clone(),
                        text(i, "scene-changes").unwrap_or_default(),
                    ))
                },
                actions: &[("scene-apply", Schema::Confirmation)],
            }
        }
        "balance" => Domain {
            open: || audio("@audio #balance"),
            identify: |i| {
                if i.provenance != "audio" || i.kind != "AudioBalance" {
                    return None;
                }
                Some((
                    i.presentation_hints.primary.clone(),
                    text(i, "balance-binding")?,
                ))
            },
            actions: &[
                ("balance-capture", Schema::Confirmation),
                ("balance-adjust", Schema::Delta),
                ("balance-center", Schema::None),
                ("balance-restore", Schema::None),
                ("balance-left", Schema::Value),
                ("balance-right", Schema::Value),
            ],
        },
        "counter" => Domain {
            open: || {
                let mut core = manifold_wiring::core_for("counter");
                core.begin("@counter");
                core
            },
            identify: |i| {
                (i.provenance == "system-counter" && i.kind == "Counter")
                    .then(|| ("counter".into(), "counter".into()))
            },
            actions: &[],
        },
        _ => return None,
    })
}
