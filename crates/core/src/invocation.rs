//! Invocation: offering actions, resolving their arguments, checking premises and performing them through an Integrator (§4, §11).

use super::*;
use manifold_protocols::OpenUrlRequest;
use manifold_vocab::CopyTextRequest;

impl Core {
    /// A dedicated paginated catalogue can outgrow a launcher result page.
    /// The host opts in before beginning the scope. Clients cannot raise it.
    pub fn enable_surface_catalogue(&mut self) {
        self.search_budget = 2048;
    }

    /// Multiple surface bindings may share a single visible card (§6.2).
    pub fn surface_field(&self, card: &CardKey, field: &str) -> Option<&str> {
        let element = LeaseElement::Card(card.clone());
        let subscriptions = self.leases.get(&element)?;
        if subscriptions.len() != 1 {
            return None;
        }
        let subscription = subscriptions.first()?.clone();
        self.bound_values
            .get(&(
                Lease {
                    element,
                    subscription,
                },
                field.into(),
            ))?
            .as_deref()
            .ok()
    }

    /// Consume the latest field on a visible card in a dedicated surface view.
    pub fn take_surface_field(
        &mut self,
        card: &CardKey,
        field: &str,
    ) -> Option<Result<String, Unavailable>> {
        let element = LeaseElement::Card(card.clone());
        let subscriptions = self.leases.get(&element)?;
        if subscriptions.len() != 1 {
            return None;
        }
        let subscription = subscriptions.first()?.clone();
        self.bound_values.remove(&(
            Lease {
                element,
                subscription,
            },
            field.into(),
        ))
    }

    /// Shows the actions available on the current Subject (§4.4, §9.1,
    /// §11.2), bound to the intent of the same name: pushes the same kind
    /// of action Layer `activate_in_scope` falls back to when a Subject's
    /// kind supplies no default — same bidding (`push_item_layer_for`),
    /// same subject rules (`item_subject_on_top`), same Layer — reached
    /// directly rather than only as a consequence of that fallback. Only
    /// meaningful on a Scope layer, the one place §4.4's Subject is read
    /// from; a no-op on any other Layer kind, and a no-op when the Cursor
    /// is on a Control (§3.3, §4.2), which has no actions of its own to
    /// show.
    ///
    /// §1.1: this key means show-actions everywhere, including on a Layer
    /// pushed to resolve a pending argument (§11.3) — it opens the action
    /// Layer for whichever candidate the Cursor is on, exactly as it
    /// would on any other Scope layer. Picking a candidate as the
    /// argument is Enter's job (`activate_in_scope`), not this one.
    pub(crate) fn show_actions(&mut self) -> IntentOutcome {
        if !matches!(
            self.interaction.layers.top().kind(),
            LayerKind::Scope { .. } | LayerKind::Item { .. }
        ) {
            return IntentOutcome::Continue;
        }
        if matches!(
            self.interaction.layers.top().cursor().current(),
            Some(CardKey::Control(_))
        ) {
            return IntentOutcome::Continue;
        }

        let Some((subject_ids, subject_items)) = self.item_subject_on_top() else {
            return IntentOutcome::Continue;
        };

        self.push_item_layer_for(subject_ids, &subject_items);
        IntentOutcome::Continue
    }

    /// Picks the cursor's item as `pending`'s argument (§11.3) and
    /// invokes the action it belongs to, against `pending`'s own fixed
    /// subject — never the Subject of whichever Layer happens to be on
    /// top, which is the destination candidates, not what is being
    /// copied (§5.13). A no-op if the cursor is not on an Item (a Back
    /// Control, say) or names something not in this Layer's own result
    /// set — neither should happen given `own_keys`/`items` agree, but
    /// this does not assume it. Every candidate already carries
    /// `pending.required` by construction (`Core::render_scope`'s
    /// filtering step), so there is nothing left to re-check here.
    pub(crate) fn pick_argument(&mut self, pending: &PendingArgument) -> IntentOutcome {
        let Some(CardKey::Item(item_id)) =
            self.interaction.layers.top().cursor().current().cloned()
        else {
            return IntentOutcome::Continue;
        };
        let Some(argument) = self
            .interaction
            .layers
            .top()
            .items()
            .iter()
            .find(|item| item.identity == item_id)
            .cloned()
        else {
            return IntentOutcome::Continue;
        };

        self.invoke_action(
            &pending.action,
            pending.adapter,
            &pending.subject,
            Some(Argument::Item(&argument)),
        )
    }

    /// Activates `action` against `subject` (§11.3): invokes directly if
    /// it needs nothing beyond its subject, or pushes a Layer to resolve
    /// what it needs first — the one place either `activate_in_scope`'s
    /// non-`EnterContainer` fallthrough or `activate_bid_action` decides
    /// which, so an action with an argument requirement is handled
    /// identically regardless of which Layer it was activated from.
    pub(crate) fn dispatch_action(
        &mut self,
        action: &Action,
        adapter: usize,
        subject: &[Item],
    ) -> IntentOutcome {
        if let Performer::Core(effect) = action.performer {
            return self.dispatch_core_effect(effect, action, adapter, subject);
        }
        match &action.argument {
            None => self.invoke_action(action, adapter, subject, None),
            Some(requirement) => {
                let pending = PendingArgument {
                    action: action.clone(),
                    adapter,
                    subject: subject.to_vec(),
                    requirement: requirement.clone(),
                };
                match requirement {
                    ArgumentRequirement::Selection { .. } => {
                        self.interaction.layers.push_scope_for_pending(pending);
                    }
                    ArgumentRequirement::Confirmation => {
                        self.interaction
                            .layers
                            .push_confirmation(pending, confirmation_prompt(action, subject));
                    }
                    // Asked for by an outcome, never declared up front.
                    ArgumentRequirement::Secret(_) => {
                        return self.invoke_action(action, adapter, subject, None);
                    }
                    ArgumentRequirement::Text { initial } => {
                        self.invocation_unavailable
                            .remove(&(adapter, action.id.clone()));
                        self.interaction
                            .layers
                            .push_confirmation(pending, text_prompt(action, subject));
                        self.interaction
                            .layers
                            .top_mut()
                            .tail_mut()
                            .set_buffer(initial);
                    }
                }
                IntentOutcome::Continue
            }
        }
    }

