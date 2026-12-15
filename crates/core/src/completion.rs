//! Completion: the candidates for Modifiers, scopes and bangs, and the cards that show them (§12).

use super::*;

pub(crate) struct QueryAlias {
    pub from: Option<ModifierId>,
    pub token: Modifier,
    pub scope: Modifier,
    pub qualifier: Modifier,
}

impl Core {
    /// Resolve a legacy spelling only if the canonical scope and qualifier
    /// are both installed. Exact matches never compete in prefix ranking.
    pub fn alias_query(
        &mut self,
        from: Option<&str>,
        spelling: &str,
        scope: &str,
        qualifier: &str,
    ) {
        let from = match from {
            Some(name) => {
                let Some(m) = self.scope_modifier(name) else {
                    return;
                };
                Some(m.id)
            }
            None => None,
        };
        let Some((author, scope)) = self
            .scope_modifiers
            .iter()
            .find(|(_, m)| m.label[1..] == *scope)
        else {
            return;
        };
        let Some(qualifier) = self.providers[*author]
            .modifier_candidates(qualifier)
            .into_iter()
            .find_map(|c| match c {
                manifold_provider::SigilCandidate::Modifier(m) if m.label[1..] == *qualifier => {
                    Some(m)
                }
                _ => None,
            })
        else {
            return;
        };
        let qualifier = self
            .fold_by_name(vec![(Some(*author), qualifier)])
            .pop()
            .unwrap();
        self.query_aliases.push(QueryAlias {
            from,
            token: Modifier::new(
                ModifierId::from_str(&format!("core:alias:{spelling}")),
                spelling,
                &qualifier.glyph,
            )
            .titled(&format!("{} {}", scope.label, qualifier.label)),
            scope: scope.clone(),
            qualifier,
        });
    }

    fn query_alias(&self, token: &str) -> Option<Modifier> {
        let alias = self
            .query_aliases
            .iter()
            .find(|alias| alias.token.label == token)?;
        let active = self.interaction.layers.committed_modifiers();
        (active == alias.from.as_slice()).then(|| alias.token.clone())
    }

    pub(crate) fn modifier_candidates(&self, token: &str) -> Option<Vec<Modifier>> {
        let (partial, answerers) = sigil::lex(token, &self.sigils)?;
        if !token.starts_with('#') {
            return None;
        }
        if let Some(alias) = self.query_alias(token) {
            return Some(vec![alias]);
        }
        let committed = self.interaction.layers.committed_modifiers();
        let scope_authors = self.scope_authors(&committed);
        // `#size(>10M`: a Modifier that takes a value, being given one (§12).
        if let Some((name, argument)) = partial.split_once('(') {
            return Some(self.valued_modifier_candidates(
                name,
                argument.strip_suffix(')').unwrap_or(argument),
                &scope_authors,
                &committed,
            ));
        }
        let offered: Vec<(Option<usize>, Modifier)> = answerers
            .iter()
            .flat_map(
                |answerer| -> Vec<(Option<usize>, manifold_provider::SigilCandidate)> {
                    match answerer {
                        sigil::SigilAuthority::Core(answer) => {
                            answer(partial).into_iter().map(|c| (None, c)).collect()
                        }
                        sigil::SigilAuthority::Providers => self
                            .providers
                            .iter()
                            .enumerate()
                            .filter(|(author, _)| {
                                Self::scope_allows(&self.addressed_only, *author, &scope_authors)
                            // Only those that could still answer what is already
                            // asked offer anything further (§10.1).
                            && self.modifiers_for(*author, &committed).is_some()
                            })
                            .flat_map(|(author, provider)| {
                                provider
                                    .modifier_candidates(partial)
                                    .into_iter()
                                    .map(move |candidate| (Some(author), candidate))
                            })
                            .collect(),
                        sigil::SigilAuthority::Scopes => self
                            .scope_sigil_candidates(partial)
                            .into_iter()
                            .map(|c| (None, c))
                            .collect(),
                    }
                },
            )
            .filter_map(|(author, candidate)| match candidate {
                manifold_provider::SigilCandidate::Modifier(modifier) => Some((author, modifier)),
                manifold_provider::SigilCandidate::Control(_)
                | manifold_provider::SigilCandidate::Scope(_) => None,
            })
            .collect();
        Some(self.fold_by_name(offered))
    }

