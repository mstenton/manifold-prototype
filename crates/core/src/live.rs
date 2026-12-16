//! Live content: leases held for what is on screen, events from Integrators, and the re-runs they cause (§6.2, §7.1).

use super::*;

impl Core {
    /// Diffs the loop owner's post-present visibility report against held
    /// leases (§6.2, §9.1). This deliberately neither renders nor marks the
    /// query dirty: visibility is advisory realization state, not an Intent.
    pub fn report_visibility(&mut self, report: VisibilityReport) {
        self.visibility = report;
        self.refresh_leases();
    }

    pub(crate) fn refresh_leases(&mut self) {
        let mut wanted = BTreeMap::<LeaseElement, BTreeSet<SubscriptionName>>::new();
        for card in &self.presented_cards {
            if self.visibility.cards.contains(&card.key) {
                let subscriptions = card
                    .spec
                    .bound_slots
                    .iter()
                    .map(|slot| slot.subscription.clone())
                    .collect::<BTreeSet<_>>();
                if !subscriptions.is_empty() {
                    wanted.insert(LeaseElement::Card(card.key.clone()), subscriptions);
                }
            }
        }

        if self.visibility.context_panel
            && let Some(panel) = &self.presented_panel
        {
            let subscriptions = panel
                .spec
                .fields
                .iter()
                .flat_map(|field| std::iter::once(&field.value).chain(&field.progress))
                .filter_map(|value| value.binding.as_ref())
                .map(|binding| binding.subscription.clone())
                .chain(
                    panel
                        .spec
                        .heading
                        .binding
                        .as_ref()
                        .map(|binding| binding.subscription.clone()),
                )
                .chain(
                    panel
                        .spec
                        .visual
                        .as_ref()
                        .and_then(|visual| visual.image.binding.as_ref())
                        .map(|binding| binding.subscription.clone()),
                )
                .collect::<BTreeSet<_>>();
            if !subscriptions.is_empty() {
                wanted.insert(LeaseElement::ContextPanel, subscriptions);
            }
        }
        // A picture still outstanding for the open item Layer's panel: the
        // panel waits on it, so the panel holds the lease (§6.2).
        if self.visibility.context_panel && self.picture_is_awaited() {
            wanted
                .entry(LeaseElement::ContextPanel)
                .or_default()
                .extend(
                    self.providers
                        .iter()
                        .filter_map(|p| p.presents()?.picture_subscription()),
                );
        }
        for (author, live) in &self.live_result_sets {
            let element = match &live.section {
                // A section holds its lease while it has cards on screen.
                Some(section) => self
                    .presented_card_sections
                    .iter()
                    .any(|shown| shown.as_ref() == Some(section))
                    .then(|| LeaseElement::Section(section.clone())),
                // A whole listing holds it on the Selection View for as long
                // as the Provider contributes to what is listed. Nothing
                // needs to be shown yet, so it can wake from empty (§7.1).
                None => self
                    .listing_includes(*author, &live.subscription)
                    .then_some(LeaseElement::SelectionView),
            };
            if let Some(element) = element {
                wanted
                    .entry(element)
                    .or_default()
                    .insert(live.subscription.clone());
            }
        }
        let held: BTreeSet<_> = self
            .leases
            .iter()
            .flat_map(|(element, subscriptions)| {
                subscriptions.iter().cloned().map(|subscription| Lease {
                    element: element.clone(),
                    subscription,
                })
            })
            .collect();
        let desired: BTreeSet<_> = wanted
            .iter()
            .flat_map(|(element, subscriptions)| {
                subscriptions.iter().cloned().map(|subscription| Lease {
                    element: element.clone(),
                    subscription,
                })
            })
            .collect();

        // Who serves a name is asked of each Integrator as the lease changes,
        // not read from what they listed when Core loaded: a family's members
        // come and go (§6.2), and a card for a device that was plugged in since
        // is bound to a name nothing listed. A name no one serves is a card
        // with nothing to bind, which shows its declared fallback; it is not a
        // reason to stop.
        for lease in desired.difference(&held) {
            for integrator in self
                .integrators
                .iter()
                .filter(|integrator| integrator.serves_subscription(&lease.subscription))
            {
                integrator.grant_lease(lease);
            }
        }
        for lease in held.difference(&desired) {
            self.release(lease);
        }
        self.leases = wanted;
        // The context panel's last values outlive its lease. Leaving a Layer
        // releases them, and coming back would otherwise show the declared
        // fallback ("Nothing playing") until the Integrator answers again; the
        // old value is closer to the truth than that, and is replaced the
        // moment a fresh one arrives (§6.2, §10.5). Cards' values are not kept:
        // there are as many as there are cards ever shown.
        self.bound_values.retain(|(lease, _), _| {
            desired.contains(lease) || lease.element == LeaseElement::ContextPanel
        });
    }

