//! Rendering: from Core's state to the Presentation a Frontend draws (§9, §10).

use super::*;

impl Core {
    /// Runs as much of §7's pipeline as this slice implements and returns
    /// the resulting frame for the loop owner to present (§4, §9.1).
    ///
    /// content arrives — every Provider is asked to search, and each
    /// decides for itself which of its own items match the query (§10.6:
    /// "A Provider supplies weight. Match quality is its own business")
    /// — then render (the resulting CardSpecs are handed to the
    /// Frontend). Core does not match and does not rank; it only converts
    /// what Providers already decided to return into the frame its caller
    /// presents.
    /// A search only happens when the top Scope layer's own result set
    /// was not already searched for the current buffer (§7.1, and
    /// `Layer::needs_search`) — moving the cursor, toggling a selection,
    /// or popping back to a Scope layer whose buffer has not changed all
    /// redraw from what that Layer already holds. Live listings refresh on
    /// invalidation or when uncovered, preserving their cursor (§7.1).
    ///
    /// Capability bidding — §7's remaining stage — does not happen here:
    /// no Adapter is asked to bid except at `Activate`.
    ///
    pub fn render(&mut self) -> Presentation<'_> {
        self.run_due_live_reruns();
        let timings = self.render_for_query_change(self.query_changed);
        self.query_changed = false;
        self.refresh_pending_completion();
        self.presentation(timings)
    }

    pub(crate) fn presentation(&mut self, timings: QueryTimings) -> Presentation<'_> {
        self.refresh_busy();
        self.presented_panel = self.context_panel();
        self.apply_bound_values();
        self.presented_sections = self.section_presentation();
        self.refresh_leases();
        self.presented_hints = self
            .shortcuts()
            .into_iter()
            .map(|(key, (_, action, _))| PresentedHint {
                key,
                label: action.label,
                glyph: action.glyph,
                unavailable: action.unavailable,
            })
            .collect();
        self.presented_tokens = self.interaction.layers.committed_tokens();
        let secret = self.secret_prompt();
        // The chips narrowed a search, and this is no longer one.
        if secret.is_some() {
            self.presented_tokens.clear();
        }
        self.presented_placeholder = self.placeholder();
        let tail_entry = self.interaction.layers.top().tail();
        // Masked here, so that no Frontend is ever handed a secret.
        let (tail, text_cursor) = if secret.is_some() {
            let masked = |text: &str| MASK.to_string().repeat(text.chars().count());
            let buffer = tail_entry.buffer();
            self.masked_tail = masked(buffer);
            (
                self.masked_tail.as_str(),
                masked(&buffer[..tail_entry.text_cursor()]).len(),
            )
        } else {
            (tail_entry.buffer(), tail_entry.text_cursor())
        };
        Presentation {
            entry: EntryView {
                tokens: &self.presented_tokens,
                pinned: self.pinned,
                tail,
                text_cursor,
                placeholder: self.presented_placeholder.as_deref(),
                busy: self.busy.as_deref(),
                ghost: tail_entry
                    .pending_completion()
                    .map(PendingCompletion::remainder),
            },
            panel: self.presented_panel.as_ref(),
            hints: &self.presented_hints,
            cards: &self.presented_cards,
            sections: &self.presented_sections,
            timings,
        }
    }

    /// What an empty tail is waiting for. Core words it from the Layer and
    /// from names roles already declared, so every Frontend says the same
    /// thing (§5.3).
    pub(crate) fn placeholder(&self) -> Option<String> {
        match self.interaction.layers.top().kind() {
            LayerKind::Scope {
                container, pending, ..
            } => match (pending, container) {
                (Some(pending), _) => Some(format!("Pick a target for {}", pending.action.label)),
                (None, Some(container)) => {
                    Some(format!("Filter {}", container.presentation_hints.primary))
                }
                (None, None) => self.domain_placeholder(),
            },
            LayerKind::Item { .. } => Some("Choose an action".to_string()),
            LayerKind::Confirmation { .. } => match self.secret_prompt() {
                Some(prompt) => Some(prompt.secret.to_string()),
                None => self.awaits_text().then(|| "Type, then Enter".to_string()),
            },
            LayerKind::Inspection { .. } => None,
        }
    }

    /// Names the domains an unbound Scope Layer is answering from.
    pub(crate) fn domain_placeholder(&self) -> Option<String> {
        let addressed = self.scope_authors(&self.interaction.layers.committed_modifiers());
        let domains: Vec<&str> = self
            .scope_modifiers
            .iter()
            .filter(|(author, _)| Self::scope_allows(&self.addressed_only, *author, &addressed))
            .map(|(_, modifier)| &modifier.label[1..])
            .collect();
        // Several domains answer at once, so the Entry says only what it does.
        // Which they are is for the user to find out by searching, and a hint
        // about how to narrow is a key hint, which the Entry does not carry.
        match domains[..] {
            [] => None,
            [only] => Some(format!("Search {only}")),
            _ => Some("Search".to_string()),
        }
    }

    /// Core preserves each Provider's section declaration order (§9.2). The
    /// provider list order is the stable fallback across Providers (§10.6).
    /// The implicit default section comes first and has no heading, so the
    /// all-default case remains flat.
    pub(crate) fn section_presentation(&self) -> Vec<PresentedSection> {
        if matches!(self.interaction.layers.top().kind(), LayerKind::Item { .. }) {
            return self.item_layer_sections();
        }
        if self.declared_sections.is_empty() {
            return Vec::new();
        }

        let mut sections: Vec<_> = self
            .declared_sections
            .iter()
            .map(|(_, section)| {
                (
                    section.id.clone(),
                    Some(section.heading.clone()),
                    Vec::new(),
                    self.search_unavailable
                        .values()
                        .find(|(id, _)| id.as_ref() == Some(&section.id))
                        .map(|(_, reason)| reason.clone()),
                )
            })
            .collect();
        let mut default = Vec::new();
        for index in self.ordered_card_indices() {
            let card = self.presented_cards[index].clone();
            match self
                .shown_section(index)
                .and_then(|id| sections.iter_mut().find(|section| &section.0 == id))
            {
                Some(section) => section.2.push(card),
                None => default.push(card),
            }
        }

        let mut presented = Vec::new();
        if !default.is_empty() {
            presented.push(PresentedSection {
                heading: None,
                cards: default,
                unavailable: self
                    .search_unavailable
                    .values()
                    .find(|(id, _)| id.is_none())
                    .map(|(_, reason)| reason.clone()),
            });
        }
        presented.extend(
            sections
                .into_iter()
                .filter(|(_, _, cards, unavailable)| !cards.is_empty() || unavailable.is_some())
                .map(|(_, heading, cards, unavailable)| PresentedSection {
                    heading,
                    cards,
                    unavailable,
                }),
        );
        presented
    }

    /// The section a card is shown under (§9.2). It belongs to its section
    /// either way, which is what keeps a live one updating during a search.
    pub(crate) fn shown_section(&self, index: usize) -> Option<&SectionId> {
        let id = self.presented_card_sections[index].as_ref()?;
        let holds = !self.searching
            || self
                .declared_sections
                .iter()
                .any(|(_, section)| section.id == *id && section.holds_in_search);
        holds.then_some(id)
    }

    /// Section assembly is also the Scope cursor's traversal order. Keeping
    /// the grouping here prevents rendered and addressable order drifting.
    pub(crate) fn ordered_card_indices(&self) -> Vec<usize> {
        let mut indices: Vec<_> = (0..self.presented_cards.len()).collect();
        indices.sort_by_key(|index| {
            // The only Modifiers among results are the closing offers.
            if matches!(self.presented_cards[*index].key, CardKey::Modifier(_)) {
                return usize::MAX;
            }
            self.shown_section(*index)
                .and_then(|id| {
                    self.declared_sections
                        .iter()
                        .position(|(_, section)| section.id == *id)
                })
                .map_or(0, |position| position + 1)
        });
        indices
    }

    pub(crate) fn context_panel(&self) -> Option<PresentedPanel> {
        let spec = match self.interaction.layers.top().kind() {
            LayerKind::Scope { container, .. } => self
                .ask_author(container.as_ref(), |provider, container| {
                    provider.presents()?.context_panel(container)
                }),
            LayerKind::Item { panel, .. } => Some(panel.clone()),
            LayerKind::Confirmation { prompt, .. } => Some(PanelSpec {
                heading: PanelValue {
                    value: prompt.clone(),
                    binding: None,
                },
                visual: None,
                fields: if self.secret_prompt().is_some() {
                    self.secret_fields()
                } else if self.awaits_text() {
                    Vec::new()
                } else {
                    vec![PanelField {
                        label: "Consequence".to_string(),
                        value: PanelValue {
                            value: "This cannot be undone.".to_string(),
                            binding: None,
                        },
                        progress: None,
                    }]
                },
            }),
            LayerKind::Inspection { .. } => None,
        }?;
        Some(PresentedPanel {
            spec,
            heading_pending: false,
            bound_unavailable: BTreeMap::new(),
        })
    }

    pub(crate) fn render_for_query_change(&mut self, query_changed: bool) -> QueryTimings {
        self.presented_card_sections.clear();
        self.declared_sections.clear();
        if self.sigil_controls().is_some()
            && !matches!(
                self.interaction.layers.top().kind(),
                LayerKind::Scope { .. }
            )
        {
            return self.render_sigil_controls(query_changed);
        }
        match self.interaction.layers.top().kind() {
            LayerKind::Scope { .. } => self.render_scope(query_changed),
            LayerKind::Item { .. } => self.render_item_layer(),
            LayerKind::Confirmation { .. } => self.render_confirmation(),
            LayerKind::Inspection { .. } => {
                // Inspection is not constructed in this slice (see
                // `layer`'s module doc comment), so nothing exercises this
                // arm yet.
                let now = Instant::now();
                QueryTimings {
                    providers_searched: now,
                    cardspecs_built: now,
                }
            }
        }
    }

    /// Renders a registered sigil's candidates on a Layer whose normal source
    /// is not a provider query. Scope Layers use the same card path in
    /// `render_scope`; keeping the source switch here makes the lexer apply to
    /// every Entry tail rather than accidentally making it scope-only.
    pub(crate) fn render_sigil_controls(&mut self, query_changed: bool) -> QueryTimings {
        let providers_searched = Instant::now();
        let controls = self
            .sigil_controls()
            .expect("render_sigil_controls is reached only for a registered sigil");
        if query_changed {
            self.interaction.layers.top_mut().cursor_mut().clear();
        }
        let keys: Vec<CardKey> = controls
            .iter()
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        let ineligible: Vec<CardKey> = controls
            .iter()
            .filter(|control| !control.default_cursor_eligible)
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        self.interaction
            .layers
            .top_mut()
            .cursor_mut()
            .establish(&keys, &ineligible);

        let top = self.interaction.layers.top();
        let cursor = top.cursor().current();
        let selection = top.selection();
        self.presented_cards = controls
            .iter()
            .map(|control| {
                let key = CardKey::Control(control.id.clone());
                PresentedCard {
                    key: key.clone(),
                    spec: control_card_spec(control),
                    cursor: cursor == Some(&key),
                    selected: selection.contains(&key),
                    unavailable: None,
                }
            })
            .collect();
        self.presented_card_sections = vec![None; self.presented_cards.len()];
        let cardspecs_built = Instant::now();

        QueryTimings {
            providers_searched,
            cardspecs_built,
        }
    }

    /// Replaces the Entry buffer wholesale and takes one render (§7.2,
    /// the non-interactive path): a script handing over a whole line does
    /// not have to send one `Insert` per character to get the same
    /// result a person typing it would (§12.3's grammar is text, so a
    /// complete line is the natural non-interactive shape).
    pub fn set_buffer(&mut self, text: &str) -> Presentation<'_> {
        self.query_changed |= self.interaction.layers.top().tail().buffer() != text;
        self.interaction
            .layers
            .top_mut()
            .tail_mut()
            .set_buffer(text);
        self.render()
    }

    pub(crate) fn render_scope(&mut self, query_changed: bool) -> QueryTimings {
        let buffer = self.interaction.layers.top().tail().buffer().to_string();
        let (query, mut modifiers) = self.modifier_request(&buffer);
        self.searching = !query.is_empty();
        modifiers.extend(self.interaction.layers.committed_modifiers());
        if let Some(candidates) = self.suggestions() {
            return self.render_modifier_candidates(candidates, query_changed);
        }
        let scope_authors = self.scope_authors(&modifiers);
        modifiers.retain(|modifier| !self.is_scope_modifier(modifier));
        let needs_search = self.interaction.layers.top().needs_search(&buffer);
        let mut live_authors = std::mem::take(&mut self.live_rerun_authors);
        // A listing uncovered by Back may have missed events while it was
        // underneath another Layer. Refresh the live authors in place (§7.1).
        if !needs_search
            && !self.live_result_sets.is_empty()
            && self.presented_tokens.len() > self.interaction.layers.committed_tokens().len()
        {
            live_authors.extend(self.live_result_sets.iter().filter_map(|(author, live)| {
                (live.section.is_none() && self.listing_includes(*author, &live.subscription))
                    .then_some(*author)
            }));
        }
        // The search itself only borrows `self.providers` (through
        // `search_all`/`children_of`) and `self.interaction.layers`
        // (through `top().container()`) — both shared borrows, so they
        // happen before the exclusive borrow of `self.interaction.layers`
        // below. A container-bound Layer (§8.2) re-queries within its
        // container via `children_of`; an unbound one searches every
        // Provider as before — the branch is the query-routing decision
        // §8.2 exists to keep out of the Provider itself.
        let sigil_controls = self.sigil_controls();
        let searched_items = (sigil_controls.is_none() && needs_search).then(|| {
            match self.interaction.layers.top().container() {
                Some(container) => {
                    let result = self.children_of(container, &query, &modifiers);
                    let mut awaiting = BTreeMap::new();
                    self.search_unavailable.clear();
                    let Some((author, result)) = result else {
                        self.interaction.layers.top_mut().awaiting.clear();
                        return Vec::new();
                    };
                    if result.reason.is_none()
                        && let Some(waiting) = self.providers[author]
                            .browses()
                            .and_then(|browses| browses.awaiting_children(container))
                    {
                        awaiting.insert(author, waiting);
                    }
                    self.interaction.layers.top_mut().awaiting = awaiting;
                    if let Some(reason) = result.reason {
                        let section = self.providers[author]
                            .arranges()
                            .and_then(|a| a.search_failure_section());
                        self.search_unavailable.insert(author, (section, reason));
                    }
                    result
                        .items
                        .into_iter()
                        .map(|item| (author, item))
                        .collect()
                }
                // Global is a prompt, not a landing page: at more than
                // one loaded Provider, the unbound, unscoped root has no
                // container to list and no Provider whose idle state is
                // more entitled to the surface than another's ("no
                // Provider's idle state is more entitled to the surface
                // than another's" only has force once there is more than
                // one), so a bare empty query shows nothing rather than
                // fanning out to every Provider's own idle state stacked
                // together. `scope_authors` is empty exactly when no `@`
                // Modifier is active; `modifiers` empty exactly when no
                // request Modifier (`#file`, say) is active either — a
                // Modifier already narrows the request on its own terms
                // (§10.1), so its presence, even with no query text, is
                // not the bare case this guards. A pending-argument
                // picker (§11.3) is excluded too: it is an unbound Layer
                // with no container of its own, but its very purpose is
                // presenting candidates to pick from, not a browsing
                // session someone opened blank — `committed_modifiers`
                // already draws this Layer's own boundary (modifiers
                // below it do not narrow it either).
                None if self.providers.len() > 1
                    && query.is_empty()
                    && scope_authors.is_empty()
                    && modifiers.is_empty()
                    && self.interaction.layers.top().pending_argument().is_none() =>
                {
                    self.search_unavailable.clear();
                    self.interaction.layers.top_mut().awaiting.clear();
                    Vec::new()
                }
                None => {
                    let found = self.search_all(&query, &modifiers, &scope_authors);
                    // A picker offers every candidate as itself (§11.3).
                    match self.interaction.layers.top().pending_argument() {
                        Some(_) => found
                            .into_iter()
                            .map(|found| (found.author, found.item))
                            .collect(),
                        None => {
                            let mut shown = self.join_sightings(found, !query.is_empty());
                            // Joining re-ranks by relevance; an asked-for
                            // order is applied again over it.
                            if let (conditions, _) = self.conditions_for(&modifiers)
                                && let Some(order) = conditions.order()
                            {
                                shown.sort_by(|(_, a), (_, b)| order.compare(a, b));
                            }
                            if modifiers.is_empty() {
                                shown.extend(self.query_offers());
                            }
                            shown
                        }
                    }
                }
            }
        });
        let mut live_notices = Vec::new();
        let live_items = (sigil_controls.is_none()
            && searched_items.is_none()
            && !live_authors.is_empty())
        .then(|| {
            let source = SourceRouter {
                integrators: Arc::clone(&self.integrators),
            };
            let (conditions, _) = self.conditions_for(&modifiers);
            let container = self.interaction.layers.top().container();
            let results: Vec<_> = if let Some(container) = container {
                self.children_of(container, &query, &modifiers)
                    .filter(|(author, _)| live_authors.contains(author))
                    .into_iter()
                    .collect()
            } else {
                live_authors
                    .into_iter()
                    .filter(|author| {
                        Self::scope_allows(&self.addressed_only, *author, &scope_authors)
                    })
                    .filter_map(|author| {
                        let own = self.modifiers_for(author, &modifiers)?;
                        let mut result = self.providers[author].search_scoped(
                            &query,
                            &own,
                            &conditions,
                            &source,
                            RESULT_BUDGET,
                            self.domain_addressed(author, &scope_authors),
                        );
                        result.items = self.within_conditions(result.items, &conditions);
                        Some((author, result))
                    })
                    .collect()
            };
            results
                .into_iter()
                .map(|(author, result)| {
                    let provider = &self.providers[author];
                    let notice = result.reason.map(|reason| {
                        let section = provider.arranges().and_then(|a| a.search_failure_section());
                        (section, reason)
                    });
                    let waiting = match (notice.is_none(), container) {
                        (true, Some(container)) => provider
                            .browses()
                            .and_then(|browses| browses.awaiting_children(container)),
                        (true, None) => provider.awaiting(&query, &source),
                        _ => None,
                    };
                    live_notices.push((author, notice, waiting));
                    let ordering = self
                        .live_result_sets
                        .iter()
                        .find(|(candidate, _)| *candidate == author)
                        .map(|(_, live)| live.ordering)
                        .unwrap_or(LiveOrdering::Stable);
                    (author, result.items, ordering)
                })
                .collect::<Vec<_>>()
        });
        if live_items.is_some() {
            // An answer that landed re-ran its own Provider, which now says
            // whether more is still coming: its entry is replaced or removed,
            // and no other Provider's is touched.
            for (author, notice, waiting) in live_notices {
                match notice {
                    Some(notice) => self.search_unavailable.insert(author, notice),
                    None => self.search_unavailable.remove(&author),
                };
                let awaiting = &mut self.interaction.layers.top_mut().awaiting;
                match waiting {
                    Some(waiting) => awaiting.insert(author, waiting),
                    None => awaiting.remove(&author),
                };
            }
        }
        let live_previous_keys = live_items
            .as_ref()
            .map(|_| self.interaction.layers.top().own_keys());
        let providers_searched = Instant::now();

        if let Some(items) = searched_items {
            // §11.3: a Layer resolving a pending argument shows only
            // candidates carrying every required facet — filtered here,
            // after the ordinary search or container query above and
            // before anything is stored, so this Layer's own `items()`
            // never holds a card that could not be picked. Matching is
            // set containment over `Item::facets` (§3.2, §4.4), the same
            // rule capability bidding already uses, not a Provider name
            // or a kind: "not kind" is this task's own boundary — the
            // same directory can be `Directory` to one Provider and
            // something else to another, and a filter keyed on kind
            // would make one of those invisible as a destination despite
            // both carrying the facets that actually matter.
            let items = match self.interaction.layers.top().pending_argument() {
                Some(PendingArgument {
                    requirement: ArgumentRequirement::Selection { facets },
                    ..
                }) => items
                    .into_iter()
                    .filter(|(_, item)| facets.is_subset(&item.facets))
                    .collect(),
                Some(PendingArgument {
                    requirement:
                        ArgumentRequirement::Confirmation
                        | ArgumentRequirement::Text { .. }
                        | ArgumentRequirement::Secret(_),
                    ..
                }) => Vec::new(),
                None => items,
            };
            if query_changed {
                self.interaction
                    .layers
                    .top_mut()
                    .replace_authored_items(&buffer, items);
            } else {
                self.interaction
                    .layers
                    .top_mut()
                    .refresh_authored_items(&buffer, items);
            }
        }
        if let Some(items) = live_items {
            self.interaction
                .layers
                .top_mut()
                .refresh_live_authored_items(&buffer, items);
        }

        let promoted_actions = self.promoted_actions_for_visible_items();
        self.interaction
            .layers
            .top_mut()
            .replace_promoted_actions(promoted_actions);

        let sigil_active = sigil_controls.is_some();
        if sigil_active && query_changed {
            self.interaction.layers.top_mut().cursor_mut().clear();
        }
        let controls = sigil_controls.unwrap_or_else(|| self.controls());
        let leading_keys: Vec<CardKey> = controls
            .iter()
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        let ineligible_keys: Vec<CardKey> = controls
            .iter()
            .filter(|control| !control.default_cursor_eligible)
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        // Cursor and Selection are computed here, by identity, and handed
        // across as bools rather than requiring the Frontend to do the
        // same comparison itself (see `PresentedCard`'s doc comment) —
        // Core owns both (§2) and this is the one place they are read
        // for presentation.
        let (scope_items, promoted_actions, cursor, selection) = {
            let top = self.interaction.layers.top();
            let scope_items: Vec<_> = top
                .items()
                .iter()
                .zip(top.item_authors())
                .map(|(item, author)| {
                    let key = CardKey::Item(item.identity.clone());
                    (
                        item.clone(),
                        *author,
                        top.cursor().current() == Some(&key),
                        top.selection().contains(&key),
                    )
                })
                .collect();
            (
                scope_items,
                top.promoted_actions().to_vec(),
                top.cursor().current().cloned(),
                top.selection().clone(),
            )
        };
        self.presented_cards = controls
            .iter()
            .map(|control| {
                let key = CardKey::Control(control.id.clone());
                PresentedCard {
                    key: key.clone(),
                    spec: control_card_spec(control),
                    cursor: cursor.as_ref() == Some(&key),
                    selected: selection.contains(&key),
                    unavailable: None,
                }
            })
            .collect();
        // Sections apply to every presented card, including Core controls.
        // Controls have no declared section and therefore remain in default.
        self.presented_card_sections = vec![None; self.presented_cards.len()];
        let mut scope_cards = Vec::new();
        if !sigil_active {
            let typed = query.to_lowercase();
            let mixed = scope_items.windows(2).any(|pair| pair[0].1 != pair[1].1);
            for (item, author, cursor, selected) in &scope_items {
                let mut tags = self.domain_tag(*author, mixed);
                // A thing found in several places says how many; Core knows
                // because it folded them into this card (§10.6).
                if let Some(folded) = self.folded.get(&item.identity)
                    && !folded.is_empty()
                {
                    tags.push(format!("×{}", folded.len() + 1));
                }
                // Relations are contextual, not list-card decoration:
                // resolving every offered relation here would fan out
                // Provider work once per result (§1.2).
                let mut spec = self.item_card_spec(*author, item, tags);
                // Where the typed words are in the name, found the way
                // Providers weigh them (§10.6), for a Frontend to show.
                spec.primary_matches = manifold_provider::score::spans(&spec.primary, &typed);
                // A line that quotes what was found, from where the quotation
                // starts, so a line number is not mistaken for a match.
                if let Some(found) = item.presentation_hints.found_in
                    && let Some(quoted) = spec
                        .supporting
                        .get(found.line)
                        .and_then(|line| line.get(found.from..))
                {
                    spec.supporting_matches = manifold_provider::score::spans(quoted, &typed)
                        .into_iter()
                        .map(|range| (found.line, range.start + found.from..range.end + found.from))
                        .collect();
                }
                scope_cards.push(PresentedCard {
                    key: CardKey::Item(item.identity.clone()),
                    spec,
                    cursor: *cursor,
                    selected: *selected,
                    unavailable: self
                        .invocation_subject_unavailable
                        .get(&item.identity)
                        .cloned(),
                });
            }
        }
        if !sigil_active {
            self.declared_sections = self
                .providers
                .iter()
                .enumerate()
                .flat_map(|(author, provider)| {
                    provider
                        .sections()
                        .into_iter()
                        .map(move |section| (author, section))
                })
                .collect();
            self.presented_card_sections.extend(
                scope_items
                    .iter()
                    .map(|(item, author, _, _)| self.providers[*author].section_for(item)),
            );
            self.presented_card_sections.extend(
                promoted_actions
                    .iter()
                    .map(|promoted| Some(promoted.section.clone())),
            );
        }
        self.presented_cards.extend(scope_cards);
        if !sigil_active {
            self.presented_cards
                .extend(promoted_actions.iter().map(|promoted| {
                    let key = CardKey::Action(promoted.action.id.clone());
                    PresentedCard {
                        key: key.clone(),
                        spec: action_card_spec(&promoted.action),
                        cursor: cursor.as_ref() == Some(&key),
                        selected: selection.contains(&key),
                        unavailable: promoted.action.unavailable.clone().or_else(|| {
                            self.invocation_unavailable
                                .get(&(promoted.adapter, promoted.action.id.clone()))
                                .cloned()
                        }),
                    }
                }));
        }
        let fallbacks = if sigil_active {
            Vec::new()
        } else {
            self.fallback_cards()
        };
        for (card, _) in &fallbacks {
            self.presented_cards.push(PresentedCard {
                key: CardKey::Modifier(card.id.clone()),
                spec: self.modifier_card_spec(card),
                cursor: false,
                selected: false,
                unavailable: None,
            });
            self.presented_card_sections.push(None);
        }
        let display_order = self
            .ordered_card_indices()
            .into_iter()
            .filter_map(|index| match &self.presented_cards[index].key {
                CardKey::Item(_) | CardKey::Action(_) => {
                    Some(self.presented_cards[index].key.clone())
                }
                CardKey::Control(_) | CardKey::Modifier(_) => None,
            })
            .collect();
        self.interaction
            .layers
            .top_mut()
            .replace_display_order(display_order);
        let fallback_keys: Vec<CardKey> = fallbacks
            .iter()
            .map(|(card, _)| CardKey::Modifier(card.id.clone()))
            .collect();
        // A live update must not pull the Cursor off an offer it is on.
        if let Some(previous) = live_previous_keys
            && !self
                .interaction
                .layers
                .top()
                .cursor()
                .current()
                .is_some_and(|current| fallback_keys.contains(current))
        {
            self.interaction.layers.top_mut().reanchor_cursor(&previous);
        }
        // §2's Cursor invariant is established from the same section order
        // that assembled the cards above, rather than a second item/action
        // sequence. Core Controls remain leading cards of their default section.
        let mut all_keys = leading_keys;
        if !sigil_active {
            all_keys.extend(self.interaction.layers.top().own_keys());
        }
        all_keys.extend(fallback_keys);
        self.interaction
            .layers
            .top_mut()
            .cursor_mut()
            .establish(&all_keys, &ineligible_keys);
        let cursor = self.interaction.layers.top().cursor().current().cloned();
        let selection = self.interaction.layers.top().selection().clone();
        for card in &mut self.presented_cards {
            card.cursor = cursor.as_ref() == Some(&card.key);
            card.selected = selection.contains(&card.key);
        }
        let cardspecs_built = Instant::now();

        QueryTimings {
            providers_searched,
            cardspecs_built,
        }
    }

    /// Renders an action Layer's own bid cards (§9.1) rather than a fresh
    /// provider search — the actions were already decided at push time
    /// (§5.13) and are never re-queried. Compared by `ActionId` now
    /// rather than an `ItemId` built from the action's `id` string — the
    /// misuse that stand-in was (§3.3: an Action is not an Item, and has
    /// no provenance for §3.2's identity to apply to).
    pub(crate) fn render_item_layer(&mut self) -> QueryTimings {
        let providers_searched = Instant::now();

        // A changed tail replaces the visible set just as it does in a
        // Scope Layer (§7.1): clear the old anchor, then establish the
        // first matching action below.
        if self.query_changed {
            self.interaction.layers.top_mut().cursor_mut().clear();
        }
        let action_keys = self.interaction.layers.top().own_keys();
        self.interaction
            .layers
            .top_mut()
            .cursor_mut()
            .establish(&action_keys, &[]);

        let top = self.interaction.layers.top();
        let LayerKind::Item { .. } = top.kind() else {
            unreachable!("render dispatches here only when the top Layer is an Action layer");
        };
        let cursor = top.cursor().current();
        let selection = top.selection();
        self.presented_cards = top
            .cards()
            .iter()
            .map(|card| {
                let key = card.key();
                PresentedCard {
                    key: key.clone(),
                    spec: match card {
                        layer::ActionCard::Action(action) => action_card_spec(action),
                        layer::ActionCard::Item(item) => card_spec(item, Vec::new()),
                    },
                    cursor: cursor == Some(&key),
                    selected: selection.contains(&key),
                    unavailable: match card {
                        layer::ActionCard::Action(action) => {
                            action.unavailable.clone().or_else(|| {
                                // A failure is recorded under the real id.
                                let id = self
                                    .borrowed
                                    .get(&action.id)
                                    .map_or(&action.id, |borrowed| &borrowed.action.id);
                                top.action_author(&action.id).and_then(|adapter| {
                                    self.invocation_unavailable
                                        .get(&(adapter, id.clone()))
                                        .cloned()
                                })
                            })
                        }
                        layer::ActionCard::Item(_) => None,
                    },
                }
            })
            .collect();
        self.presented_card_sections = vec![None; self.presented_cards.len()];
        let cardspecs_built = Instant::now();

        QueryTimings {
            providers_searched,
            cardspecs_built,
        }
    }

    /// Renders the two Core-authored confirmation Controls (§11.4). The
    /// Layer owns its prompt until a context panel exists (§9.4); this
    /// frontend-neutral card interface cannot carry panel content, so this
    /// render intentionally contains only Cancel and Confirm.
    pub(crate) fn render_confirmation(&mut self) -> QueryTimings {
        let providers_searched = Instant::now();
        let controls = self.controls();
        let keys: Vec<CardKey> = controls
            .iter()
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        let ineligible: Vec<CardKey> = controls
            .iter()
            .filter(|control| !control.default_cursor_eligible)
            .map(|control| CardKey::Control(control.id.clone()))
            .collect();
        self.interaction
            .layers
            .top_mut()
            .cursor_mut()
            .establish(&keys, &ineligible);

        let top = self.interaction.layers.top();
        let cursor = top.cursor().current();
        let selection = top.selection();
        // Why the last attempt was refused (§5.10), on the card that retries.
        let refused = self
            .refusal()
            .filter(|reason| self.secret_prompt().is_none() || **reason != Unavailable::Failed);
        self.presented_cards = controls
            .iter()
            .map(|control| {
                let key = CardKey::Control(control.id.clone());
                PresentedCard {
                    key: key.clone(),
                    spec: control_card_spec(control),
                    cursor: cursor == Some(&key),
                    selected: selection.contains(&key),
                    unavailable: refused
                        .filter(|_| control.id == confirm_control_id())
                        .cloned(),
                }
            })
            .collect();
        self.presented_card_sections = vec![None; self.presented_cards.len()];
        let cardspecs_built = Instant::now();

        QueryTimings {
            providers_searched,
            cardspecs_built,
        }
    }
}
