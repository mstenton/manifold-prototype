//! The passwords domain (§4): which secrets are stored, by name. Their
//! contents never reach this Provider.

use std::sync::{Arc, OnceLock};

use manifold_protocols::{SecretListRequest, SecretStore};
use manifold_provider::{
    Presents, Provider, SearchResult, SigilCandidate, SourceAccess, age,
    score::{Score, Used},
};
use manifold_vocab::{
    Attribute, AttributeName, AttributeShape, Conditions, Detail, Facet, FacetContract, Item,
    ItemId, Meaning, Modifier, ModifierId, PresentationHints, Registrations, RequestKind,
    ScopeName, SourceRequest, Unavailable,
};

const PROVENANCE: &str = "pass";
const SECRET_FACET: &str = "secret";
const STORE_FACET: &str = "secret-store";
const NAME_ATTRIBUTE: &str = "secret-name";
/// The store's top-level folder, which each `#folder` Modifier is declared over
/// (§10.1).
const FOLDER_ATTRIBUTE: &str = "secret-folder";
const ADD_LABEL: &str = "New password";

#[derive(Default)]
pub struct PassProvider {
    /// Kept because naming a folder to filter by needs the listing, and a
    /// request for Modifier names carries no route to it.
    source: OnceLock<Arc<dyn SourceAccess>>,
}

fn store(source: &dyn SourceAccess) -> Result<SecretStore, Unavailable> {
    source
        .source(&SourceRequest {
            kind: RequestKind("secret-list".into()),
            payload: Box::new(SecretListRequest),
        })?
        .payload
        .downcast::<SecretStore>()
        .map(|store| *store)
        .map_err(|_| Unavailable::Failed)
}

/// What a secret is called: the second part of its name, since the first is
/// the kind of thing (`web`, `accounts`) and a third, where there is one, is
/// the login within it. `web/chatgpt/marcus` is `chatgpt`; `accounts/apple`,
/// with nothing after it, is `apple`; a lone `wifi` is itself.
fn title(name: &str) -> &str {
    let mut parts = name.split('/');
    let first = parts.next().unwrap_or(name);
    parts.next().unwrap_or(first)
}

/// A secret as a card says it: that title, with the rest of its path and when
/// it last changed beneath. `web/chatgpt/marcus` is `chatgpt`, in
/// `web › marcus`.
fn secret(name: &str, written: Option<i64>, now: std::time::SystemTime) -> Item {
    let name_title = title(name);
    let mut found = item(name, "Secret", SECRET_FACET, "\u{f084}", name_title);
    if let Some((folder, _)) = name.split_once('/') {
        found.attributes.insert(
            AttributeName::new(FOLDER_ATTRIBUTE),
            Attribute::Text(folder.to_string()),
        );
    }
    let mut line = Vec::new();
    let mut rest: Vec<&str> = name.split('/').collect();
    if rest.len() > 1 {
        rest.remove(1);
        line.push(rest.join(" \u{203a} "));
    }
    if let Some(changed) = written.and_then(|seconds| age(seconds, now)) {
        line.push(format!("changed {changed}"));
    }
    if !line.is_empty() {
        found.presentation_hints.supporting = vec![line.join(" \u{b7} ")];
    }
    found
}

fn item(name: &str, kind: &str, facet: &str, glyph: &str, primary: &str) -> Item {
    Item {
        identity: ItemId::from_str(&format!("{kind}:{name}")),
        kind: kind.to_string(),
        facets: [Facet(facet.to_string())].into(),
        attributes: [(
            AttributeName::new(NAME_ATTRIBUTE),
            Attribute::Text(name.to_string()),
        )]
        .into(),
        provenance: PROVENANCE.to_string(),
        presentation_hints: PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: glyph.to_string(),
            primary: primary.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        },
    }
}

fn folder_modifier(folder: &str) -> ModifierId {
    ModifierId::from_str(&format!("{PROVENANCE}:{folder}"))
}

/// The top-level folders, the store's own categories.
fn folders(store: &SecretStore) -> Vec<&str> {
    let mut folders: Vec<&str> = store
        .entries
        .iter()
        .filter_map(|entry| entry.split_once('/').map(|(folder, _)| folder))
        .collect();
    folders.dedup();
    folders
}

/// Best when the last part of the name starts with what was typed first.
fn rank(entry: &str, words: &[&str]) -> u8 {
    let Some(first) = words.first() else { return 0 };
    if entry.split('/').any(|part| part.starts_with(first)) {
        1
    } else {
        0
    }
}