    fn release(&self, lease: &Lease) {
        for integrator in self
            .integrators
            .iter()
            .filter(|integrator| integrator.serves_subscription(&lease.subscription))
        {
            integrator.release_lease(lease);
        }
    }

    /// Lets go of everything, and takes nothing: there is no screen. Deciding
    /// afresh would take a whole listing's lease straight back, since that one
    /// waits on nothing being shown (§7.1).
    pub(crate) fn release_leases(&mut self) {
        for (element, subscriptions) in std::mem::take(&mut self.leases) {
            for subscription in subscriptions {
                self.release(&Lease {
                    element: element.clone(),
                    subscription,
                });
            }
        }
        self.bound_values
            .retain(|(lease, _), _| lease.element == LeaseElement::ContextPanel);
    }

    /// Whether the Provider at `author` contributes to the listing the top
    /// Layer shows: the same question `render_scope` answers when it fans a
    /// query out, asked without searching.
    pub(crate) fn listing_includes(&self, author: usize, subscription: &SubscriptionName) -> bool {
        let top = self.interaction.layers.top();
        if !matches!(top.kind(), LayerKind::Scope { .. }) || top.pending_argument().is_some() {
            return false;
        }
        let buffer = top.tail().buffer().to_string();
        let (_, mut modifiers) = self.modifier_request(&buffer);
        modifiers.extend(self.interaction.layers.committed_modifiers());
        let scope_authors = self.scope_authors(&modifiers);
        modifiers.retain(|modifier| !self.is_scope_modifier(modifier));
        Self::scope_allows(&self.addressed_only, author, &scope_authors)
            && self.modifiers_for(author, &modifiers).is_some()
            && self.providers[author].arranges().is_some_and(|arranges| {
                let (conditions, _) = self.conditions_for(&modifiers);
                arranges.watches_listing(
                    subscription,
                    &conditions,
                    self.domain_addressed(author, &scope_authors),
                    top.container(),
                )
            })
    }

    pub fn take_event_receiver(&mut self) -> Option<Receiver<IntegratorEvent>> {
        self.event_receiver.take()
    }

    /// Returns false for an event already in flight after its lease released.
    pub fn bind_value(&mut self, event: BindValue) -> bool {
        if !self
            .leases
            .get(&event.lease.element)
            .is_some_and(|subscriptions| subscriptions.contains(&event.lease.subscription))
        {
            return false;
        }
        self.bound_values
            .insert((event.lease, event.field), event.value);
        true
    }

    /// Accepts the one Integrator event vocabulary (§6.2). Invalidation is a
    /// trigger only: Core later repeats the Provider question it already knows.
    pub fn handle_event(&mut self, event: IntegratorEvent) -> bool {
        match event {
            IntegratorEvent::BindValue(value) => self.bind_value(value),
            IntegratorEvent::Latest(batch) => {
                let mut changed = false;
                for value in batch.drain() {
                    changed |= self.bind_value(value);
                }
                changed
            }
            IntegratorEvent::Invalidate(lease) => self.invalidate(lease),
        }
    }

    /// Whether the top Layer is the item Layer a picture is outstanding for.
    pub(crate) fn picture_is_awaited(&self) -> bool {
        self.pending_picture
            .as_ref()
            .is_some_and(|(depth, _)| *depth == self.interaction.layers.depth())
    }

