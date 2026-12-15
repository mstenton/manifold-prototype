//! Search: asking every Provider, joining what they return, and the offers a search ends with (§7, §8, §13.3).

use super::*;

impl Core {
    fn global_offer_text(&self) -> Option<&str> {
        let layers = &self.interaction.layers;
        let query = layers.top().tail().buffer().trim();
        if layers.depth() > 1
            || self.providers.len() < 2
            || self.rooted.is_some()
            || query.is_empty()
            || !matches!(layers.top().kind(), LayerKind::Scope { .. })
            || layers.top().pending_argument().is_some()
            || self.suggestions().is_some()
            || self.sigil_controls().is_some()
        {
            return None;
        }
        Some(query)
    }

    /// Local query offers are ordinary items and resolve actions as such (§4.3).
    pub(crate) fn query_offers(&self) -> Vec<(usize, Item)> {
        let Some(query) = self.global_offer_text() else {
            return Vec::new();
        };
        self.providers
            .iter()
            .enumerate()
            .filter_map(|(author, provider)| {
                Some((author, provider.arranges()?.query_offer(query)?))
            })
            .collect()
    }

    /// The offers a global search ends with, each with the scope Modifier it
    /// commits. Core authors these cards (§12).
    pub(crate) fn fallback_cards(&self) -> Vec<(Modifier, Modifier)> {
        if self.fallbacks.is_empty() {
            return Vec::new();
        }
        let Some(query) = self.global_offer_text() else {
            return Vec::new();
        };
        self.fallbacks
            .iter()
            .filter_map(|(scope, label, glyph)| {
                let card = Modifier::new(
                    ModifierId::from_str(&format!("core:fallback:{scope}")),
                    &format!("{label} for {query}"),
                    glyph,
                );
                Some((card, self.scope_modifier(scope)?))
            })
            .collect()
    }

    pub(crate) fn fallback_keys(&self) -> Vec<CardKey> {
        self.fallback_cards()
            .into_iter()
            .map(|(card, _)| CardKey::Modifier(card.id))
            .collect()
    }

    /// Carries the typed text into the scope of the offer under the Cursor, as
    /// typing that scope's name and the text would (§12.3).
    pub(crate) fn commit_fallback(&mut self) -> bool {
        let Some(CardKey::Modifier(id)) = self.interaction.layers.top().cursor().current() else {
            return false;
        };
        let Some((_, scope)) = self
            .fallback_cards()
            .into_iter()
            .find(|(card, _)| card.id == *id)
        else {
            return false;
        };
        let query = self
            .interaction
            .layers
            .top()
            .tail()
            .buffer()
            .trim()
            .to_string();
        self.commit_modifier(scope);
        self.interaction
            .layers
            .top_mut()
            .tail_mut()
            .set_buffer(&query);
        true
    }

    /// Asks whoever authors a scope Layer for what it declares about it
    /// (§9.4, §9.5): inside a container, the Provider that answers for it; at
    /// the root, the sole author, and nobody where several contribute.
    pub(crate) fn ask_author<T>(
        &self,
        container: Option<&Item>,
        ask: impl Fn(&dyn Provider, Option<&Item>) -> Option<T>,
    ) -> Option<T> {
        match container {
            Some(container) => self
                .providers
                .iter()
                .find_map(|provider| ask(provider.as_ref(), Some(container))),
            None => {
                let scope_authors =
                    self.scope_authors(&self.interaction.layers.committed_modifiers());
                let mut authors = (0..self.providers.len()).filter(|author| {
                    Self::scope_allows(&self.addressed_only, *author, &scope_authors)
                });
                match (authors.next(), authors.next()) {
                    (Some(only), None) => ask(self.providers[only].as_ref(), None),
                    _ => None,
                }
            }
        }
    }

    /// The most standing Items shown (§16: the bar is a line of status, not a
    /// dashboard).
    const MAX_STANDING: usize = 2;

    pub(crate) fn domain_addressed(&self, author: usize, scope_authors: &[usize]) -> bool {
        self.providers.len() == 1
            || scope_authors.contains(&author)
            || matches!(self.interaction.layers.top().pending_argument(),
            Some(PendingArgument { requirement: ArgumentRequirement::Selection{facets}, .. })
            if !facets.is_empty() && {
                // A typed picker explicitly requests items from providers
                // declaring its facets, even in a global session (§11.3).
                let registered = self.providers[author].registrations().facets;
                facets.iter().all(|facet| registered.iter().any(|(own,_)| own==facet))
            })
    }

