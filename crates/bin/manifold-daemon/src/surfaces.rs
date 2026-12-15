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
fn level(i: &Item) -> Option<u16> {
    text(i, "audio-level")?.parse().ok()
}
fn meter(i: &Item) -> Option<(Core, manifold_vocab::CardKey)> {
    let input = i.kind == "AudioInput";
    let mut core = audio(if input {
        "@audio #meters #inputs"
    } else {
        "@audio #meters"
    });
    if input {
        core.set_buffer(&text(i, "output-id")?);
    } else {
        core.render();
    }
    let id = manifold_vocab::ItemId::from_str(&text(i, "audio-meter-key")?);
    core.top_layer()
        .items()
        .iter()
        .find(|m| m.identity == id && !m.presentation_hints.bound_slots.is_empty())?;
    Some((core, manifold_vocab::CardKey::Item(id)))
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
            measurements: false,
            meter: Some((false, meter, level)),
            level: None,
            open: || audio("@audio #outputs"),
            identify: endpoint,
            actions: LEVEL,
        },
        // The outputs a pair can be made from. The only action is choosing the
        // second one, so a Frontend never sees a pair's keys or the files.
        "pairing" => Domain {
            measurements: false,
            meter: None,
            level: None,
            open: || audio("@audio #outputs"),
            identify: endpoint,
            actions: &[("balance-pair", Schema::Candidate)],
        },
        "buses" => Domain {
            measurements: false,
            meter: None,
            level: Some(level),
            open: || audio("@audio #outputs"),
            identify: |i| {
                if i.kind != "AudioOutput"
                    || !i
                        .facets
                        .contains(&manifold_vocab::Facet("audio-bus".into()))
                {
                    return None;
                }
                endpoint(i)
            },
            actions: &[
                ("audio-set-level", Schema::Delta),
                ("output-mute", Schema::None),
            ],
        },
        "device-inputs" => Domain {
            measurements: false,
            meter: Some((true, meter, level)),
            level: None,
            open: || audio("@audio #inputs"),
            identify: |i| Some((text(i, "audio-binding-digest")?, endpoint(i)?.1)),
            actions: LEVEL,
        },
        "monitor-streams" => Domain {
            measurements: false,
            meter: None,
            level: Some(level),
            open: || audio("@audio #streams"),
            identify: |i| {
                if i.kind != "PlaybackStream" || i.provenance != "audio" {
                    return None;
                }
                Some((
                    text(i, "audio-binding-digest")?,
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
        "fixed-players" => Domain {
            measurements: false,
            meter: None,
            level: None,
            open: || audio("@audio #players"),
            identify: |i| {
                let desktop = text(i, "player-desktop")?;
                Some((
                    format!("{}:{desktop}{}", desktop.len(), text(i, "player-identity")?),
                    player(i)?.1,
                ))
            },
            actions: TRANSPORT,
        },
        "inputs" => Domain {
            measurements: false,
            meter: Some((true, meter, level)),
            level: None,
            open: || audio("@audio #inputs"),
            identify: endpoint,
            actions: LEVEL,
        },
        // The user chooses one existing stream. A shared destination can
        // never satisfy this domain, even if it has the same name.
        "playback" => Domain {
            measurements: false,
            meter: None,
            level: Some(level),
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
            measurements: false,
            meter: None,
            level: None,
            open: || audio("@audio #players"),
            identify: player,
            actions: TRANSPORT,
        },
        "last-player" => Domain {
            measurements: false,
            meter: None,
            level: None,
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
                measurements: false,
                meter: None,
                level: None,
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
            measurements: false,
            meter: None,
            level: None,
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
                ("balance-forget", Schema::Confirmation),
            ],
        },
        "metrics" => Domain {
            measurements: true,
            meter: None,
            level: None,
            open: || {
                let mut core = manifold_wiring::core_for("system");
                core.enable_surface_catalogue();
                core.begin("@system #reading");
                core
            },
            identify: |i| {
                if i.provenance != "system" || i.kind != "Reading" {
                    return None;
                }
                Some((text(i, "measurement-id")?, text(i, "system-key")?))
            },
            actions: &[],
        },
        "counter" => Domain {
            measurements: false,
            meter: None,
            level: None,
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