    /// One card for one request, however many Providers offer it (§10.1). A
    /// Modifier is the request being asked, so two Providers offering `#running`
    /// are two answerers of one request, as two sightings of one thing are one
    /// card (§13.3). Folded, it commits as one token and its identity names every
    /// author, so each is later handed only what it declared. A Provider whose
    /// meaning differs must take a different name: the grammar is Core's, and a
    /// name means one thing (§12).
    pub(crate) fn fold_by_name(&self, offered: Vec<(Option<usize>, Modifier)>) -> Vec<Modifier> {
        enum Slot {
            Folded(Vec<(usize, ModifierId)>, Modifier),
            Alone(Modifier),
        }
        let mut registry = self.modifier_authors.borrow_mut();
        let mut slots: Vec<Slot> = Vec::new();
        let mut by_name: BTreeMap<String, usize> = BTreeMap::new();
        for (author, modifier) in offered {
            let Some(author) = author else {
                // Core's own cards keep the place they were offered.
                slots.push(Slot::Alone(modifier));
                continue;
            };
            registry.insert(modifier.id.clone(), author);
            if let Some(meaning) = &modifier.means {
                let base = modifier
                    .id
                    .split_value()
                    .map_or_else(|| modifier.id.clone(), |(base, _)| base);
                self.modifier_meanings
                    .borrow_mut()
                    .insert(base, meaning.clone());
            }
            match by_name.get(&modifier.label) {
                Some(at) => {
                    if let Slot::Folded(members, _) = &mut slots[*at]
                        && !members.iter().any(|(who, _)| *who == author)
                    {
                        members.push((author, modifier.id));
                    }
                }
                None => {
                    by_name.insert(modifier.label.clone(), slots.len());
                    slots.push(Slot::Folded(vec![(author, modifier.id.clone())], modifier));
                }
            }
        }
        slots
            .into_iter()
            .map(|slot| match slot {
                Slot::Alone(modifier) => modifier,
                Slot::Folded(members, mut modifier) => {
                    if members.len() > 1 {
                        modifier.id = ModifierId::joint(&members);
                    }
                    modifier
                }
            })
            .collect()
    }

    /// What `author` is handed of the Modifiers in `active`: its own identities,
    /// unwrapped from any joint one. `None` when any of them was offered without
    /// it, which is how a Provider that cannot honour a Modifier is left out of
    /// the result (§10.1). Core decides this from who authored what, instead of
    /// each Provider recognising identities that are not its own.
    pub(crate) fn modifiers_for(
        &self,
        author: usize,
        active: &[ModifierId],
    ) -> Option<Vec<ModifierId>> {
        let registry = self.modifier_authors.borrow();
        let mut mine = Vec::new();
        for id in active {
            let members = match id.members() {
                Some(members) => members,
                None => match registry.get(id) {
                    Some(owner) => vec![(*owner, id.clone())],
                    // Core's own (a scope): nothing to narrow by.
                    None => {
                        mine.push(id.clone());
                        continue;
                    }
                },
            };
            let (_, own) = members.into_iter().find(|(who, _)| *who == author)?;
            // A declarative Modifier is Core's to evaluate. It still had to be
            // offered by this Provider for it to stay in the result, but what
            // it means is not forwarded: the Provider reads it as `Conditions`.
            if self.meaning_of(&own).is_none() {
                mine.push(own);
            }
        }
        Some(mine)
    }