    pub(crate) fn ask_for_secret(
        &mut self,
        prompt: SecretPrompt,
        action: &Action,
        adapter: usize,
        subject: &[Item],
    ) {
        self.invocation_unavailable
            .remove(&(adapter, action.id.clone()));
        let pending = PendingArgument {
            action: action.clone(),
            adapter,
            subject: subject.to_vec(),
            requirement: ArgumentRequirement::Secret(prompt),
        };
        self.interaction
            .layers
            .push_confirmation(pending, prompt.purpose.to_string());
    }

    /// What the top Layer is asking to be unlocked with, if it is.
    pub(crate) fn secret_prompt(&self) -> Option<SecretPrompt> {
        match self.interaction.layers.top().confirmation()?.0.requirement {
            ArgumentRequirement::Secret(prompt) => Some(prompt),
            _ => None,
        }
    }

    /// A refusal was of the text as it stood, so editing it clears the mark.
    pub(crate) fn forget_refusal(&mut self) {
        if let Some((pending, _)) = self.interaction.layers.top().confirmation()
            && self.awaits_text()
        {
            let key = (pending.adapter, pending.action.id.clone());
            self.invocation_unavailable.remove(&key);
        }
    }

    /// Invokes the action a requirement Layer holds, with what filled it.
    /// Typed text left blank fills nothing, so the action stays pending.
    pub(crate) fn invoke_pending(&mut self, pending: &PendingArgument) -> IntentOutcome {
        let typed = self
            .awaits_text()
            .then(|| self.interaction.layers.top().tail().buffer().to_string());
        let secret = matches!(pending.requirement, ArgumentRequirement::Secret(_));
        // Spaces alone are a blank name but may be a passphrase.
        if typed
            .as_ref()
            .is_some_and(|text| text.is_empty() || (!secret && text.trim().is_empty()))
        {
            return IntentOutcome::Continue;
        }
        let argument = typed.as_deref().map(|text| {
            if secret {
                Argument::Secret(text)
            } else {
                Argument::Text(text)
            }
        });
        self.invoke_action(&pending.action, pending.adapter, &pending.subject, argument)
    }

    /// Carries out an Action's declared Core effect (§11.1). Both a scope
    /// default and an action-layer card reach this one dispatch; Core reads
    /// the declaration, never the action id.
    pub(crate) fn dispatch_core_effect(
        &mut self,
        effect: CoreEffect,
        action: &Action,
        adapter: usize,
        subject: &[Item],
    ) -> IntentOutcome {
        match (effect, subject) {
            (CoreEffect::EnterContainer, [container]) => {
                self.record_choice(subject);
                self.enter_container(container);
                IntentOutcome::Continue
            }
            (CoreEffect::EnterContainer, _) => self.invoke_action(action, adapter, subject, None),
            (CoreEffect::PopLayer, _) => match self.interaction.layers.pop() {
                PopOutcome::Popped => {
                    self.evict_probe_cache();
                    IntentOutcome::Continue
                }
                PopOutcome::ExitedAtRoot => IntentOutcome::Exited,
            },
            (CoreEffect::Dismiss, _) => IntentOutcome::Exited,
            (CoreEffect::ApplyQuery, [item]) => {
                self.last_outcome = Some(
                    self.apply_query(item)
                        .map(|()| manifold_vocab::Outcome::Succeeded),
                );
                IntentOutcome::Continue
            }
            (CoreEffect::ApplyQuery, _) => self.invoke_action(action, adapter, subject, None),
            (CoreEffect::Pin, items) => {
                // Refused as a whole when the book cannot hold them all, so a
                // multiple selection is not half kept.
                let fresh = items
                    .iter()
                    .filter(|item| !self.pins.contains(&item.identity))
                    .count();
                self.last_outcome = Some(
                    if self.pins.items().len() + fresh > manifold_vocab::MAX_PINS {
                        Err(Unavailable::NotApplicable)
                    } else {
                        items.iter().for_each(|item| {
                            self.pins.pin(item);
                        });
                        Ok(manifold_vocab::Outcome::Succeeded)
                    },
                );
                self.offer_again(items);
                IntentOutcome::Continue
            }
            (CoreEffect::Unpin, items) => {
                items
                    .iter()
                    .for_each(|item| self.pins.unpin(&item.identity));
                self.last_outcome = Some(Ok(manifold_vocab::Outcome::Succeeded));
                self.offer_again(items);
                IntentOutcome::Continue
            }
            (CoreEffect::InvokePending, _) => {
                let Some((pending, _)) = self.interaction.layers.top().confirmation() else {
                    return self.invoke_action(action, adapter, subject, None);
                };
                let pending = pending.clone();
                self.invoke_pending(&pending)
            }
        }
    }

