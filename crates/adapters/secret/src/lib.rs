//! What a stored secret affords (§4.1), and the store holding it. Which
//! program keeps them is not known here (§4.2).

use manifold_adapter::Adapter;
use manifold_protocols::{
    CopySecretRequest, EditSecretRequest, ManageSecretsRequest, OpenSecretUrlRequest, SecretField,
    ShowSecretRequest,
};
use manifold_vocab::{
    Action, ActionId, Attribute, AttributeName, Disposition, Exposure, Facet, InvocationRequest,
    Item, Performer, RequestKind,
};

const SECRET_FACET: &str = "secret";
const STORE_FACET: &str = "secret-store";
const NAME_ATTRIBUTE: &str = "secret-name";
const MANAGE_ACTION: &str = "manage-secrets";
const COPY_PASSWORD: &str = "copy-password";

/// Id, label and glyph of what a single secret affords.
const SECRET_ACTIONS: [(&str, &str, &str); 7] = [
    (COPY_PASSWORD, "Copy password", "\u{f084}"),
    ("copy-username", "Copy username", "\u{f007}"),
    ("copy-code", "Copy one-time code", "\u{f017}"),
    ("copy-secret-url", "Copy URL", "\u{f0c1}"),
    ("open-secret-url", "Open URL", "\u{f08e}"),
    ("show-secret", "Show fields", "\u{f06e}"),
    ("edit-secret", "Edit", "\u{f044}"),
];

pub struct SecretAdapter;

fn secret_name(item: &Item) -> Option<&str> {
    if !item.facets.contains(&Facet(SECRET_FACET.to_string())) {
        return None;
    }
    match item.attributes.get(&AttributeName::new(NAME_ATTRIBUTE)) {
        Some(Attribute::Text(name)) => Some(name),
        _ => None,
    }
}

fn is_store(item: &Item) -> bool {
    item.facets.contains(&Facet(STORE_FACET.to_string()))
}

/// Every one of these closes the launcher: reading a secret may ask for a
/// passphrase, which needs the keyboard this surface holds.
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

impl Adapter for SecretAdapter {
    /// One secret at a time: a clipboard holds one value (§4.4).
    fn actions(&self, subject: &[Item]) -> Vec<Action> {
        match subject {
            [item] if secret_name(item).is_some() => SECRET_ACTIONS
                .iter()
                .map(|(id, label, glyph)| action(id, label, glyph))
                .collect(),
            [item] if is_store(item) => vec![action(MANAGE_ACTION, "Manage", "\u{f013}")],
            _ => Vec::new(),
        }
    }

    fn invoke(
        &self,
        action_id: &ActionId,
        subject: &[Item],
        _argument: Option<manifold_vocab::Argument<'_>>,
    ) -> Vec<InvocationRequest> {
        let is = |id: &str| action_id == &ActionId::from_str(id);
        let [item] = subject else {
            return Vec::new();
        };
        let request = |kind: &str, payload: Box<dyn std::any::Any + Send + Sync>| {
            vec![InvocationRequest {
                kind: RequestKind(kind.into()),
                payload,
            }]
        };
        if is(MANAGE_ACTION) && is_store(item) {
            return request("secret-manage", Box::new(ManageSecretsRequest));
        }
        let Some(entry) = secret_name(item).map(str::to_string) else {
            return Vec::new();
        };
        let copy = |field| {
            request(
                "secret-copy",
                Box::new(CopySecretRequest {
                    entry: entry.clone(),
                    field,
                }),
            )
        };
        if is(COPY_PASSWORD) {
            copy(SecretField::Password)
        } else if is("copy-username") {
            copy(SecretField::Username)
        } else if is("copy-code") {
            copy(SecretField::OneTimeCode)
        } else if is("copy-secret-url") {
            copy(SecretField::Url)
        } else if is("open-secret-url") {
            request("secret-open-url", Box::new(OpenSecretUrlRequest { entry }))
        } else if is("show-secret") {
            request("secret-show", Box::new(ShowSecretRequest { entry }))
        } else if is("edit-secret") {
            request("secret-edit", Box::new(EditSecretRequest { entry }))
        } else {
            Vec::new()
        }
    }

    fn default_for_kinds(&self) -> Vec<(String, ActionId)> {
        vec![
            ("Secret".to_string(), ActionId::from_str(COPY_PASSWORD)),
            ("SecretStore".to_string(), ActionId::from_str(MANAGE_ACTION)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offered_action_produces_a_request() {
        let item = Item {
            identity: manifold_vocab::ItemId::from_str("secret:web/a"),
            kind: "Secret".to_string(),
            facets: [Facet(SECRET_FACET.to_string())].into(),
            attributes: [(
                AttributeName::new(NAME_ATTRIBUTE),
                Attribute::Text("web/a".to_string()),
            )]
            .into(),
            provenance: "test".to_string(),
            presentation_hints: Default::default(),
        };
        let actions = SecretAdapter.actions(std::slice::from_ref(&item));
        assert_eq!(actions.len(), 7);
        for action in actions {
            let requests = SecretAdapter.invoke(&action.id, std::slice::from_ref(&item), None);
            assert_eq!(requests.len(), 1, "{}", action.label);
        }
    }
}