    /// What `id` means, if its Provider declared it as data (`Meaning`).
    pub(crate) fn meaning_of(&self, id: &ModifierId) -> Option<Meaning> {
        let base = id
            .split_value()
            .map_or_else(|| id.clone(), |(base, _)| base);
        self.modifier_meanings.borrow().get(&base).cloned()
    }

    /// Everything the declarative Modifiers in `active` ask, composed once for
    /// every Provider (§4.2). Two that cannot both hold are resolved here, by
    /// the rule in `Conditions::compose`, so no Provider has a rule of its own;
    /// which subjects were resolved is returned so that a caller can say so.
    ///
    /// The clock is read here, once per search, and nowhere else: an Age is
    /// relative until this turns it into a moment.
    pub(crate) fn conditions_for(&self, active: &[ModifierId]) -> (Conditions, Vec<Superseded>) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
            });
        let mut predicates = Vec::new();
        let mut order = None;
        for id in active {
            // Every author of a joint Modifier declared the same request.
            let own = id
                .members()
                .and_then(|members| members.into_iter().next().map(|(_, own)| own))
                .unwrap_or_else(|| id.clone());
            let Some(meaning) = self.meaning_of(&own) else {
                continue;
            };
            match meaning {
                Meaning::Facet { facet, present } => {
                    predicates.push(Predicate::Facet { facet, present });
                }
                Meaning::Within { attribute, unit } => {
                    if let Some((_, value)) = own.split_value() {
                        predicates.push(Predicate::Integer {
                            attribute,
                            unit,
                            within: value.integers_at(now),
                        });
                    }
                }
                Meaning::Is { attribute, word } => {
                    predicates.push(Predicate::Is { attribute, word });
                }
                Meaning::Order { by, descending } => order = Some(Order { by, descending }),
            }
        }
        Conditions::compose(predicates, order)
    }

    /// The Modifiers a `#name(argument` could complete to (§11.3). Whoever
    /// declares `#name` says only what kind of value it takes; Core asks every
    /// Provider for that kind and does not learn which one answers, so the
    /// declaring Provider never names its source of values (§4.1, §5.2).
    pub(crate) fn valued_modifier_candidates(
        &self,
        name: &str,
        argument: &str,
        scope_authors: &[usize],
        committed: &[ModifierId],
    ) -> Vec<Modifier> {
        let templates: Vec<(usize, Modifier)> = self
            .providers
            .iter()
            .enumerate()
            .filter(|(author, _)| {
                Self::scope_allows(&self.addressed_only, *author, scope_authors)
                    && self.modifiers_for(*author, committed).is_some()
            })
            .flat_map(|(author, provider)| {
                provider
                    .modifier_candidates(name)
                    .into_iter()
                    .map(move |candidate| (author, candidate))
            })
            .filter_map(|(author, candidate)| match candidate {
                manifold_provider::SigilCandidate::Modifier(modifier)
                    if modifier.argument.is_some() && modifier.label[1..] == *name =>
                {
                    Some((author, modifier))
                }
                _ => None,
            })
            .collect();
        let mut found = Vec::new();
        for (author, template) in templates {
            let Some(kind) = template.argument else {
                continue;
            };
            for provider in self.providers.iter().chain(&self.value_providers) {
                for value in provider.value_candidates(kind, argument) {
                    let mut modifier = Modifier::new(
                        template.id.with_value(&value.value),
                        &format!("#{name}({})", value.text),
                        &template.glyph,
                    );
                    // The chip and the line beneath the typed form say what it
                    // means, never the plumbing it is typed as.
                    modifier.title = Some(format!("{} {}", template.name(), value.meaning));
                    // What it means is the template's. Without it a value typed
                    // in one go, never having offered its bare name, would be
                    // forwarded as an identity nothing could read.
                    modifier.means = template.means.clone();
                    found.push((Some(author), modifier));
                }
            }
        }
        self.fold_by_name(found)
    }

    /// A Modifier that takes a value but has not been given one. It can be
    /// offered, never committed or forwarded: a Provider handed it would have
    /// nothing to filter by.
    pub(crate) fn awaits_value(modifier: &Modifier) -> bool {
        modifier.argument.is_some() && modifier.id.split_value().is_none()
    }

    pub(crate) fn scope_sigil_candidates(
        &self,
        partial: &str,
    ) -> Vec<manifold_provider::SigilCandidate> {
        // One domain at a time. A second `@` would narrow to the Providers both
        // name, and no Provider is two domains, so it could only ever show
        // nothing (§10.1: a contradiction is not an empty screen with no
        // reason). To change domain, take the chip off.
        let committed = self.interaction.layers.committed_modifiers();
        if self
            .scope_modifiers
            .iter()
            .any(|(_, modifier)| committed.contains(&modifier.id))
        {
            return Vec::new();
        }
        self.scope_modifiers
            .iter()
            .filter(|(_, modifier)| modifier.label[1..].starts_with(partial))
            .map(|(_, modifier)| {
                manifold_provider::SigilCandidate::Scope(manifold_vocab::ScopeName(
                    modifier.label[1..].to_string(),
                ))
            })
            .collect()
    }

    /// The scopes a `!` token could expand to. `None` where no name of the
    /// user's starts that way, so that the token stays ordinary text.
    pub(crate) fn bang_candidates(&self, partial: &str) -> Option<Vec<Modifier>> {
        let candidates: Vec<_> = self
            .bangs
            .iter()
            .filter(|(name, _)| name.starts_with(partial))
            .filter_map(|(_, scope)| self.scope_modifier(scope))
            .collect();
        (!candidates.is_empty()).then_some(candidates)
    }

    pub(crate) fn scope_modifier(&self, scope: &str) -> Option<Modifier> {
        self.scope_modifiers
            .iter()
            .find(|(_, modifier)| modifier.label[1..] == *scope)
            .map(|(_, modifier)| modifier.clone())
    }

    /// The canonical Entry syntax a user's `!name` stands for (§12).
    pub(crate) fn expansion(&self, token: &str) -> Option<String> {
        let wanted = token.strip_prefix('!')?;
        self.bangs
            .iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, scope)| format!("@{scope}"))
    }

    pub(crate) fn scope_candidates(&self, token: &str) -> Option<Vec<Modifier>> {
        if token.starts_with('@')
            && let Some(alias) = self.query_alias(token)
        {
            return Some(vec![alias]);
        }
        if let Some(partial) = token.strip_prefix('!') {
            return self.bang_candidates(partial);
        }
        let (partial, answerers) = sigil::lex(token, &self.sigils)?;
        if !token.starts_with('@') {
            return None;
        }
        Some(
            answerers
                .iter()
                .flat_map(|answerer| match answerer {
                    sigil::SigilAuthority::Scopes => self.scope_sigil_candidates(partial),
                    sigil::SigilAuthority::Core(answer) => answer(partial),
                    sigil::SigilAuthority::Providers => self
                        .providers
                        .iter()
                        .flat_map(|provider| provider.modifier_candidates(partial))
                        .collect(),
                })
                .filter_map(|candidate| match candidate {
                    manifold_provider::SigilCandidate::Scope(scope) => self
                        .scope_modifiers
                        .iter()
                        .find(|(_, modifier)| modifier.label == format!("@{}", scope.0))
                        .map(|(_, modifier)| modifier.clone()),
                    manifold_provider::SigilCandidate::Control(_)
                    | manifold_provider::SigilCandidate::Modifier(_) => None,
                })
                .collect(),
        )
    }

    pub(crate) fn modifier_request(&self, tail: &str) -> (String, Vec<ModifierId>) {
        let cursor = self.interaction.layers.top().tail().text_cursor();
        let mut query = Vec::new();
        let mut modifiers = Vec::new();
        for (range, token) in sigil::token_ranges(tail) {
            if let Some(resolved) = self.resolved_modifier(token) {
                if range.end < cursor {
                    modifiers.extend(resolved);
                }
                continue;
            }
            query.push(token);
        }
        (query.join(" "), modifiers)
    }

    /// What a whole token names, if it names a Modifier outright: the
    /// candidate whose typed form it is, and not one still waiting for its
    /// value. Whether it counts as *committed* is the caller's to say: typing
    /// commits by moving the cursor past it, saved text by being complete
    /// (`saved.rs`).
    pub(crate) fn resolved_modifier(&self, token: &str) -> Option<Vec<ModifierId>> {
        let resolved: Vec<_> = self
            .modifier_candidates(token)?
            .into_iter()
            .filter(|candidate| candidate.label == token)
            .filter(|candidate| !Self::awaits_value(candidate))
            .map(|candidate| candidate.id)
            .collect();
        (!resolved.is_empty()).then_some(resolved)
    }

    pub(crate) fn current_modifier_candidate(&self) -> Option<Modifier> {
        let tail = self.interaction.layers.top().tail().buffer();
        let token = sigil::tokens(tail).last()?;
        let candidates = self.modifier_candidates(token)?;
        candidates
            .iter()
            .find(|candidate| candidate.label == token)
            .cloned()
            .or_else(|| {
                candidates
                    .into_iter()
                    .find(|candidate| candidate.label != token)
            })
    }

    pub(crate) fn current_scope_candidate(&self) -> Option<Modifier> {
        let tail = self.interaction.layers.top().tail().buffer();
        let token = sigil::tokens(tail).last()?;
        let candidates = self.scope_candidates(token)?;
        candidates
            .iter()
            .find(|candidate| candidate.label == token)
            .cloned()
            .or_else(|| {
                candidates
                    .into_iter()
                    .find(|candidate| candidate.label != token)
            })
    }

    pub(crate) fn open_modifier_candidates(&self, tail: &str) -> Option<Vec<Modifier>> {
        let cursor = self.interaction.layers.top().tail().text_cursor();
        let (_, token) = sigil::token_ranges(tail)
            .find(|(range, _)| range.contains(&cursor) || range.end == cursor)?;
        self.modifier_candidates(token)
    }

    pub(crate) fn open_scope_candidates(&self, tail: &str) -> Option<Vec<Modifier>> {
        let cursor = self.interaction.layers.top().tail().text_cursor();
        let (_, token) = sigil::token_ranges(tail)
            .find(|(range, _)| range.contains(&cursor) || range.end == cursor)?;
        self.scope_candidates(token)
    }

    pub(crate) fn modifier_under_cursor(&self) -> Option<Modifier> {
        let CardKey::Modifier(id) = self.interaction.layers.top().cursor().current()? else {
            return None;
        };
        self.suggestions()?
            .into_iter()
            .find(|modifier| modifier.id == *id)
    }

    /// The Modifiers a sigil at the text cursor offers, in the order shown: an
    /// exact name first, so the Cursor starts on what was typed (§12). `None`
    /// where a Layer's own results are what is shown.
    pub(crate) fn suggestions(&self) -> Option<Vec<Modifier>> {
        let layer = self.interaction.layers.top();
        if !matches!(layer.kind(), LayerKind::Scope { .. }) {
            return None;
        }
        let tail = layer.tail().buffer();
        let mut candidates = self
            .open_modifier_candidates(tail)
            .or_else(|| self.open_scope_candidates(tail))?;
        let cursor = layer.tail().text_cursor();
        if let Some((_, token)) = sigil::token_ranges(tail)
            .find(|(range, _)| range.contains(&cursor) || range.end == cursor)
        {
            candidates.sort_by_key(|candidate| candidate.label != token);
        }
        Some(candidates)
    }

    /// What the Cursor moves through while a sigil's answers stand in for the
    /// results: those answers alone, never the list hidden behind them.
    pub(crate) fn suggestion_keys(&self) -> Option<Vec<CardKey>> {
        if let Some(modifiers) = self.suggestions() {
            return Some(
                modifiers
                    .into_iter()
                    .map(|modifier| CardKey::Modifier(modifier.id))
                    .collect(),
            );
        }
        self.sigil_controls().map(|_| self.control_keys())
    }

    /// A scope reads as what it is, with a glyph, and keeps the `@name` that
    /// is typed beneath it. Any other Modifier is shown as it is typed.
    pub(crate) fn modifier_card_spec(&self, modifier: &Modifier) -> CardSpec {
        let (glyph, primary, supporting) = match self.scope_cards.get(&modifier.id) {
            Some(card) => (
                card.glyph.clone(),
                card.name.clone(),
                vec![modifier.label.clone()],
            ),
            // The typed form stays the primary: the ghost text completes
            // from it (§12.2). What it means goes beneath, as the name it
            // takes once committed and what it does, where the Provider
            // said.
            None => {
                let meaning = match (&modifier.title, &modifier.detail) {
                    (Some(title), Some(detail)) => vec![format!("{title} · {detail}")],
                    (Some(title), None) => vec![title.clone()],
                    (None, Some(detail)) => vec![detail.clone()],
                    (None, None) => Vec::new(),
                };
                (modifier.glyph.clone(), modifier.label.clone(), meaning)
            }
        };
        CardSpec {
            gauges: Default::default(),
            primary_matches: Vec::new(),
            supporting_matches: Vec::new(),
            glyph,
            primary,
            markers: Vec::new(),
            supporting,
            bound_slots: Vec::new(),
            bound_unavailable: BTreeMap::new(),
            visual: None,
        }
    }

    pub(crate) fn is_scope_modifier(&self, modifier: &ModifierId) -> bool {
        self.scope_modifiers
            .iter()
            .any(|(_, candidate)| candidate.id == *modifier)
    }

    /// The domains addressed: by an `@` Modifier, or failing that by the
    /// window the session is attached to (§8.3). A picker (§11.3) is looking
    /// for a destination, which attachment says nothing about.
    pub(crate) fn scope_authors(&self, modifiers: &[ModifierId]) -> Vec<usize> {
        let mut authors: Vec<usize> = self
            .scope_modifiers
            .iter()
            .filter_map(|(author, candidate)| modifiers.contains(&candidate.id).then_some(*author))
            .collect();
        if authors.is_empty() && self.interaction.layers.top().pending_argument().is_none() {
            authors.extend(self.rooted);
        }
        authors
    }

    /// Whether the Provider at `author` takes part in a request addressed to
    /// `scope_authors`; none addressed means the global scope (§8.5).
    pub(crate) fn scope_allows(
        addressed_only: &[bool],
        author: usize,
        scope_authors: &[usize],
    ) -> bool {
        if scope_authors.is_empty() {
            !addressed_only[author]
        } else {
            scope_authors.iter().all(|scope| *scope == author)
        }
    }

    pub(crate) fn render_modifier_candidates(
        &mut self,
        modifiers: Vec<Modifier>,
        query_changed: bool,
    ) -> QueryTimings {
        let providers_searched = Instant::now();
        if query_changed {
            self.interaction.layers.top_mut().cursor_mut().clear();
        }
        let keys: Vec<_> = modifiers
            .iter()
            .map(|modifier| CardKey::Modifier(modifier.id.clone()))
            .collect();
        self.interaction
            .layers
            .top_mut()
            .cursor_mut()
            .establish(&keys, &[]);
        let cursor = self.interaction.layers.top().cursor().current();
        self.presented_cards = modifiers
            .iter()
            .map(|modifier| PresentedCard {
                key: CardKey::Modifier(modifier.id.clone()),
                spec: self.modifier_card_spec(modifier),
                cursor: cursor == Some(&CardKey::Modifier(modifier.id.clone())),
                selected: false,
                unavailable: None,
            })
            .collect();
        self.presented_card_sections = vec![None; self.presented_cards.len()];
        QueryTimings {
            providers_searched,
            cardspecs_built: Instant::now(),
        }
    }
}