    /// The Action-layer half of `activate` (§4.2, §11): invokes whichever
    /// bid card the Cursor is on, against the fixed subject the Layer was
    /// pushed with (§4.4, §5.13) — never re-read from wherever the Layer
    /// beneath has since moved its own cursor to. An Action layer carries
    /// no Controls (§9.1), so unlike `activate_in_scope` there is no
    /// Control branch here — every card on this Layer is a bid Action.
    pub(crate) fn activate_bid_action(&mut self) -> IntentOutcome {
        let LayerKind::Item {
            subject,
            actions,
            action_authors,
            cursor,
            ..
        } = self.interaction.layers.top().kind()
        else {
            unreachable!(
                "activate_bid_action is only reached when the top Layer is an Action layer"
            );
        };

        if matches!(cursor.current(), Some(CardKey::Item(_))) {
            return self.activate_item_card();
        }
        let Some(CardKey::Action(action_id)) = cursor.current() else {
            return IntentOutcome::Continue;
        };
        let Some(action) = actions
            .iter()
            .find(|action| &action.id == action_id)
            .cloned()
        else {
            return IntentOutcome::Continue;
        };
        let subject_ids = subject.clone();
        let Some(adapter) = action_authors.get(&action.id).copied() else {
            return IntentOutcome::Continue;
        };
        if let Some(borrowed) = self.borrowed.get(&action.id) {
            let (action, subject) = (borrowed.action.clone(), borrowed.subject.clone());
            return self.dispatch_action(&action, adapter, &[subject]);
        }

        // The fixed subject is a set of `ItemId`s (§4.4, §5.13); the
        // `Item`s themselves live on the Scope layer beneath, which is
        // the same Layer this action Layer's subject was read from when
        // it was pushed (§9.1) — resolved fresh here rather than stored
        // on the Action layer a second time.
        let subject_items: Vec<Item> = self
            .interaction
            .layers
            .beneath_top()
            .map(|layer| {
                layer
                    .items()
                    .iter()
                    .filter(|item| subject_ids.contains(&item.identity))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        self.dispatch_action(&action, adapter, &subject_items)
    }

    /// Carries out `action` on `subject` (§4.2, §4.3, §11): reads
    /// `performer`, never `action.id`, to decide who can — Core's own
    /// state, or an Integrator reached outside the process. No
    /// `Performer::Core` effect reaches here today (`activate_in_scope`
    /// carries out `EnterContainer` directly, the one effect that
    /// exists, and it never falls through to this function for that
    /// case) — every other `Performer::Core` effect and every
    /// `Performer::Integrator` action lands here, and either way
    /// `last_outcome` is overwritten with what happened, success or not
    /// (§11.5: "availability is never silent").
    ///
    /// §6.1's second checkpoint lives here, immediately before
    /// `invoke_via_integrator` — the same premise `actions_for` already
    /// checked to offer this action in the first place, asked again
    /// rather than trusted from that first answer. A premise that no
    /// longer holds is reported as `Unavailable::NotApplicable` — the
    /// same reason a premise that never held at all would produce — and
    /// `invoke_via_integrator` is never reached, so this is distinct from
    /// whatever that function's own `Err` would mean: one says the
    /// action's precondition is gone, the other says carrying it out
    /// itself did not work.
    ///
    /// `invoke_via_integrator` now answers with one outcome *per request*
    /// (multi-item-subject task brief: "Adapters produce a list of
    /// requests") — `aggregate_outcome` folds that batch down to the
    /// single value `last_outcome` holds, deliberately without
    /// partial-failure semantics (see its own doc comment). `Ok(Outcome::SubjectGone)`
    /// is the one aggregate outcome Core reacts to structurally (§11's
    /// last paragraph, §5.13) — handed to `pop_layers_for_vanished_subject`
    /// with the whole original `subject`, unchanged: a batch that reaches
    /// `Ok` at all reached it because every request in it succeeded (see
    /// `aggregate_outcome`), so treating the whole fixed Subject as gone
    /// is correct here, not a guess. Core never learns *why* the subject
    /// is gone, only that it is.
    pub(crate) fn invoke_action(
        &mut self,
        action: &Action,
        adapter: usize,
        subject: &[Item],
        argument: Option<Argument<'_>>,
    ) -> IntentOutcome {
        // On a set whose Adapter makes one request for each member, each is
        // asked for by itself, so that its outcome is known to be its own.
        let each = self.acts_per_member(adapter, &action.id, subject, argument);
        let outcomes = match action.performer {
            // No second `Performer::Core` effect exists yet (§9.1's
            // `CoreEffect` is a closed set of one variant, carried out
            // directly above), so this is unreachable today rather than
            // a case this slice builds for — kept rather than `unwrap`,
            // since `performer` is a value this function receives, not
            // one it controls.
            Performer::Core(_) => vec![Err(Unavailable::NotApplicable)],
            Performer::Integrator => match self.fresh_premises(action) {
                Ok(()) if each => subject
                    .iter()
                    .flat_map(|item| {
                        let one = std::slice::from_ref(item);
                        self.invoke_via_integrator(adapter, &action.id, one, argument)
                    })
                    .collect(),
                Ok(()) => self.invoke_via_integrator(adapter, &action.id, subject, argument),
                Err(reason) => vec![Err(reason)],
            },
        };

        if each && outcomes.len() == subject.len() {
            let failed = outcomes.iter().filter(|outcome| outcome.is_err()).count();
            if failed > 0 && failed < outcomes.len() {
                return self.settle_partial(subject, outcomes);
            }
        }
        // Each member's own reason, where they are known apart.
        let reasons: Vec<Option<Unavailable>> = if each && outcomes.len() == subject.len() {
            outcomes.iter().map(|o| o.clone().err()).collect()
        } else {
            Vec::new()
        };
        let outcome = aggregate_outcome(outcomes);
        // Before the Layers unwind, while the listing it came from is there.
        if matches!(outcome, Ok(Outcome::Succeeded)) {
            self.record_choice(subject);
        }
        // The invocation may have changed what the premises asked about.
        self.evict_probe_cache();

        // The unwind rule: Layers pushed to construct this invocation —
        // an action Layer, and any Scope layers pushed above it while
        // resolving an argument (§11.3), including drill-in done while
        // browsing for one — pop once the invocation they exist to build
        // has completed successfully. Run *before* the `SubjectGone`
        // check below, on purpose: `unwind_invocation_layers` already
        // pops the action Layer whenever one was pushed (every path that
        // can produce `SubjectGone` goes through one), so by the time
        // `pop_layers_for_vanished_subject` looks at the top of the
        // stack, the Layer it exists to pop is usually already gone —
        // that call becomes a no-op rather than a second pop of the same
        // Layer. It still runs unconditionally on `SubjectGone`, because
        // it answers a different question than unwind does (see its own
        // doc comment): a Layer whose subject vanished but that was never
        // part of building *this* invocation is not something unwind
        // would ever remove.
        //
        // No unwind on `Err`: a failed invocation pops nothing, so the
        // Layers where it failed — the argument Layer, any drill-in done
        // while browsing for one — stay exactly as they were, in view,
        // ready to retry without being rebuilt from scratch. This matters
        // most for a destructive action: a failed delete must not read as
        // though it succeeded by dropping the person back to a listing.
        if outcome.is_ok() {
            self.unwind_invocation_layers();
        }

        if let Ok(Outcome::SubjectGone) = &outcome {
            self.evict_relations_for(subject);
            self.pop_layers_for_vanished_subject(subject);
        }

        // An action that already took an argument has nowhere to keep it
        // while a secret is asked for, and neither does a secret that did not
        // open anything: both are failures.
        let outcome = match outcome {
            Ok(Outcome::NeedsSecret(_)) if argument.is_some() => Err(Unavailable::Failed),
            other => other,
        };
        if let Ok(Outcome::NeedsSecret(prompt)) = outcome {
            self.ask_for_secret(prompt, action, adapter, subject);
            self.last_outcome = Some(outcome);
            return IntentOutcome::Continue;
        }

        self.last_outcome = Some(outcome);
        if let Some(Err(reason)) = &self.last_outcome {
            self.invocation_unavailable
                .insert((adapter, action.id.clone()), reason.clone());
            for (index, item) in subject.iter().enumerate() {
                let own = reasons.get(index).cloned().flatten();
                self.invocation_subject_unavailable
                    .insert(item.identity.clone(), own.unwrap_or_else(|| reason.clone()));
            }
        }
        match action.disposition {
            Disposition::Stay => IntentOutcome::Continue,
            Disposition::Dismiss => IntentOutcome::Exited,
            Disposition::DismissOnSuccess
                if self.last_outcome.as_ref().is_some_and(Result::is_ok) =>
            {
                IntentOutcome::Exited
            }
            Disposition::DismissOnSuccess => IntentOutcome::Continue,
        }
    }

    /// Whether `adapter` answers this set with one request for each member
    /// (§4.4). Zipping four files is one request and is not; deleting them is.
    fn acts_per_member(
        &self,
        adapter: usize,
        action_id: &ActionId,
        subject: &[Item],
        argument: Option<Argument<'_>>,
    ) -> bool {
        let Some(adapter) = self.adapters.get(adapter) else {
            return false;
        };
        subject.len() > 1
            && adapter.invoke(action_id, subject, argument).len() == subject.len()
            && subject.iter().all(|item| {
                adapter
                    .invoke(action_id, std::slice::from_ref(item), argument)
                    .len()
                    == 1
            })
    }

    /// Some members were acted on and some were not (§4.4, §11.5). The Layers
    /// unwind to the listing, what is gone leaves it, what failed says why on
    /// its own card, and only the failures stay selected, so that trying again
    /// does not repeat what already happened.
    fn settle_partial(
        &mut self,
        subject: &[Item],
        outcomes: Vec<Result<Outcome, Unavailable>>,
    ) -> IntentOutcome {
        let mut done = Vec::new();
        let mut gone = Vec::new();
        let mut first = None;
        for (item, outcome) in subject.iter().zip(outcomes) {
            match outcome {
                Ok(outcome) => {
                    if outcome == Outcome::SubjectGone {
                        gone.push(item.clone());
                    }
                    done.push(item.clone());
                }
                Err(reason) => {
                    first.get_or_insert_with(|| reason.clone());
                    self.invocation_subject_unavailable
                        .insert(item.identity.clone(), reason);
                }
            }
        }
        self.record_choice(&done);
        self.evict_probe_cache();
        self.unwind_invocation_layers();
        if !gone.is_empty() {
            self.evict_relations_for(&gone);
            self.pop_layers_for_vanished_subject(&gone);
        }
        let done: Vec<CardKey> = done
            .into_iter()
            .map(|item| CardKey::Item(item.identity))
            .collect();
        self.interaction.layers.deselect(&done);
        self.last_outcome = first.map(Err);
        IntentOutcome::Continue
    }

    /// Pops every Layer pushed to construct the invocation that just
    /// completed successfully (`invoke_action`'s own doc comment states
    /// the rule). Structural, not declared: no action opts in or out, and
    /// this never reads `action.id` or an Integrator's identity — it
    /// walks down from the top of the stack while a Layer is an action
    /// Layer, a confirmation Layer, or a Scope layer still carrying an
    /// argument resolution in progress (`Layer::pending_argument`, §11.3),
    /// and stops at the first Layer that is neither. That first Layer is,
    /// structurally, always the Layer the action was invoked from: an
    /// action Layer's subject is fixed at push time from the Layer
    /// beneath it (§4.4, §5.13), and every Scope layer pushed above it
    /// while resolving an argument carries the same fixed `pending`
    /// forward unchanged (`LayerStack::push_scope`'s own doc comment),
    /// so the chain from the action Layer to wherever browsing for the
    /// argument stopped is contiguous — nothing outside it ever carries a
    /// `pending`, and nothing inside it is ever anything but one of these
    /// construction kinds.
    ///
    /// A no-op when nothing was pushed to build this invocation — an
    /// action with no argument requirement, invoked directly from a Scope
    /// layer with no action Layer ever pushed for it — because the first
    /// Layer checked already fails the walk's own condition, matching
    /// "unwind to the Layer the action was invoked from" when that Layer
    /// is already the one on top.
    ///
    /// Evicts the probe cache and marks every Scope layer's captured
    /// result set stale (§6.2, §7.1) exactly when something actually
    /// popped — the same two side effects every other pop in this file
    /// carries out together, and needed here for the same reason as
    /// `pop_layers_for_vanished_subject`: the Layer landed on may have
    /// been the one a destructive action's subject was selected from, and
    /// its captured result set is what still shows the now-gone item
    /// until the next search replaces it.
    pub(crate) fn unwind_invocation_layers(&mut self) {
        let mut popped_any = false;
        loop {
            let top = self.interaction.layers.top();
            let is_invocation_construction = match top.kind() {
                LayerKind::Item { .. } => true,
                LayerKind::Scope { .. } => top.pending_argument().is_some(),
                LayerKind::Confirmation { .. } => true,
                LayerKind::Inspection { .. } => false,
            };
            if !is_invocation_construction {
                break;
            }
            match self.interaction.layers.pop() {
                PopOutcome::Popped => popped_any = true,
                // Unreachable: the root is always a Scope layer with no
                // argument resolution in progress (nothing ever assigns
                // one to it), so the walk's own condition above already
                // stops before `pop` could ever be asked to remove it.
                // Handled rather than assumed, since `pop`'s contract
                // already allows for it.
                PopOutcome::ExitedAtRoot => break,
            }
        }
        if popped_any {
            self.evict_probe_cache();
            self.interaction.layers.mark_scope_layers_stale();
        }
    }

    /// Reacts to an outcome reporting `subject` gone (§11's last
    /// paragraph, §5.13): pops every Layer whose fixed subject is that
    /// thing (`LayerStack::pop_layers_with_subject`) — the existing
    /// `pop`, never a second path to the same effect — then, only if
    /// something actually popped, marks every Scope layer's own captured
    /// set stale (`LayerStack::mark_scope_layers_stale`). The Layer
    /// `handle_intent` lands back on picks that up on the render it
    /// already takes next (§7.1's uncaused re-run: the Cursor reanchors
    /// by identity, the same machinery a live event already drives, not
    /// the typing case that resets to the top) — this function does not
    /// render or search anything itself, only marks what a Layer already
    /// holds as no longer trustworthy. A deeper Layer gets the same mark
    /// without being asked to re-query yet, since re-running the whole
    /// stack here would consult a Provider for Layers nobody has reached.
    ///
    /// Core reads only `subject`'s identities here — never the action
    /// that produced this outcome, and never anything Integrator-specific
    /// — which is what keeps this ignorant of *why* the subject vanished.
    ///
    /// **Answers a different question than `unwind_invocation_layers`,
    /// even though `invoke_action` calls both on the same `SubjectGone`
    /// outcome.** Unwind removes Layers that existed to build this
    /// invocation, by walking down from the top; this removes Layers
    /// *anywhere in the stack* whose fixed subject no longer exists, by
    /// checking each one's own recorded subject, regardless of whether it
    /// had anything to do with the invocation that just ran. In every
    /// case reachable today the two overlap — the only kind of Layer this
    /// function ever pops is an action Layer, and every path that can
    /// produce `SubjectGone` pushes one, so `unwind_invocation_layers`
    /// (called first, unconditionally on success) has already popped it
    /// by the time this runs. `pop_layers_with_subject` then finds no
    /// action Layer left on top whose subject matches and returns
    /// `false`, so this is a real no-op, not a second pop of the same
    /// Layer — kept anyway, because unwind's own walk stops at the first
    /// Layer that is not part of building the invocation, and nothing
    /// prevents a *different*, unrelated action Layer from sitting lower
    /// in the stack with the same subject once more than one can exist at
    /// once.
    pub(crate) fn pop_layers_for_vanished_subject(&mut self, subject: &[Item]) {
        let gone: BTreeSet<ItemId> = subject.iter().map(|item| item.identity.clone()).collect();
        if self.interaction.layers.pop_layers_with_subject(&gone) {
            self.evict_probe_cache();
            self.interaction.layers.mark_scope_layers_stale();
        }
    }

    /// Resolves an Integrator for `action_id` and carries out every
    /// request it produces (§4.2): asks every Adapter, in turn, whether
    /// it recognises `action_id` and can produce a (possibly empty) list
    /// of requests for it — the same "ask everyone, take the first
    /// answer" routing `commit_token_for` and `back_presentation_for`
    /// already use, because no Adapter names another role, and
    /// `actions_for`'s merge has already thrown away which Adapter's bid
    /// produced which `Action` (§4.3 dedicates that choice to the first
    /// Adapter seen, by design, and does not keep a second map back to
    /// it). The first Adapter whose list is *non-empty* wins, the same
    /// way `Option::find_map` chose the first `Some` before this took a
    /// list instead of one request.
    ///
    /// **How many requests come back is the answering Adapter's own
    /// decision, never Core's** (multi-item-subject task brief): deleting
    /// four files is four requests, zipping four files is one. Core does
    /// not ask why there are that many — it simply routes each one to
    /// whichever Integrator serves its kind and collects one outcome per
    /// request, in the same order, for `invoke_action`'s
    /// `aggregate_outcome` to fold.
    ///
    /// No Adapter answering with anything, or no Integrator declaring it
    /// serves a given request's kind, is `Unavailable::NotApplicable`
    /// either way (§11.5) — "no Integrator is bound for this" is a
    /// legitimate, permanent answer for a deployment that never binds one
    /// (§4.1), not a development-time placeholder. No Adapter answering
    /// at all is reported as one such outcome, not zero — `invoke_action`
    /// always has at least one outcome to fold, whether or not any
    /// request was ever produced.
    pub(crate) fn invoke_via_integrator(
        &self,
        adapter: usize,
        action_id: &ActionId,
        subject: &[Item],
        argument: Option<Argument<'_>>,
    ) -> Vec<Result<Outcome, Unavailable>> {
        let requests = self
            .adapters
            .get(adapter)
            .map(|adapter| adapter.invoke(action_id, subject, argument));

        let Some(requests) = requests.filter(|requests| !requests.is_empty()) else {
            return vec![Err(Unavailable::NotApplicable)];
        };

        requests
            .iter()
            .map(|request| match self.invoke_request(request)? {
                Outcome::Copy(text) => self.invoke_request(&InvocationRequest {
                    kind: RequestKind("text-copy".into()),
                    payload: Box::new(CopyTextRequest { text }),
                }),
                Outcome::OpenUrl(url) => self.invoke_request(&InvocationRequest {
                    kind: RequestKind("url-open".into()),
                    payload: Box::new(OpenUrlRequest { url }),
                }),
                outcome => Ok(outcome),
            })
            .collect()
    }

    fn invoke_request(&self, request: &InvocationRequest) -> Result<Outcome, Unavailable> {
        if self.registry.lookup_request_kind(&request.kind).is_err() {
            return Err(Unavailable::NotApplicable);
        }
        let integrator = self
            .integrators
            .iter()
            .find(|integrator| integrator.serves().contains(&request.kind))
            .ok_or(Unavailable::NotApplicable)?;
        match integrator.invoke(request)? {
            Outcome::ShownIn(applications) => {
                self.raise(applications);
                Ok(Outcome::Succeeded)
            }
            outcome => Ok(outcome),
        }
    }

    /// Brings forward the window an action's effect landed in (§11). Whether
    /// that works says nothing about whether the action did, so a session
    /// with nothing that manages windows, or none found, is left as it is.
    pub(crate) fn raise(&self, applications: Vec<String>) {
        let kind = RequestKind("application-raise".into());
        if let Some(integrator) = self
            .integrators
            .iter()
            .find(|integrator| integrator.serves().contains(&kind))
        {
            let _ = integrator.invoke(&InvocationRequest {
                kind,
                payload: Box::new(RaiseApplicationRequest { applications }),
            });
        }
    }

    /// §6.1's second checkpoint: every premise asked again of the world,
    /// never answered from what offering cached, since it may have changed in
    /// between. A premise that cannot be asked keeps its own reason (§11.5).
    fn fresh_premises(&mut self, action: &Action) -> Result<(), Unavailable> {
        for request in &action.premises {
            self.probe_cache.remove(request);
            if !self.probe(request)? {
                return Err(Unavailable::NotApplicable);
            }
        }
        Ok(())
    }

    pub(crate) fn check_premises(
        &mut self,
        action: &Action,
    ) -> Vec<(PremiseFailure, Result<bool, Unavailable>)> {
        action
            .premises
            .iter()
            .map(|request| (request.failure, self.probe(request)))
            .collect()
    }

    /// Answers `request` (§6.1, §6.2): a cached answer, if one exists and
    /// is still fresh under the serving Integrator's own declared policy,
    /// or a fresh probe — routed to whichever Integrator declares it in
    /// `probes()`, the same "ask every Integrator, take the first match"
    /// routing `invoke_via_integrator` uses for invocation. Never called
    /// except from a checkpoint that is actually deciding whether to
    /// offer or invoke something (§6.2: "nothing runs that has not been
    /// asked for") — there is no timer, no background task, and no other
    /// call site.
    ///
    /// `Err(Unavailable::NotApplicable)` when no Integrator declares this
    /// request at all — the same permanent, legitimate answer
    /// `invoke_via_integrator` gives for a deployment that never bound
    /// one (§4.1) — nothing is cached for that case, since there is
    /// nothing that could ever become fresh or stale about an Integrator
    /// that does not exist.
    pub(crate) fn probe(&mut self, request: &PremiseRequest) -> Result<bool, Unavailable> {
        if self.registry.lookup_request_kind(&request.kind).is_err() {
            return Err(Unavailable::NotApplicable);
        }
        let Some(index) = self
            .integrators
            .iter()
            .position(|integrator| integrator.probes().contains(&request.kind))
        else {
            return Err(Unavailable::NotApplicable);
        };

        let fresh_cached_answer = self.probe_cache.get(request).filter(|(_, checked_at)| {
            checked_at.elapsed() < self.integrators[index].probe_freshness(request.kind.clone())
        });
        if let Some((answer, _)) = fresh_cached_answer {
            return Ok(*answer);
        }

        let answer = self.integrators[index].probe(request)?;
        self.probe_cache
            .insert(request.clone(), (answer, Instant::now()));
        Ok(answer)
    }

    /// Drops every cached probe answer (§6.2): called whenever a Layer
    /// pops (`handle_intent`'s `Back` arm, `activate_control`'s
    /// `PopLayer` arm — the only two places `LayerStack::pop` is ever
    /// called), on the reasoning §6.2 states directly — a Layer is a
    /// reasonable point to consider its probe answers unlikely to be
    /// needed again. Keyed answers and this eviction are deliberately
    /// separate mechanisms: eviction here is wholesale, by pop event, not
    /// a lookup keyed on which Layer asked for which answer, because
    /// nothing about `probe_cache`'s key (the request itself) records
    /// which Layer produced it.
    pub(crate) fn evict_probe_cache(&mut self) {
        self.probe_cache.clear();
    }

    /// Activating the Control the Cursor is on (§3.3, §4.2, §9.1). Reads
    /// `self.controls()` — the same authoring Core does at render time —
    /// and the Cursor's `CardKey`, rather than assuming which Control it
    /// must be. Dispatch reads the Control's declared effect, never its id.
    pub(crate) fn activate_control(&mut self) -> IntentOutcome {
        let Some(CardKey::Control(id)) = self.interaction.layers.top().cursor().current().cloned()
        else {
            return IntentOutcome::Continue;
        };
        let Some(control) = self
            .visible_controls()
            .into_iter()
            .find(|control| control.id == id)
        else {
            return IntentOutcome::Continue;
        };

        match control.performer {
            Performer::Core(CoreEffect::PopLayer) => match self.interaction.layers.pop() {
                PopOutcome::Popped => {
                    self.evict_probe_cache();
                    IntentOutcome::Continue
                }
                // Unreachable in practice: Back is never authored onto
                // the root (§9.1), so popping the Layer it is on never
                // pops the root. Handled rather than assumed anyway,
                // since `pop`'s contract already allows for it.
                PopOutcome::ExitedAtRoot => IntentOutcome::Exited,
            },
            Performer::Core(CoreEffect::InvokePending) => {
                let Some((pending, _)) = self.interaction.layers.top().confirmation() else {
                    return IntentOutcome::Continue;
                };
                let pending = pending.clone();
                self.invoke_pending(&pending)
            }
            Performer::Core(CoreEffect::Dismiss) => IntentOutcome::Exited,
            _ => IntentOutcome::Continue,
        }
    }

    /// The Subject's default action, if its kind has one (§4.3, §4.4).
    /// `None` either because the Subject's kinds are not uniform (§4.4:
    /// "mixed kinds have no common kind, so there is no default") or
    /// because the one uniform kind has no Adapter claiming a default for
    /// it — both cases fall back to the action Layer the same way.
    ///
    /// Looked up from `actions_for`'s own merged, deduplicated bids
    /// rather than re-deriving the Action from the claiming Adapter
    /// directly: the default must be an action actually offered on this
    /// Subject, not merely one some Adapter would offer in isolation.
    pub(crate) fn default_action_for(&mut self, subject: &[Item]) -> Option<(usize, Action)> {
        let mut kinds = subject.iter().map(|item| item.kind.as_str());
        let first_kind = kinds.next()?;
        if kinds.any(|kind| kind != first_kind) {
            return None;
        }

        // Cloned rather than held as a borrow of `self.registry`: the
        // lookup's `&ActionId` would otherwise still be borrowed from
        // `self` across the `&mut self` call below, which premise
        // checking inside `actions_for` now needs (§6.1).
        let default_id = self.registry.lookup_default_action(first_kind)?.clone();
        self.offered_actions_for(subject)
            .into_iter()
            .find(|(_, action)| action.id == default_id)
    }

    /// The top Layer's suggested bindings, resolved (§9.5). Premises are
    /// checked once for the one standing subject, never per visible item
    /// (§11.2).
    pub(crate) fn shortcuts(&mut self) -> Vec<(Key, (usize, Action, Item))> {
        let subject = match self.interaction.layers.top().kind() {
            LayerKind::Scope { container, .. } => self
                .ask_author(container.as_ref(), |provider, container| {
                    provider.standing_subject(container)
                }),
            _ => None,
        };
        let offered = match &subject {
            Some(subject) => self.offered_actions_for(std::slice::from_ref(subject)),
            None => Vec::new(),
        };
        // What the person asked for is offered to the table first, so a
        // suggestion wanting the same key is the one that goes without.
        let (mut chosen, mut suggested) = (Vec::new(), Vec::new());
        for (adapter, action) in offered {
            let Some(subject) = subject.clone() else {
                break;
            };
            match self.key_overrides.get(&action.id) {
                Some(Some(key)) => chosen.push((*key, (adapter, action, subject))),
                Some(None) => {}
                None => {
                    if let Exposure::Shortcut(key) = action.exposure {
                        suggested.push((key, (adapter, action, subject)));
                    }
                }
            }
        }
        chosen.append(&mut suggested);
        self.bindings.assign(chosen)
    }

    pub(crate) fn invoke_shortcut(&mut self, key: Key) -> IntentOutcome {
        match self
            .shortcuts()
            .into_iter()
            .find(|(bound, _)| *bound == key)
        {
            Some((_, (adapter, action, subject))) if action.unavailable.is_none() => {
                self.dispatch_action(&action, adapter, &[subject])
            }
            _ => IntentOutcome::Continue,
        }
    }

    /// The actions of whatever folded into `subject`, each saying what it acts
    /// on. A sighting's default is left out: the card's own default stands for
    /// opening the thing.
    pub(crate) fn borrow_actions(&mut self, subject: &[Item]) -> Vec<Action> {
        self.borrowed.clear();
        let [leader] = subject else {
            return Vec::new();
        };
        let mut shown = Vec::new();
        // What the card already offers for itself is not offered again.
        let own: BTreeSet<ActionId> = self
            .offered_actions_for(subject)
            .into_iter()
            .map(|(_, action)| action.id)
            .collect();
        for sighting in self
            .folded
            .get(&leader.identity)
            .cloned()
            .unwrap_or_default()
        {
            let subject = std::slice::from_ref(&sighting);
            let default = self
                .default_action_for(subject)
                .map(|(_, action)| action.id);
            for (adapter, action) in self.offered_actions_for(subject) {
                if Some(&action.id) == default.as_ref() || own.contains(&action.id) {
                    continue;
                }
                let id = ActionId::from_str(&format!("sighting:{}", self.borrowed.len()));
                let mut card = action.clone();
                card.id = id.clone();
                card.label = format!("{} {}", card.label, sighting.kind.to_lowercase());
                shown.push(card);
                self.borrowed.insert(
                    id,
                    Borrowed {
                        adapter,
                        action,
                        subject: sighting.clone(),
                    },
                );
            }
        }
        shown
    }

    /// Which actions are offered on a Subject (§4.3, §4.4, and §11's
    /// first two action states — declared, offered; nothing here invokes
    /// anything). Every Adapter is consulted independently with the same
    /// subject slice and decides for itself whether it bids — each
    /// Adapter does its own facet intersection over every member (§4.4;
    /// `FileAdapter` and `ContainerAdapter` already do, via
    /// `subject.iter().all(...)`) — and Core does not order Adapters,
    /// does not prioritise one over another, and does not let one
    /// Adapter's result influence another's; it only merges what came
    /// back, deduplicating only repeated bids from the same Adapter for the
    /// same id. An id is an Adapter-declared action identity, not a global
    /// identity across independent capability offers (§4.3).
    ///
    /// The default action (§4.3: derived from a uniform kind) is not
    /// implemented here. Kind is still a placeholder string in the files
    /// Provider (see its own doc comment), so there is nothing real yet
    /// to derive a default from — this is a gap, noted rather than faked
    /// with a guess at what "the" default should be.
    ///
    /// §6.1's first checkpoint is the last step. A failed premise has the
    /// meaning its Adapter declared (§11.1): omit an action that is not
    /// relevant here, or retain an applicable action as unavailable. `&mut
    /// self` rather than `&self`, unlike the bidding loop above, because
    /// that check may probe an Integrator and cache the answer (§6.2) —
    /// bidding itself stays a pure, read-only fan-out.
    pub fn actions_for(&mut self, subject: &[Item]) -> Vec<Action> {
        self.offered_actions_for(subject)
            .into_iter()
            .map(|(_, action)| action)
            .collect()
    }

    /// Opens the subject's action Layer afresh, in place of the one it was
    /// invoked from, so that what changed is seen: an action that has just been
    /// done is no longer offered, and its opposite is. An action that stays and
    /// shows nothing looks like a key that did nothing.
    fn offer_again(&mut self, subject: &[Item]) {
        if matches!(
            self.interaction.layers.top().kind(),
            crate::LayerKind::Item { .. }
        ) {
            self.interaction.layers.pop();
        }
        let ids = subject.iter().map(|item| item.identity.clone()).collect();
        self.push_item_layer_for(ids, subject);
    }

    pub(crate) fn offered_actions_for(&mut self, subject: &[Item]) -> Vec<(usize, Action)> {
        let mut seen_offers = std::collections::BTreeSet::new();
        let mut merged = Vec::new();

        let pinned = subject
            .iter()
            .filter(|item| self.pins.contains(&item.identity))
            .count();
        for (adapter, adapter_impl) in self.adapters.iter().enumerate() {
            for action in adapter_impl.actions(subject) {
                // What is already kept is not offered keeping, and what is not
                // kept is not offered letting go (§5.10: not declared, since it
                // does not apply).
                let applies = match action.performer {
                    manifold_vocab::Performer::Core(manifold_vocab::CoreEffect::Pin) => {
                        pinned < subject.len()
                    }
                    manifold_vocab::Performer::Core(manifold_vocab::CoreEffect::Unpin) => {
                        pinned > 0
                    }
                    _ => true,
                };
                if applies && seen_offers.insert((adapter, action.id.clone())) {
                    merged.push((adapter, action));
                }
            }
        }

        merged
            .into_iter()
            .filter_map(|(adapter, mut action)| {
                let premises = self.check_premises(&action);
                if let Some(reason) = premises.iter().find_map(|(failure, result)| {
                    (*failure == PremiseFailure::Unavailable)
                        .then(|| {
                            result.clone().err().or_else(|| {
                                matches!(result, Ok(false)).then_some(Unavailable::NotApplicable)
                            })
                        })
                        .flatten()
                }) {
                    action.unavailable = Some(reason);
                    return Some((adapter, action));
                }
                premises
                    .iter()
                    .all(|(_, result)| matches!(result, Ok(true)))
                    .then_some((adapter, action))
            })
            .collect()
    }

    /// Promoted actions are selected by their Adapter declaration, then their
    /// own premise is offered once for the Item they act on (§6, §11.2).
    pub(crate) fn promoted_actions_for_visible_items(&mut self) -> Vec<layer::PromotedAction> {
        let items = self.interaction.layers.top().items().to_vec();
        let mut ids = BTreeSet::new();
        let mut promoted = Vec::new();
        for item in items {
            let promoted_ids: BTreeSet<_> = self
                .adapters
                .iter()
                .flat_map(|adapter| adapter.actions(std::slice::from_ref(&item)))
                .filter_map(|action| {
                    matches!(action.exposure, Exposure::SelectionViewSection(_))
                        .then_some(action.id)
                })
                .collect();
            if promoted_ids.is_empty() {
                continue;
            }
            for (adapter, action) in self.offered_actions_for(std::slice::from_ref(&item)) {
                if promoted_ids.contains(&action.id)
                    && let Exposure::SelectionViewSection(section) = action.exposure.clone()
                    && ids.insert(action.id.clone())
                {
                    promoted.push(layer::PromotedAction {
                        action,
                        adapter,
                        subject: item.clone(),
                        section,
                    });
                }
            }
        }
        promoted
    }
}

impl Core {
    /// Refresh a host-registered scope without moving a launcher's cursor.
    pub fn surface_items(&mut self) -> Vec<Item> {
        self.interaction.layers.top_mut().mark_stale();
        let _ = self.render();
        self.top_layer().items().to_vec()
    }

    /// Re-resolve the subject and its current bid, then use both ordinary
    /// premise checkpoints. A surface can never supply an invocation request.
    pub fn surface_invoke(
        &mut self,
        matches: impl Fn(&Item) -> bool,
        current: impl Fn(&Item) -> bool,
        id: &ActionId,
        argument: Option<Argument<'_>>,
        confirmed: bool,
    ) -> Result<Outcome, Unavailable> {
        let items = self.surface_items();
        let mut found = items.iter().filter(|i| matches(i));
        let item = found.next().ok_or(Unavailable::NotApplicable)?;
        if found.next().is_some() || !current(item) {
            return Err(Unavailable::NotApplicable);
        }
        let subject = std::slice::from_ref(item);
        let (adapter, action) = self
            .offered_actions_for(subject)
            .into_iter()
            .find(|(_, a)| &a.id == id && matches!(a.performer, Performer::Integrator))
            .ok_or(Unavailable::NotApplicable)?;
        if let Some(reason) = action.unavailable {
            return Err(reason);
        }
        match (&action.argument, argument, confirmed) {
            (None, None, false)
            | (Some(ArgumentRequirement::Confirmation), None, true)
            | (Some(ArgumentRequirement::Text { .. }), Some(Argument::Text(_)), false) => (),
            (
                Some(ArgumentRequirement::Selection { facets }),
                Some(Argument::Item(candidate)),
                false,
            ) if facets.is_subset(&candidate.facets) => (),
            _ => return Err(Unavailable::NotApplicable),
        }
        self.fresh_premises(&action)?;
        let mut outcomes = self.invoke_via_integrator(adapter, id, subject, argument);
        if outcomes.len() != 1 {
            return Err(Unavailable::Failed);
        }
        outcomes.remove(0)
    }
}