impl Provider for PassProvider {
    fn ranks(&self) -> Option<&dyn manifold_provider::Ranks> {
        Some(self)
    }

    fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
        Some(self)
    }

    fn presents(&self) -> Option<&dyn manifold_provider::Presents> {
        Some(self)
    }

    fn initialize(&self, source: Arc<dyn SourceAccess>) {
        let _ = self.source.set(source);
    }

    fn registrations(&self) -> Registrations {
        Registrations {
            facets: vec![
                (Facet(SECRET_FACET.to_string()), FacetContract::None),
                (Facet(STORE_FACET.to_string()), FacetContract::None),
            ],
            attribute_names: vec![
                (AttributeName::new(NAME_ATTRIBUTE), AttributeShape::Text),
                (AttributeName::new(FOLDER_ATTRIBUTE), AttributeShape::Text),
            ],
            scope: Some(ScopeName(PROVENANCE.to_string())),
            scope_card: Some(manifold_vocab::ScopeCard::new("\u{f084}", "Passwords")),
            // Account names are private too (§8.5).
            addressed_only: true,
            ..Registrations::default()
        }
    }

    fn search(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
    ) -> SearchResult {
        self.search_limited(query, modifiers, source, usize::MAX)
    }

    fn search_limited(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        source: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        self.search_under(query, modifiers, &Conditions::default(), source, limit)
    }

    /// A folder is declared, so Core composes `#web #work` as either and this
    /// prunes by it before the limit is applied.
    fn search_under(
        &self,
        query: &str,
        modifiers: &[ModifierId],
        conditions: &Conditions,
        source: &dyn SourceAccess,
        limit: usize,
    ) -> SearchResult {
        // Anything still forwarded is another Provider's, and cannot be honoured.
        if !modifiers.is_empty() {
            return SearchResult::default();
        }
        let store = match store(source) {
            Ok(store) => store,
            Err(reason) => {
                return SearchResult {
                    items: Vec::new(),
                    reason: Some(reason),
                };
            }
        };
        let wanted = conditions.either(&AttributeName::new(FOLDER_ATTRIBUTE));
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut found: Vec<(u8, &String)> = store
            .entries
            .iter()
            .filter(|entry| {
                wanted.is_none_or(|wanted| {
                    entry
                        .split_once('/')
                        .is_some_and(|(folder, _)| wanted.contains(folder))
                })
            })
            .filter_map(|entry| {
                let lowered = entry.to_lowercase();
                words
                    .iter()
                    .all(|word| lowered.contains(word))
                    .then(|| (rank(&lowered, &words), entry))
            })
            .collect();
        found.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));

        let now = std::time::SystemTime::now();
        let adding = ADD_LABEL.to_lowercase();
        let add = (conditions.is_empty() && words.iter().all(|word| adding.contains(word)))
            .then(|| item("", "SecretStore", STORE_FACET, "\u{f067}", ADD_LABEL));
        SearchResult {
            items: found
                .into_iter()
                .map(|(_, entry)| secret(entry, store.modified.get(entry).copied(), now))
                // Adding keeps its place at the end of a full list.
                .take(limit.saturating_sub(usize::from(add.is_some())))
                .chain(add)
                .collect(),
            reason: None,
        }
    }
}

impl manifold_provider::Ranks for PassProvider {
    /// Which secrets are used, and when, is never written down (§10.6).
    fn usage_key(&self, _: &Item) -> Option<Vec<u8>> {
        None
    }
    /// The offer to add one ranks below every entry that matches.
    fn weight(&self, item: &Item, query: &str, used: Used) -> i64 {
        if item.kind != "Secret" {
            return 0;
        }
        // Ranked by the whole name, so a folder the user typed still counts.
        let whole = match item.attributes.get(&AttributeName::new(NAME_ATTRIBUTE)) {
            Some(Attribute::Text(name)) => name.as_str(),
            _ => item.presentation_hints.primary.as_str(),
        };
        Score::new(query).used(used).name(whole).kind(20).total()
    }
}

impl manifold_provider::Completes for PassProvider {
    fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
        let Some(Ok(store)) = self.source.get().map(|source| store(source.as_ref())) else {
            return Vec::new();
        };
        folders(&store)
            .into_iter()
            .filter(|folder| folder.starts_with(partial))
            .map(|folder| {
                SigilCandidate::Modifier(
                    Modifier::new(folder_modifier(folder), &format!("#{folder}"), "\u{f07b}")
                        .titled(&format!("folder:{folder}"))
                        .about(&format!("In {folder}"))
                        .meaning(Meaning::Is {
                            attribute: AttributeName::new(FOLDER_ATTRIBUTE),
                            word: folder.to_string(),
                        }),
                )
            })
            .collect()
    }
}