    /// A late picture: ask again, which the Integrator now answers from what
    /// it fetched, and put it in the open panel (§6.2, §9.4). The panel is
    /// the only thing changed; nothing is searched again.
    pub(crate) fn picture_arrived(&mut self, lease: &Lease) -> bool {
        if !self.picture_is_awaited()
            || !self
                .leases
                .get(&LeaseElement::ContextPanel)
                .is_some_and(|held| held.contains(&lease.subscription))
        {
            return false;
        }
        let Some((_, item)) = self.pending_picture.clone() else {
            return false;
        };
        let Some(path) = self.picture_for(&item) else {
            // Settled as none, or still outstanding: nothing to show either
            // way, but a settled answer ends the wait.
            if self.picture_cache.contains_key(&item.identity) {
                self.pending_picture = None;
            } else if let Some((depth, _)) = &mut self.pending_picture {
                *depth = self.interaction.layers.depth();
            }
            return false;
        };
        self.pending_picture = None;
        self.interaction.layers.top_mut().set_panel_picture(&path)
    }

    pub(crate) fn invalidate(&mut self, lease: Lease) -> bool {
        if lease.element == LeaseElement::ContextPanel {
            return self.picture_arrived(&lease);
        }
        if !matches!(
            lease.element,
            LeaseElement::Section(_) | LeaseElement::SelectionView
        ) || !self
            .leases
            .get(&lease.element)
            .is_some_and(|subscriptions| subscriptions.contains(&lease.subscription))
        {
            return false;
        }
        let now = Instant::now();
        let floor = Duration::from_millis(100);
        let due = self
            .live_rerun_last
            .get(&lease)
            .map_or(now + floor, |last| (*last + floor).max(now));
        self.live_rerun_due.entry(lease).or_insert(due);
        true
    }

    pub fn next_live_rerun(&self) -> Option<Instant> {
        self.live_rerun_due.values().min().copied()
    }

    pub fn run_due_live_reruns(&mut self) -> bool {
        let now = Instant::now();
        let due: Vec<_> = self
            .live_rerun_due
            .iter()
            .filter(|(_, due)| **due <= now)
            .map(|(lease, _)| lease.clone())
            .collect();
        if due.is_empty() {
            return false;
        }
        for lease in due {
            self.live_rerun_due.remove(&lease);
            self.live_rerun_last.insert(lease.clone(), now);
            let held_on = match &lease.element {
                LeaseElement::Section(section) => Some(Some(section)),
                LeaseElement::SelectionView => Some(None),
                _ => None,
            };
            if let Some(held_on) = held_on {
                self.live_rerun_authors.extend(
                    self.live_result_sets
                        .iter()
                        .filter(|(_, live)| {
                            live.section.as_ref() == held_on
                                && live.subscription == lease.subscription
                        })
                        .map(|(author, _)| *author),
                );
            }
        }
        true
    }

    pub(crate) fn apply_bound_values(&mut self) {
        for card in &mut self.presented_cards {
            for bound in card.spec.bound_slots.clone() {
                let lease = Lease {
                    element: LeaseElement::Card(card.key.clone()),
                    subscription: bound.subscription.clone(),
                };
                let Some(value) = self.bound_values.get(&(lease, bound.field.clone())) else {
                    continue;
                };
                match value {
                    Ok(value) => {
                        set_slot_value(&mut card.spec, &bound.slot, value);
                        card.spec.bound_unavailable.remove(&bound.slot);
                    }
                    Err(reason) => {
                        card.spec
                            .bound_unavailable
                            .insert(bound.slot, reason.clone());
                    }
                }
            }
        }
        if let Some(panel) = &mut self.presented_panel {
            let mut unavailable = BTreeMap::new();
            panel.heading_pending = apply_panel_binding(
                &mut panel.spec.heading,
                "heading",
                &self.bound_values,
                &mut unavailable,
            );
            if let Some(visual) = &mut panel.spec.visual {
                apply_panel_binding(
                    &mut visual.image,
                    "visual",
                    &self.bound_values,
                    &mut unavailable,
                );
            }
            for field in &mut panel.spec.fields {
                apply_panel_binding(
                    &mut field.value,
                    &field.label,
                    &self.bound_values,
                    &mut unavailable,
                );
                if let Some(progress) = &mut field.progress {
                    apply_panel_binding(
                        progress,
                        &field.label,
                        &self.bound_values,
                        &mut unavailable,
                    );
                }
            }
            panel.bound_unavailable = unavailable;
        }
    }
}
