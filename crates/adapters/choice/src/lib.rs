//! What a line handed in affords (§4.1, §7.2): being the answer. This is the
//! declaration half of "stdout is the simplest possible Adapter"; the write
//! itself is performed by whoever serves `ChooseRequest` (§4.2).

use manifold_adapter::Adapter;
use manifold_protocols::{CHOOSE_REQUEST, ChooseRequest};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, InvocationRequest, Item,
    Performer, RequestKind,
};

/// The kind the stdin Provider states for each line (§4.3).
const LINE_KIND: &str = "Line";
const CHOOSE_ACTION: &str = "choose";
/// What a line answers with, when its Provider states something other than
/// the line itself (§13.1: a Provider states what an Item is).
const ANSWER_ATTRIBUTE: &str = "answer";

pub struct ChoiceAdapter;

/// The line's own text unless its Provider states a different answer.
fn answer(item: &Item) -> String {
    match item.attributes.get(&AttributeName::new(ANSWER_ATTRIBUTE)) {
        Some(Attribute::Text(answer)) => answer.clone(),
        _ => item.presentation_hints.primary.clone(),
    }
}

impl Adapter for ChoiceAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        // Facet intersection over a Subject set (§4.4): a set is chooseable
        // only if every member is a line.
        if subject.is_empty() || !subject.iter().all(|item| item.kind == LINE_KIND) {
            return Vec::new();
        }
        vec![Action {
            id: ActionId::from_str(CHOOSE_ACTION),
            label: "Choose".to_string(),
            glyph: "\u{f00c}".to_string(),
            performer: Performer::Integrator,
            // `Dismiss`, not `DismissOnSuccess`: the caller is waiting on an
            // answer, and a session left open after a failed write would be
            // one nobody is reading.
            disposition: Disposition::Dismiss,
            exposure: Exposure::ActionLayer,
            premises: Vec::new(),
            unavailable: None,
            argument: None,
        }]
    }

    /// One request however many lines: choosing several is one answer.
    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        if action_id != &ActionId::from_str(CHOOSE_ACTION) {
            return Vec::new();
        }
        vec![InvocationRequest {
            kind: RequestKind(CHOOSE_REQUEST.into()),
            payload: Box::new(ChooseRequest {
                lines: subject.iter().map(answer).collect(),
            }),
        }]
    }

    /// Enter on a line is the answer; opening its Layer is what Tab is for.
    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![(LINE_KIND.to_string(), ActionId::from_str(CHOOSE_ACTION))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, kind: &str) -> Item {
        let mut item = Item {
            identity: manifold_vocab::ItemId::from_str(text),
            kind: kind.to_string(),
            facets: Default::default(),
            attributes: Default::default(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        };
        item.presentation_hints.primary = text.to_string();
        item
    }

    #[test]
    fn a_line_offers_choose_and_it_is_the_default() {
        let actions = ChoiceAdapter.actions(&[line("a", "Line")]);
        assert_eq!(actions.len(), 1);
        assert_eq!(
            ChoiceAdapter.default_for_kinds(),
            vec![("Line".to_string(), actions[0].id.clone())]
        );
    }

    #[test]
    fn a_set_is_chooseable_only_if_every_member_is_a_line() {
        assert!(
            ChoiceAdapter
                .actions(&[line("a", "Line"), line("b", "File")])
                .is_empty()
        );
        assert!(ChoiceAdapter.actions(&[]).is_empty());
    }

    #[test]
    fn several_lines_are_one_request_in_the_order_given() {
        let requests = ChoiceAdapter.invoke(
            &ActionId::from_str(CHOOSE_ACTION),
            &[line("b", "Line"), line("a", "Line")],
            None,
        );
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].kind, RequestKind(CHOOSE_REQUEST.into()));
        let chosen = requests[0].payload.downcast_ref::<ChooseRequest>().unwrap();
        assert_eq!(chosen.lines, ["b", "a"]);
    }

    #[test]
    fn another_action_is_not_this_adapters() {
        let none = ChoiceAdapter.invoke(&ActionId::from_str("copy"), &[line("a", "Line")], None);
        assert!(none.is_empty());
    }

    #[test]
    fn a_stated_answer_replaces_the_line_text() {
        let mut stated = line("beta", "Line");
        stated.attributes.insert(
            AttributeName::new(ANSWER_ATTRIBUTE),
            Attribute::Text("1".to_string()),
        );
        let requests = ChoiceAdapter.invoke(
            &ActionId::from_str(CHOOSE_ACTION),
            &[line("alpha", "Line"), stated],
            None,
        );
        let chosen = requests[0].payload.downcast_ref::<ChooseRequest>().unwrap();
        assert_eq!(chosen.lines, ["alpha", "1"]);
    }
}
