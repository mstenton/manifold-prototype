//! Item Layers and relations: opening on a subject, and what is related to it (§9.4, §13).

use super::*;

impl Core {
    /// Reads the Subject off the top Layer (§2, §4.4): its `ItemId`s and
    /// the `Item`s they name, both from that same Layer's own result set
    /// (§9.1) — never re-searched. `None` when there is nothing to be a
    /// Subject of, which `activate_in_scope` and `show_actions` both treat
    /// as "nothing to do" rather than an error.
    pub(crate) fn item_subject_on_top(&self) -> Option<(Vec<ItemId>, Vec<Item>)> {
        let subject_ids: Vec<ItemId> = self
            .interaction
            .layers
            .top()
            .item_subject()
            .into_iter()
            .cloned()
            .collect();
        if subject_ids.is_empty() {
            return None;
        }

        let subject_items: Vec<Item> = self
            .interaction
            .layers
            .top()
            .shown_items()
            .iter()
            .filter(|item| subject_ids.contains(&item.identity))
            .cloned()
            .collect();
        if subject_items.is_empty() {
            return None;
        }

        Some((subject_ids, subject_items))
    }

    /// Pushes an action Layer for `subject_items` (§4.3, §9.1): the one
    /// place bids are collected and the Layer pushed, shared by
    /// `activate_in_scope`'s §4.4 fallback and `show_actions` so opening
    /// an action Layer has exactly one implementation regardless of which
    /// intent reached it.
    pub(crate) fn push_item_layer_for(&mut self, subject_ids: Vec<ItemId>, subject_items: &[Item]) {
        let offered = self.offered_actions_for(subject_items);
        let mut action_authors: BTreeMap<_, _> = offered
            .iter()
            .map(|(adapter, action)| (action.id.clone(), *adapter))
            .collect();
        let mut actions: Vec<_> = offered.into_iter().map(|(_, action)| action).collect();
        for card in self.borrow_actions(subject_items) {
            action_authors.insert(card.id.clone(), self.borrowed[&card.id].adapter);
            actions.push(card);
        }
        // Which Provider listed an Item only keys the relation cache. An Item
        // reached from another item Layer was listed by none, and every
        // Provider is asked about it either way (`relation_items`), so it
        // takes the first key and nothing else about it changes.
        let authors: Vec<_> = subject_items
            .iter()
            .map(|item| {
                let author = self.author_for_visible_item(item).map_or(0, |(a, _)| a);
                (author, item.clone())
            })
            .collect();
        let related = authors
            .iter()
            .flat_map(|(author, item)| self.related_items_for(*author, item))
            .collect();
        self.pending_picture = None;
        let picture = match subject_items {
            [item] => self.picture_for(item),
            _ => None,
        };
        if let Some((depth, _)) = &mut self.pending_picture {
            // This Layer is about to be pushed on top of the current ones.
            *depth = self.interaction.layers.depth() + 1;
        }
        // One subject has facts to say; several have only a count (§13.1).
        let details = match subject_items {
            [item] => self.details_for(item, authors.first().map(|(author, _)| *author)),
            _ => Vec::new(),
        };
        // Whether the subject is its glyph (§9.4): asked of every Provider, as
        // `details` is, since it is what the Item is that decides.
        let lead = match subject_items {
            [item] => self
                .providers
                .iter()
                .find_map(|provider| provider.presents()?.panel_lead(item)),
            _ => None,
        };
        let window = match subject_items {
            [item] => self
                .providers
                .iter()
                .find_map(|provider| provider.presents()?.window_view(item)),
            _ => None,
        };
        let arrangement = match subject_items {
            [item] => {
                let source = SourceRouter {
                    integrators: Arc::clone(&self.integrators),
                };
                self.providers
                    .iter()
                    .find_map(|provider| provider.presents()?.window_arrangement(item, &source))
            }
            _ => None,
        };
        let authored = match subject_items {
            [item] => self
                .providers
                .iter()
                .find_map(|provider| provider.presents()?.item_panel(item)),
            _ => None,
        };
        self.interaction.layers.push_item_layer_with_relations(
            subject_ids,
            actions,
            action_authors,
            related,
            authored.unwrap_or_else(|| {
                action_panel(subject_items, details, picture, lead, window, arrangement)
            }),
            item_token(subject_items),
        );
    }

