//! What a piece of text affords (§4.1): putting it on the clipboard, or typing
//! it where the person was.

use manifold_adapter::Adapter;
use manifold_protocols::{InsertTextRequest, OpenUrlRequest, RecordUseRequest, search_url};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, CopyTextRequest, Disposition, Exposure, Facet,
    InvocationRequest, Item, Performer, RequestKind,
};

const TEXT_FACET: &str = "text";
const TEXT_ATTRIBUTE: &str = "text";
/// Optional: where an item's emitter remembers what was last used.
const RECENT_ATTRIBUTE: &str = "recent-list";
const COPY_ACTION: &str = "copy-text";
const INSERT_ACTION: &str = "insert-text";
const SEARCH_ACTION: &str = "search-web";

#[derive(Default)]
pub struct TextAdapter {
    search_template: Option<String>,
}

impl TextAdapter {
    pub fn new(search_template: Option<&str>) -> Self {
        Self {
            search_template: search_template.map(str::to_string),
        }
    }
}

fn text(item: &Item) -> Option<&str> {
    if !item.facets.contains(&Facet(TEXT_FACET.to_string())) {
        return None;
    }
    match item.attributes.get(&AttributeName::new(TEXT_ATTRIBUTE)) {
        Some(Attribute::Text(text)) => Some(text),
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

impl Adapter for TextAdapter {
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        if subject.is_empty() || !subject.iter().all(|item| text(item).is_some()) {
            return Vec::new();
        }
        let mut actions = vec![
            action(COPY_ACTION, "Copy", "\u{f0c5}"),
            action(INSERT_ACTION, "Insert", "\u{f11c}"),
        ];
        if self.search_template.is_some()
            && let [item] = subject
            && text(item).is_some_and(|text| !text.trim().is_empty())
        {
            actions.push(action(SEARCH_ACTION, "Search the web", "\u{f0ac}"));
        }
        actions
    }

    /// Several items are one piece of text, concatenated in the order given:
    /// a clipboard holds one value.
    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        if action_id == &ActionId::from_str(SEARCH_ACTION) {
            if let (Some(template), [item]) = (&self.search_template, subject)
                && let Some(query) = text(item).map(str::trim).filter(|text| !text.is_empty())
            {
                return vec![InvocationRequest {
                    kind: RequestKind("url-open".into()),
                    payload: Box::new(OpenUrlRequest {
                        url: search_url(template, query),
                    }),
                }];
            }
            return Vec::new();
        }
        let combined: String = subject.iter().filter_map(text).collect();
        let request = if action_id == &ActionId::from_str(COPY_ACTION) {
            InvocationRequest {
                kind: RequestKind("text-copy".into()),
                payload: Box::new(CopyTextRequest { text: combined }),
            }
        } else if action_id == &ActionId::from_str(INSERT_ACTION) {
            InvocationRequest {
                kind: RequestKind("text-insert".into()),
                payload: Box::new(InsertTextRequest { text: combined }),
            }
        } else {
            return Vec::new();
        };
        let uses = subject.iter().filter_map(|item| {
            let Some(Attribute::Path(list)) =
                item.attributes.get(&AttributeName::new(RECENT_ATTRIBUTE))
            else {
                return None;
            };
            Some(InvocationRequest {
                kind: RequestKind("use-record".into()),
                payload: Box::new(RecordUseRequest {
                    list: list.clone(),
                    value: text(item)?.to_string(),
                }),
            })
        });
        std::iter::once(request).chain(uses).collect()
    }

    /// An emoji is wanted where one was typing, not stored for later.
    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![("Emoji".to_string(), ActionId::from_str(INSERT_ACTION))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(identity: &str, value: &str, recent: bool) -> Item {
        let mut item = Item {
            identity: manifold_vocab::ItemId::from_str(identity),
            kind: "Emoji".to_string(),
            facets: [Facet(TEXT_FACET.to_string())].into(),
            attributes: [(
                AttributeName::new(TEXT_ATTRIBUTE),
                Attribute::Text(value.to_string()),
            )]
            .into(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        };
        if recent {
            item.attributes.insert(
                AttributeName::new(RECENT_ATTRIBUTE),
                Attribute::Path("/tmp/recent".into()),
            );
        }
        item
    }

    #[test]
    fn using_a_remembered_item_also_records_it() {
        let requests = TextAdapter::default().invoke(
            &ActionId::from_str(INSERT_ACTION),
            &[item("a", "A", true), item("b", "B", false)],
            None,
        );
        assert_eq!(requests.len(), 2);
        let insert = requests[0].payload.downcast_ref::<InsertTextRequest>();
        assert_eq!(insert.unwrap().text, "AB");
        let record = requests[1].payload.downcast_ref::<RecordUseRequest>();
        assert_eq!(record.unwrap().value, "A");
    }
}
