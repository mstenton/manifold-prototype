use super::*;
use manifold_protocols::{BALANCE_COMMAND, BalanceCommand, BalanceRequest, BalanceTarget};

pub struct BalanceAdapter;
fn binding(subject: &[Item]) -> Option<BalanceTarget> {
    let [item] = subject else { return None };
    if !item.facets.contains(&Facet("audio-balance".into())) {
        return None;
    }
    serde_json::from_str(text(item, "balance-target")?).ok()
}
fn offer(id: &str, label: &str, argument: Option<ArgumentRequirement>) -> Action {
    Action {
        id: ActionId::from_str(id),
        label: label.into(),
        glyph: "\u{f24e}".into(),
        performer: Performer::Integrator,
        disposition: Disposition::Stay,
        exposure: Exposure::ActionLayer,
        premises: vec![],
        unavailable: None,
        argument,
    }
}
/// An output the user could pair with another, and the key the pair stores for it.
fn pairable(item: &Item) -> Option<String> {
    (item.provenance == "audio" && item.kind == "AudioOutput")
        .then(|| text(item, "output-id").map(|id| format!("output:{id}")))
        .flatten()
}
impl Adapter for BalanceAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if let [item] = subject
            && pairable(item).is_some()
        {
            return vec![offer(
                "balance-pair",
                "Balance with another output",
                Some(ArgumentRequirement::Selection {
                    facets: Default::default(),
                }),
            )];
        }
        let Some(t) = binding(subject) else {
            return vec![];
        };
        if t.revision == 0 {
            return vec![offer(
                "balance-capture",
                "Save current levels as independent bases",
                Some(ArgumentRequirement::Confirmation),
            )];
        }
        let mut actions = vec![];
        if t.live.is_some() {
            let input = || {
                Some(ArgumentRequirement::Text {
                    initial: String::new(),
                })
            };
            actions.extend([
                offer(
                    "balance-adjust",
                    "Adjust balance by signed percentage",
                    input(),
                ),
                offer(
                    "balance-position",
                    "Set position (−100 left to +100 right)",
                    input(),
                ),
                offer("balance-center", "Centre at saved bases", None),
                offer("balance-restore", "Restore saved position and levels", None),
                offer("balance-left", "Set left base (%)", input()),
                offer("balance-right", "Set right base (%)", input()),
            ]);
        }
        actions.push(offer(
            "balance-forget",
            "Forget saved bases without changing levels",
            Some(ArgumentRequirement::Confirmation),
        ));
        actions
    }
    fn invoke(
        &self,
        id: &ActionId,
        subject: &[Item],
        argument: Option<Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        if id == &ActionId::from_str("balance-pair") {
            // The subject is the left output and the argument the right one.
            let ([left], Some(Argument::Item(right))) = (subject, &argument) else {
                return vec![];
            };
            let (Some(a), Some(b)) = (pairable(left), pairable(right)) else {
                return vec![];
            };
            let name = format!(
                "{} \u{2194} {}",
                left.presentation_hints.primary, right.presentation_hints.primary
            );
            return vec![InvocationRequest {
                kind: RequestKind(BALANCE_COMMAND.into()),
                payload: Box::new(BalanceRequest {
                    target: BalanceTarget {
                        name: name.chars().filter(|c| !c.is_control()).take(96).collect(),
                        keys: [a, b],
                        live: None,
                        revision: 0,
                    },
                    command: BalanceCommand::Declare,
                }),
            }];
        }
        let Some(target) = binding(subject) else {
            return vec![];
        };
        if !self.actions(subject).iter().any(|a| &a.id == id) {
            return vec![];
        }
        let is = |s| id == &ActionId::from_str(s);
        let command = if is("balance-capture") {
            BalanceCommand::Capture
        } else if is("balance-forget") {
            BalanceCommand::Forget
        } else if is("balance-center") {
            BalanceCommand::Position(0)
        } else if is("balance-restore") {
            BalanceCommand::Restore
        } else {
            let Some(Argument::Text(s)) = argument else {
                return vec![];
            };
            match level(s) {
                Some(AudioCommand::StepLevel(d)) if is("balance-adjust") => {
                    BalanceCommand::Adjust(d)
                }
                Some(AudioCommand::StepLevel(d)) if is("balance-position") => {
                    BalanceCommand::Position(d)
                }
                Some(AudioCommand::SetLevel(v)) if is("balance-position") => {
                    BalanceCommand::Position(v as i32)
                }
                Some(AudioCommand::SetLevel(v)) if is("balance-left") || is("balance-right") => {
                    BalanceCommand::Base(usize::from(is("balance-right")), v)
                }
                _ => return vec![],
            }
        };
        vec![InvocationRequest {
            kind: RequestKind(BALANCE_COMMAND.into()),
            payload: Box::new(BalanceRequest { target, command }),
        }]
    }
}