    /// What every Provider says of `item`, joined (§13.1). Contributions are
    /// independent and Core does not read them; the one that listed the Item
    /// goes first, since it is what the Item most is, and the rest follow in
    /// the order the Providers were given.
    pub(crate) fn details_for(&self, item: &Item, listed_by: Option<usize>) -> Vec<Detail> {
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        let first = listed_by.filter(|author| *author < self.providers.len());
        first
            .into_iter()
            .chain((0..self.providers.len()).filter(|index| Some(*index) != first))
            .flat_map(|index| {
                self.providers[index]
                    .presents()
                    .map_or_else(Vec::new, |presents| presents.details(item, &source))
            })
            .collect()
    }

    /// The subject's picture, asked of every Provider once per Item while Core
    /// lives. A found picture is kept, and so is a definite "none", so a song
    /// without art does not cost a request every time its Layer opens. A
    /// source that could not answer is not remembered.
    pub(crate) fn picture_for(&mut self, item: &Item) -> Option<std::path::PathBuf> {
        if let Some(known) = self.picture_cache.get(&item.identity) {
            return known.clone();
        }
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        let mut answered = true;
        let mut found = None;
        for provider in &self.providers {
            match provider
                .presents()
                .map_or(Ok(None), |presents| presents.picture(item, &source))
            {
                Ok(Some(path)) => {
                    found = Some(path);
                    break;
                }
                Ok(None) => {}
                Err(_) => answered = false,
            }
        }
        if found.is_some() || answered {
            self.picture_cache
                .insert(item.identity.clone(), found.clone());
        } else {
            // Not remembered as "none": it may still arrive. The caller
            // knows the Layer's depth, so it records what is outstanding.
            self.pending_picture = Some((0, item.clone()));
        }
        found
    }

    pub(crate) fn author_for_visible_item(&self, item: &Item) -> Option<(usize, &Item)> {
        self.interaction
            .layers
            .top()
            .items()
            .iter()
            .zip(self.interaction.layers.top().item_authors())
            .find(|(candidate, _)| candidate.identity == item.identity)
            .map(|(item, author)| (*author, item))
    }

    pub(crate) fn evict_relations_for(&mut self, subject: &[Item]) {
        let gone: BTreeSet<_> = subject.iter().map(|item| &item.identity).collect();
        self.relation_cache
            .retain(|key, _| !gone.contains(&key.item));
    }

    /// The item Layer's cards in the two groups they come in: what can be done
    /// to the subject, and what is related to it (§13.3). Headings say what a
    /// group is, so the panel can name the subject alone.
    pub(crate) fn item_layer_sections(&self) -> Vec<PresentedSection> {
        let (actions, related): (Vec<_>, Vec<_>) = self
            .presented_cards
            .iter()
            .cloned()
            .partition(|card| matches!(card.key, CardKey::Action(_)));
        // Each relation is a section under its own label: "Skin tones" and
        // "Similar" are different things to a person, and one heading over
        // both reads as a list. The cards are already in the order the cursor
        // walks, which groups them by relation, so each group is a run.
        let relations = self.interaction.layers.top().relations();
        let mut groups: Vec<(String, Vec<PresentedCard>)> = Vec::new();
        for card in related {
            let label = match (&card.key, relations) {
                (CardKey::Item(id), Some(relations)) => relations
                    .label(relations.of_item(id))
                    .unwrap_or("Related")
                    .to_string(),
                _ => "Related".to_string(),
            };
            match groups.last_mut() {
                Some((last, cards)) if *last == label => cards.push(card),
                _ => groups.push((label, vec![card])),
            }
        }
        [("Actions".to_string(), actions)]
            .into_iter()
            .chain(groups)
            .filter(|(_, cards)| !cards.is_empty())
            .map(|(heading, cards)| PresentedSection {
                heading: Some(heading),
                cards,
                unavailable: None,
            })
            .collect()
    }