    pub(crate) fn search_all(
        &mut self,
        query: &str,
        modifiers: &[ModifierId],
        scope_authors: &[usize],
    ) -> Vec<Found> {
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        self.search_unavailable.clear();
        if !query.is_empty() {
            self.remind_providers();
        }
        let typed = query.trim().to_lowercase();
        let (conditions, _) = self.conditions_for(modifiers);
        let mut searched_unavailable = BTreeMap::new();
        let mut awaited: BTreeMap<usize, String> = BTreeMap::new();
        let mut items: Vec<_> = self
            .providers
            .iter()
            .enumerate()
            .filter(|(author, _)| Self::scope_allows(&self.addressed_only, *author, scope_authors))
            .filter_map(|(author, provider)| {
                Some((author, provider, self.modifiers_for(author, modifiers)?))
            })
            .flat_map(|(author, provider, own)| {
                let mut result = provider.search_scoped(
                    query,
                    &own,
                    &conditions,
                    &source,
                    self.search_budget,
                    self.domain_addressed(author, scope_authors),
                );
                result.items = self.within_conditions(result.items, &conditions);
                // A Provider whose answer is still on its way says so, unless
                // its search has already failed: that is not also waiting.
                if result.reason.is_none()
                    && let Some(waiting) = provider.awaiting(query, &source)
                {
                    awaited.insert(author, waiting);
                }
                if let Some(reason) = result.reason {
                    let section = provider.arranges().and_then(|a| a.search_failure_section());
                    searched_unavailable.insert(author, (section, reason));
                }
                result
                    .items
                    .into_iter()
                    .map(|item| {
                        let used = self.used(author, &item, &typed);
                        Found {
                            author,
                            base: provider.weight(&item, query, used),
                            sources: provider.sources(&item),
                            item,
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        self.search_unavailable = searched_unavailable;
        self.interaction.layers.top_mut().awaiting = awaited;
        // Stable sorting keeps a Provider's deterministic fallback intact when
        // weights tie, while Core remains the owner of the final sequence.
        let refining = !typed.is_empty();
        items.sort_by_key(|found| std::cmp::Reverse(found.weight(refining)));
        // An order the request asked for outranks relevance, and the stable
        // sort leaves relevance as the tie-break.
        if let Some(order) = conditions.order() {
            items.sort_by(|a, b| order.compare(&a.item, &b.item));
        }
        items.truncate(self.search_budget);
        // What is standing leads, when a Provider that lists it is asked: it is
        // what is happening now. Each Provider answers for itself, so the Item
        // is attributed to it and what can be done to it is what any of its
        // Items offers.
        if (0..self.providers.len()).any(|author| {
            self.lists_standing[author]
                && Self::scope_allows(&self.addressed_only, author, scope_authors)
        }) && query.is_empty()
        {
            let standing: Vec<Found> = self
                .providers
                .iter()
                .enumerate()
                .flat_map(|(author, provider)| {
                    provider
                        .presents()
                        .map_or_else(Vec::new, |presents| presents.standing(&source))
                        .into_iter()
                        .take(Self::MAX_STANDING)
                        .map(move |item| Found {
                            author,
                            base: 0,
                            sources: 1,
                            item,
                        })
                })
                .take(Self::MAX_STANDING)
                .collect();
            items.splice(0..0, standing);
        }
        items
    }

    /// `busy` from `awaiting`: the names of what is still coming, once each.
    pub(crate) fn refresh_busy(&mut self) {
        let mut names: Vec<&str> = Vec::new();
        for name in self.interaction.layers.top().awaiting.values() {
            if !names.contains(&name.as_str()) {
                names.push(name);
            }
        }
        self.busy = (!names.is_empty()).then(|| format!("searching {}…", names.join(", ")));
    }

    /// Removes what the request's conditions show to be out, from whatever a
    /// Provider returned (§4.2). A Provider that pruned while it searched has
    /// nothing removed here; one that ignored them is still held to them. What
    /// cannot be read without forcing a lazy attribute is kept.
    pub(crate) fn within_conditions(&self, items: Vec<Item>, conditions: &Conditions) -> Vec<Item> {
        if conditions.is_empty() {
            return items;
        }
        let lazy: BTreeSet<&AttributeName> = self.registry.lazy_attribute_names().collect();
        items
            .into_iter()
            .filter(|item| !conditions.refutes(item, |attribute| lazy.contains(attribute)))
            .collect()
    }

    /// One card per thing: where exactly one result recognises a key, the raw
    /// sightings of that key fold into it. The card takes the best weight any
    /// of them had, and more for being found in more than one place (§10.6),
    /// which Core can count without knowing what the thing is. Two
    /// recognitions are left alone rather than guessed between.
    pub(crate) fn join_sightings(
        &mut self,
        found: Vec<Found>,
        refining: bool,
    ) -> Vec<(usize, Item)> {
        self.folded.clear();
        let seen: Vec<Option<Sighting>> = found
            .iter()
            .map(|found| self.providers[found.author].sighting(&found.item))
            .collect();
        let mut recognised = BTreeMap::<&IdentityKey, Vec<usize>>::new();
        for (index, sighting) in seen.iter().enumerate() {
            if let Some(Sighting::Recognised(key)) = sighting {
                recognised.entry(key).or_default().push(index);
            }
        }
        // Where each result goes: itself, or into the card that leads it.
        let leads: Vec<Option<usize>> = seen
            .iter()
            .map(|sighting| match sighting {
                Some(Sighting::Raw(key)) => match recognised.get(key)?.as_slice() {
                    [leader] => Some(*leader),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let mut shown = Vec::new();
        for (index, own) in found.iter().enumerate() {
            if let Some(leader) = leads[index] {
                self.folded
                    .entry(found[leader].item.identity.clone())
                    .or_default()
                    .push(own.item.clone());
                continue;
            }
            let mut joined = Found {
                base: own.base,
                sources: own.sources,
                ..own.clone()
            };
            for (other, lead) in leads.iter().enumerate() {
                if *lead == Some(index) {
                    joined.base = joined.base.max(found[other].base);
                    joined.sources += found[other].sources;
                }
            }
            shown.push((index, joined));
        }
        // Stable on where each began, as the Provider's order is the tie-break.
        shown.sort_by_key(|(index, joined)| (std::cmp::Reverse(joined.weight(refining)), *index));
        shown
            .into_iter()
            .map(
                |(
                    _,
                    Found {
                        author, mut item, ..
                    },
                )| {
                    // What a folded sighting matched on is why the card is here,
                    // so the card says so (§10.2).
                    let matched = AttributeName::new("matched-text");
                    if let Some(Attribute::Text(line)) = self
                        .folded
                        .get(&item.identity)
                        .and_then(|folded| folded.iter().find_map(|s| s.attributes.get(&matched)))
                    {
                        item.presentation_hints.supporting.insert(0, line.clone());
                    }
                    (author, item)
                },
            )
            .collect()
    }

    /// Lists `container`'s children (§8.2), routed by asking every
    /// Provider in turn and taking the first `Some` — the same shape as
    /// `search_all`'s fan-out, except a container query has exactly one
    /// right answer rather than a set to concatenate, because
    /// `container.provenance` names the one Provider that could possibly
    /// recognise it (§4.2). `Provider::children`'s own doc comment is
    /// where that recognition actually happens; Core does not duplicate
    /// it here, and does not construct or interpret `container` itself.
    ///
    /// `None` means no Provider claimed the container. An answer may be empty
    /// or carry a reason, which the presentation places in the owning section.
    pub(crate) fn children_of(
        &self,
        container: &Item,
        query: &str,
        modifiers: &[ModifierId],
    ) -> Option<(usize, manifold_provider::SearchResult)> {
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        let (conditions, _) = self.conditions_for(modifiers);
        let (author, result) =
            self.providers
                .iter()
                .enumerate()
                .find_map(|(author, provider)| {
                    let own = self.modifiers_for(author, modifiers)?;
                    // Typing looks beneath the container, not only at its
                    // direct children, where the Provider can.
                    provider
                        .search_within_under(
                            container,
                            query,
                            &own,
                            &conditions,
                            &source,
                            RESULT_BUDGET,
                        )
                        .or_else(|| {
                            provider.children_under(
                                container,
                                query,
                                &own,
                                &conditions,
                                RESULT_BUDGET,
                            )
                        })
                        .map(|result| (author, result))
                })?;
        let typed = query.trim().to_lowercase();
        let mut weighed: Vec<(i64, Item)> = self
            .within_conditions(result.items, &conditions)
            .into_iter()
            .take(RESULT_BUDGET)
            .map(|item| {
                // A listing keeps its own order. Typing asks for the best
                // match, which is worth ranking like any other (§10.6).
                let weight = match typed.is_empty() {
                    true => 0,
                    false => {
                        let used = self.used(author, &item, &typed);
                        self.providers[author].weight(&item, query, used)
                    }
                };
                (weight, item)
            })
            .collect();
        weighed.sort_by_key(|(weight, _)| std::cmp::Reverse(*weight));
        if let Some(order) = conditions.order() {
            weighed.sort_by(|(_, a), (_, b)| order.compare(a, b));
        }
        Some((
            author,
            manifold_provider::SearchResult {
                items: weighed.into_iter().map(|(_, item)| item).collect(),
                reason: result.reason,
            },
        ))
    }
}