impl Presents for PassProvider {
    /// Where an entry sits in the store. Never anything it holds.
    fn details(&self, item: &Item, _source: &dyn SourceAccess) -> Vec<Detail> {
        if !item.facets.contains(&Facet(SECRET_FACET.to_string())) {
            return Vec::new();
        }
        let Some(Attribute::Text(name)) = item.attributes.get(&AttributeName::new(NAME_ATTRIBUTE))
        else {
            return Vec::new();
        };
        let (folder, entry) = name.rsplit_once('/').unwrap_or(("", name.as_str()));
        let mut said = vec![Detail {
            label: "Entry".to_string(),
            value: entry.to_string(),
        }];
        if !folder.is_empty() {
            said.push(Detail {
                label: "Folder".to_string(),
                value: folder.to_string(),
            });
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::SourceResponse;

    struct Store;

    impl SourceAccess for Store {
        fn source(&self, _: &SourceRequest) -> Result<SourceResponse, Unavailable> {
            Ok(SourceResponse {
                payload: Box::new(SecretStore {
                    entries: ["web/example.org/ann", "web/shop.net", "work/vpn"]
                        .map(String::from)
                        .into(),
                    ..Default::default()
                }),
            })
        }
    }

    fn primaries_in(query: &str, folders: &[&str], limit: usize) -> Vec<String> {
        let (conditions, _) = Conditions::compose(
            folders.iter().map(|folder| manifold_vocab::Predicate::Is {
                attribute: AttributeName::new(FOLDER_ATTRIBUTE),
                word: (*folder).to_string(),
            }),
            None,
        );
        PassProvider::default()
            .search_under(query, &[], &conditions, &Store, limit)
            .items
            .into_iter()
            .map(|item| item.presentation_hints.primary)
            .collect()
    }

    fn primaries(query: &str, modifiers: &[ModifierId], limit: usize) -> Vec<String> {
        PassProvider::default()
            .search_limited(query, modifiers, &Store, limit)
            .items
            .into_iter()
            .map(|item| item.presentation_hints.primary)
            .collect()
    }

    #[test]
    fn a_secret_is_named_by_its_last_part_with_its_place_beneath() {
        let now = std::time::UNIX_EPOCH + std::time::Duration::from_secs(10_000_000);
        let found = secret("web/example.org/ann", Some(10_000_000 - 3 * 86_400), now);
        assert_eq!(found.presentation_hints.primary, "example.org");
        assert_eq!(
            found.presentation_hints.supporting,
            ["web \u{203a} ann \u{b7} changed 3 days ago"]
        );
        // Two parts: the second is the title and nothing is left but the kind.
        let two = secret("accounts/apple", None, now);
        assert_eq!(two.presentation_hints.primary, "apple");
        assert_eq!(two.presentation_hints.supporting, ["accounts"]);
        let top = secret("wifi", None, now);
        assert_eq!(top.presentation_hints.primary, "wifi");
        assert!(top.presentation_hints.supporting.is_empty());
    }

    #[test]
    fn words_and_folders_narrow_and_adding_stays_last() {
        assert_eq!(primaries("ex ann", &[], 10), ["example.org"]);
        assert_eq!(primaries_in("", &["work"], 10), ["vpn"]);
        assert_eq!(
            primaries_in("", &["web", "work"], 10).len(),
            3,
            "two folders named is either, and adding is not offered under a request"
        );
        assert_eq!(primaries("", &[], 2), ["example.org", ADD_LABEL]);
        assert!(primaries("", &[ModifierId::from_str("files:lua")], 10).is_empty());
    }

    #[test]
    fn an_entry_states_where_it_sits_and_never_what_it_holds() {
        let secret = item("mail/work/imap", "Secret", "secret", "g", "imap");
        let said: Vec<(String, String)> = PassProvider::default()
            .details(&secret, &manifold_provider::NoSource)
            .into_iter()
            .map(|d| (d.label, d.value))
            .collect();
        assert_eq!(
            said,
            [
                ("Entry".to_string(), "imap".to_string()),
                ("Folder".to_string(), "mail/work".to_string())
            ]
        );
    }
}