    /// Resolves only the lazy names a visible card needs. `Nothing` is a
    /// terminal cache entry, so a non-image does not reopen on every redraw.
    pub(crate) fn attributes_for_presented_item(
        &mut self,
        author: usize,
        item: &Item,
    ) -> BTreeMap<AttributeName, Attribute> {
        let mut attributes = item.attributes.clone();
        let names: Vec<_> = self.registry.lazy_attribute_names().cloned().collect();
        let unresolved: Vec<_> = names
            .iter()
            .filter(|name| {
                !self.attribute_cache.contains_key(&AttributeCacheKey {
                    author,
                    item: item.identity.clone(),
                    name: (*name).clone(),
                })
            })
            .cloned()
            .collect();
        if !unresolved.is_empty() {
            let source = SourceRouter {
                integrators: Arc::clone(&self.integrators),
            };
            let resolved = self.providers[author].resolve_attributes(item, &unresolved, &source);
            for name in unresolved {
                let value = resolved.get(&name).cloned();
                self.attribute_cache.insert(
                    AttributeCacheKey {
                        author,
                        item: item.identity.clone(),
                        name,
                    },
                    value.map_or(AttributeResolution::Nothing, AttributeResolution::Value),
                );
            }
        }
        for name in names {
            let key = AttributeCacheKey {
                author,
                item: item.identity.clone(),
                name: name.clone(),
            };
            match self
                .attribute_cache
                .entry(key)
                .or_insert(AttributeResolution::Unresolved)
            {
                AttributeResolution::Value(value) => {
                    attributes.insert(name, value.clone());
                }
                AttributeResolution::Unresolved | AttributeResolution::Nothing => {}
            }
        }
        attributes
    }

    pub(crate) fn item_card_spec(
        &mut self,
        author: usize,
        item: &Item,
        markers: Vec<String>,
    ) -> CardSpec {
        let hints = if self
            .visibility
            .cards
            .contains(&CardKey::Item(item.identity.clone()))
        {
            let attributes = self.attributes_for_presented_item(author, item);
            self.providers[author].presents().map_or_else(
                || item.presentation_hints.clone(),
                |presents| presents.presentation_hints(item, &attributes),
            )
        } else {
            item.presentation_hints.clone()
        };
        card_spec_from_hints(&hints, markers)
    }

    /// Names the domain that answered, where a listing mixes several and a
    /// card would not otherwise say.
    pub(crate) fn domain_tag(&self, author: usize, mixed: bool) -> Vec<String> {
        self.scope_modifiers
            .iter()
            .find(|(scope, _)| mixed && *scope == author)
            .map(|(_, modifier)| modifier.label[1..].to_string())
            .into_iter()
            .collect()
    }

    /// What is related to `item`, each under the label of the relation that
    /// reached it (§13.3), grouped as the relations were offered.
    pub(crate) fn related_items_for(&mut self, author: usize, item: &Item) -> Vec<(String, Item)> {
        self.relation_items(author, item)
            .into_iter()
            .flat_map(|(offer, items)| {
                items
                    .into_iter()
                    .map(move |item| (offer.label.clone(), item))
            })
            .collect()
    }

    pub(crate) fn relation_items(
        &mut self,
        author: usize,
        item: &Item,
    ) -> Vec<(RelationOffer, Vec<Item>)> {
        let mut offers = Vec::new();
        for (offering, provider) in self.providers.iter().enumerate() {
            for offer in provider.relations(item) {
                if self.registry.lookup_relation_name(&offer.name).is_ok() {
                    offers.push((offering, offer));
                }
            }
        }
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        offers
            .into_iter()
            .filter_map(|(offering, offer)| {
                if offer.volatile {
                    let items =
                        self.providers[offering].resolve_relation(item, &offer.name, &source)?;
                    return (!items.is_empty()).then_some((offer, items));
                }
                let key = RelationCacheKey {
                    author,
                    item: item.identity.clone(),
                    relation: offer.name.clone(),
                    offering,
                };
                let state = self
                    .relation_cache
                    .entry(key)
                    .or_insert(RelationResolution::Unresolved);
                if matches!(state, RelationResolution::Unresolved) {
                    *state = self.providers[offering]
                        .resolve_relation(item, &offer.name, &source)
                        .filter(|items| !items.is_empty())
                        .map_or(RelationResolution::Nothing, RelationResolution::Items);
                }
                match state {
                    RelationResolution::Items(items) => Some((offer, items.clone())),
                    RelationResolution::Unresolved | RelationResolution::Nothing => None,
                }
            })
            .collect()
    }
}
