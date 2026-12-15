//! Intents: typing, committing and navigating (§1.1, §12).

use super::*;

impl Core {
    /// Applies one `Intent` (§4) to the interaction state Core owns. The
    /// loop owner decides when to render and present the resulting state
    /// (§9.1).
    ///
    /// `Activate`, `ShowActions`, `Back`, `CursorDown`, `CursorUp`,
    /// `TextCursorRight`, `TextCursorLeft` and `Complete` are
    /// special-cased here rather than inside `Interaction::handle`,
    /// because each needs something that type does not have: `Activate`
    /// needs the Adapters, to bid actions for a pushed action Layer
    /// (§4.3), and now also needs to read a Control's own declaration
    /// when the Cursor is on one (§3.3, §4.2); `ShowActions` needs the
    /// same bidding, to push the same kind of action Layer directly
    /// (§4.4, §9.1, §11.2) rather than only as `Activate`'s fallback;
    /// `Back` needs to report exit-at-root to its caller (§9.1) rather
    /// than silently doing nothing; `CursorDown` and `CursorUp` need the
    /// Controls Core authors (§4.2, §9.1) prepended ahead of the Layer's
    /// own cards before the Cursor moves, and only Core can ask a
    /// Provider whether it owns the destination Back would return to;
    /// `TextCursorRight` and `TextCursorLeft` need the Adapters and
    /// Providers `advance` and `retreat` read at the tail's boundary
    /// (§1.1, amended — see their own doc comments), the same dependency
    /// `Activate`'s container-entering arm already has; `Complete` is
    /// listed here on the same footing, even though `complete` itself
    /// needs nothing beyond `Entry::commit_pending_completion` — every
    /// other key that crosses this boundary is decided here, not split
    /// between the two places by how much each one happens to need.
    /// Every other `Intent` is unaffected by any of this, so it still
    /// goes straight through to `Interaction::handle`.
    pub fn handle_intent(&mut self, intent: Intent) -> IntentOutcome {
        let query_before = matches!(
            intent,
            Intent::Insert(_) | Intent::DeleteBackward | Intent::Complete
        )
        .then(|| {
            let layers = &self.interaction.layers;
            (layers.depth(), layers.top().tail().buffer().to_string())
        });
        let outcome = match intent {
            Intent::PointAt(key) => {
                if self.presented_cards.iter().any(|card| card.key == key) {
                    self.interaction.layers.top_mut().cursor_mut().place(key);
                }
                IntentOutcome::Continue
            }
            Intent::On { card, then } => {
                if !self.presented_cards.iter().any(|shown| shown.key == card) {
                    return IntentOutcome::Continue;
                }
                self.interaction.layers.top_mut().cursor_mut().place(card);
                return self.handle_intent(*then);
            }
            Intent::Activate => self.activate(),
            Intent::Shortcut(key) => self.invoke_shortcut(key),
            Intent::ShowActions => self.show_actions(),
            // The floor is the root of this session: Escape there leaves.
            Intent::Back if self.interaction.layers.depth() <= self.floor && self.floor > 1 => {
                IntentOutcome::Exited
            }
            Intent::Back => match self.interaction.layers.pop() {
                PopOutcome::Popped => {
                    self.evict_probe_cache();
                    IntentOutcome::Continue
                }
                PopOutcome::ExitedAtRoot => IntentOutcome::Exited,
            },
            Intent::CursorDown => {
                match self.suggestion_keys() {
                    Some(keys) => self
                        .interaction
                        .layers
                        .top_mut()
                        .cursor_mut()
                        .move_down(&keys),
                    None => {
                        let leading = self.control_keys();
                        let trailing = self.fallback_keys();
                        self.interaction
                            .layers
                            .move_down_between(&leading, &trailing);
                    }
                }
                IntentOutcome::Continue
            }
            Intent::CursorUp => {
                match self.suggestion_keys() {
                    Some(keys) => self
                        .interaction
                        .layers
                        .top_mut()
                        .cursor_mut()
                        .move_up(&keys),
                    None => {
                        let leading = self.control_keys();
                        let trailing = self.fallback_keys();
                        self.interaction.layers.move_up_between(&leading, &trailing);
                    }
                }
                IntentOutcome::Continue
            }
            Intent::CursorNext | Intent::CursorPrevious => {
                let delta = if intent == Intent::CursorNext { 1 } else { -1 };
                match self.suggestion_keys() {
                    Some(keys) => {
                        let cursor = self.interaction.layers.top_mut().cursor_mut();
                        if delta > 0 {
                            cursor.cycle_down(&keys);
                        } else {
                            cursor.cycle_up(&keys);
                        }
                    }
                    None => {
                        let leading = self.control_keys();
                        let trailing = self.fallback_keys();
                        self.interaction
                            .layers
                            .cycle_between(&leading, &trailing, delta);
                    }
                }
                IntentOutcome::Continue
            }
            Intent::TextCursorRight => self.advance(),
            Intent::TextCursorLeft => self.retreat(),
            Intent::Complete => self.complete(),
            Intent::Insert(character) => {
                self.forget_refusal();
                self.insert(character)
            }
            Intent::DeleteBackward => {
                self.forget_refusal();
                self.delete_backward()
            }
            _ => {
                self.interaction.handle(intent);
                IntentOutcome::Continue
            }
        };

        // Returning to a Layer is not editing it: the one beneath keeps the
        // Cursor it was left with, as it does after Escape.
        self.query_changed |= query_before.is_some_and(|(depth, before)| {
            let layers = &self.interaction.layers;
            layers.depth() >= depth && before != layers.top().tail().buffer()
        });

        outcome
    }

    /// Typing, plus the way it commits without Tab (§12): a space closing an
    /// expression that already denotes exactly one Modifier.
    pub(crate) fn insert(&mut self, character: char) -> IntentOutcome {
        if character == ' '
            && matches!(
                self.interaction.layers.top().kind(),
                LayerKind::Scope { .. }
            )
            && let Some((modifier, rest)) = self.closed_modifier()
        {
            let awaiting = Self::awaits_value(&modifier);
            let outcome = self.commit_modifier(modifier);
            // Search text typed before the expression is still wanted.
            if !awaiting && !rest.is_empty() {
                self.interaction
                    .layers
                    .top_mut()
                    .tail_mut()
                    .set_buffer(&format!("{rest} "));
            }
            return outcome;
        }
        self.interaction.handle(Intent::Insert(character));
        IntentOutcome::Continue
    }

    /// The Modifier a space typed now would close, with the rest of the tail.
    /// Only at the end of the tail, and only when the token is a full label
    /// naming one card: ambiguous text stays a candidate (§12.3).
    pub(crate) fn closed_modifier(&self) -> Option<(Modifier, String)> {
        let tail = self.interaction.layers.top().tail();
        let buffer = tail.buffer();
        if tail.text_cursor() != buffer.len() || buffer.ends_with(char::is_whitespace) {
            return None;
        }
        let (range, token) = sigil::token_ranges(buffer).last()?;
        let expansion = self.expansion(token);
        let label = expansion.as_deref().unwrap_or(token);
        let mut exact: Vec<_> = self
            .modifier_candidates(token)
            .or_else(|| self.scope_candidates(token))?
            .into_iter()
            .filter(|candidate| candidate.label == label)
            .collect();
        exact.dedup_by(|a, b| a.id == b.id);
        match exact.as_slice() {
            [modifier] => Some((modifier.clone(), buffer[..range.start].trim().to_string())),
            _ => None,
        }
    }

    /// Backspace deletes what is behind the text cursor. With an empty tail
    /// that is the last commitment, whether a Modifier, a container or an
    /// action menu, so the Layer beneath returns as it was left (§1, §12).
    /// At the root there is none, and Backspace never exits.
    pub(crate) fn delete_backward(&mut self) -> IntentOutcome {
        let layers = &self.interaction.layers;
        let behind_is_a_layer =
            layers.top().tail().buffer().is_empty() && layers.depth() > self.floor.max(1);
        if !behind_is_a_layer {
            self.interaction.handle(Intent::DeleteBackward);
        } else if matches!(self.interaction.layers.pop(), PopOutcome::Popped) {
            self.evict_probe_cache();
        }
        IntentOutcome::Continue
    }

    /// Dispatches `Activate` by what kind of Layer is on top (§9.1):
    /// a Scope layer resolves the Subject's default action or opens an
    /// action Layer (§4.3, §4.4); an Action layer invokes whichever bid
    /// card the Cursor is on (§4.2, §11). Confirmation and Inspection are
    /// not constructed in this slice (argument resolution and inspection
    /// do not exist yet), so there is nothing for `Activate` to mean
    /// there either.
    pub(crate) fn activate(&mut self) -> IntentOutcome {
        match self.interaction.layers.top().kind() {
            LayerKind::Scope { .. } => self.activate_in_scope(),
            LayerKind::Item { .. } => self.activate_bid_action(),
            LayerKind::Confirmation { .. } => self.activate_control(),
            LayerKind::Inspection { .. } => IntentOutcome::Continue,
        }
    }

    /// The Scope-layer half of `activate` (§4.3, §4.4): resolves the
    /// Subject's default action if its kind has one, or pushes an action
    /// Layer if it does not.
    ///
    /// The Subject is read from the Scope layer *before* either branch
    /// (§5.13: an action Layer's subject is fixed at the moment it is
    /// pushed, from the Layer beneath), and the `Item`s a Subject's
    /// `ItemId`s name come from that same Scope layer's own result set
    /// (§9.1) — never re-searched and never handed in by a caller.
    pub(crate) fn activate_in_scope(&mut self) -> IntentOutcome {
        // Activation is uniform across Items, Actions and Controls
        // (§3.3, §4.2): whatever the Cursor is on declares what
        // activating it does, and Core dispatches on that declaration
        // rather than on which role produced the card. A Control card
        // takes this branch instead of falling into the Item-subject
        // logic below, which only ever knows how to read `ItemId`s.
        if matches!(
            self.interaction.layers.top().cursor().current(),
            Some(CardKey::Control(_))
        ) {
            return self.activate_control();
        }

        if let Some(modifier) = self.modifier_under_cursor() {
            return self.commit_modifier(modifier);
        }
        if self.commit_fallback() {
            return IntentOutcome::Continue;
        }

        if let Some(CardKey::Action(action_id)) = self.interaction.layers.top().cursor().current() {
            let Some(promoted) = self
                .interaction
                .layers
                .top()
                .promoted_actions()
                .iter()
                .find(|promoted| &promoted.action.id == action_id)
                .cloned()
            else {
                return IntentOutcome::Continue;
            };
            return self.dispatch_action(&promoted.action, promoted.adapter, &[promoted.subject]);
        }

        // §11.3, §1.1: on a Layer pushed to resolve a pending action's
        // requirement, this is what Enter resolves to — not a new
        // meaning, the same "act on the thing under the cursor" Enter
        // always means, applied to a context where the thing to do with
        // a candidate is supply it as the argument. This is checked
        // before the default-action logic below, so a candidate's own
        // kind (e.g. a directory affording Enter-to-drill-in) never gets
        // a say here: picking is the only thing Enter does on this kind
        // of Layer until Left/Right gain stack semantics (a separate,
        // not-yet-built task) give drilling in its own binding.
        if let Some(pending) = self.interaction.layers.top().pending_argument().cloned() {
            return self.pick_argument(&pending);
        }

        self.activate_item_card()
    }

    /// Enter on an Item card, wherever it is shown: its default action if its
    /// kind has one, else its own Layer (§4.4). One rule for a listing's card
    /// and for a card among another Item's related ones, so neither is special.
    pub(crate) fn activate_item_card(&mut self) -> IntentOutcome {
        let Some((subject_ids, subject_items)) = self.item_subject_on_top() else {
            return IntentOutcome::Continue;
        };

        if let Some((adapter, action)) = self.default_action_for(&subject_items) {
            return self.dispatch_action(&action, adapter, &subject_items);
        }

        self.push_item_layer_for(subject_ids, &subject_items);
        IntentOutcome::Continue
    }

    /// Right (§1.1, amended): moves the text cursor if there is text to
    /// its right, exactly as before. At the end of the tail it commits
    /// the card under the cursor and advances to whatever comes next —
    /// the movement §12.3 describes as "the Entry and the Layer stack are
    /// two renderings of one state" made literal: advancing through text
    /// and advancing through the stack are the same act, so this is the
    /// one place both are decided, on the same terms `activate_in_scope`
    /// already decides them for Enter.
    ///
    /// Meaningful only on a Scope layer with the Cursor on an Item — a
    /// Control has nothing to drill into, an Action layer's cards are not
    /// containers, and Confirmation/Inspection are not built. **Reached
    /// the same way regardless of a pending argument resolution (§11.3):**
    /// unlike `activate_in_scope`, this does not check
    /// `pending_argument` first, because Right's meaning does not change
    /// on that kind of Layer — only Enter's does (it picks there instead
    /// of drilling). This is what restores drilling on an
    /// argument-resolution Layer without giving Right a second meaning.
    ///
    /// On a container the Subject's default action supplies
    /// (`enter_container`, shared with `activate_in_scope`'s Enter path).
    /// On a leaf — no default action, or one that is not
    /// `CoreEffect::EnterContainer` — §12.3's next position would be the
    /// action position, which is not built (task constraint), so this
    /// commits nothing and simply stops: the key press is consumed, nothing
    /// about the Layer stack or the tail changes. Left undoes exactly the
    /// container case (`retreat`); there is nothing for it to undo in the
    /// leaf case because nothing happened.
    #[allow(clippy::collapsible_if)]
    pub(crate) fn advance(&mut self) -> IntentOutcome {
        let tail = self.interaction.layers.top().tail();
        if tail.text_cursor() < tail.buffer().len() {
            self.interaction.layers.top_mut().tail_mut().move_right();
            return IntentOutcome::Continue;
        }

        if !matches!(
            self.interaction.layers.top().kind(),
            LayerKind::Scope { .. }
        ) {
            return IntentOutcome::Continue;
        }
        if matches!(
            self.interaction.layers.top().cursor().current(),
            Some(CardKey::Control(_))
        ) {
            return IntentOutcome::Continue;
        }
        if self.commit_fallback() {
            return IntentOutcome::Continue;
        }

        let Some((_, subject_items)) = self.item_subject_on_top() else {
            return IntentOutcome::Continue;
        };

        if let Some((_, action)) = self.default_action_for(&subject_items) {
            if let (Performer::Core(CoreEffect::EnterContainer), [container]) =
                (action.performer, subject_items.as_slice())
            {
                self.enter_container(container);
            }
            // A leaf whose default action is something other than
            // `EnterContainer` has nowhere for this to attach either
            // (see the doc comment above) — falls through with nothing
            // changed, the same as no default action at all.
        }

        IntentOutcome::Continue
    }

    /// Left (§1.1, amended): moves the text cursor if there is text to
    /// its left, exactly as before. At the start of the tail it retreats
    /// — the exact inverse of `advance`'s container arm, in one press
    /// rather than an uncommit-then-delete pair (§1.1: "a half-committed
    /// token is a state §12.3's one-state claim has no room for"). What
    /// makes this the inverse rather than a second, separate pop:
    /// `LayerStack::pop` already discards the popped Layer's own tail and
    /// `committed_token` together with the rest of it, so popping is
    /// simultaneously "remove the last committed token" and "restore the
    /// Layer beneath exactly as it was left" — nothing here has to
    /// reconstruct either half.
    ///
    /// A Layer with nothing committed onto it — the root, an Action
    /// layer, a Layer pushed to resolve a pending argument via
    /// `dispatch_action` rather than by drilling — has no token to
    /// retreat through (`Layer::committed_token` reads `None` for all of
    /// these), so this is an honest no-op there, the same honesty
    /// `Entry::delete_backward` already has at an empty tail. Escape
    /// still pops any of these unconditionally (§9.1) — this is a second,
    /// narrower route to the same pop, not a replacement for it.
    pub(crate) fn retreat(&mut self) -> IntentOutcome {
        let tail = self.interaction.layers.top().tail();
        if tail.text_cursor() > 0 {
            self.interaction.layers.top_mut().tail_mut().move_left();
            return IntentOutcome::Continue;
        }

        // What the session was opened as is not taken off (§8, `begin`).
        if self.interaction.layers.top().committed_token().is_none()
            || self.interaction.layers.depth() <= self.floor.max(1)
        {
            return IntentOutcome::Continue;
        }

        match self.interaction.layers.pop() {
            PopOutcome::Popped => self.evict_probe_cache(),
            // Unreachable: a Layer carrying a committed token is never
            // the root (§9.1 — the root has no container binding, so
            // `committed_token` reads `None` there too, which the check
            // above already returned on). Handled rather than assumed,
            // since `pop`'s own contract already allows for it.
            PopOutcome::ExitedAtRoot => {}
        }
        IntentOutcome::Continue
    }

    /// Tab (§12): accepts the pending completion and commits the Cursor's
    /// card in one press. Its activation path is the same one Enter uses,
    /// so a container drills in while a leaf advances to its action
    /// position; completion is assisted entry to the same resolved state,
    /// not a second route to it. Right deliberately remains separate:
    /// §1.1 gives it text-cursor movement before its tail-boundary
    /// behavior, while Tab's one meaning is completion.
    pub(crate) fn complete(&mut self) -> IntentOutcome {
        if self.awaits_text() {
            return IntentOutcome::Continue;
        }
        let modifier = self
            .modifier_under_cursor()
            .or_else(|| self.current_modifier_candidate())
            .or_else(|| self.current_scope_candidate());
        if let Some(modifier) = modifier {
            return self.commit_modifier(modifier);
        }
        let tail_before = self.interaction.layers.top().tail().buffer().to_string();
        let depth_before = self.interaction.layers.depth();
        self.interaction
            .layers
            .top_mut()
            .tail_mut()
            .commit_pending_completion();
        let outcome = if self.tab_commits_item_subject() {
            self.commit_item_subject()
        } else {
            self.activate()
        };
        if self.interaction.layers.depth() > depth_before {
            self.interaction
                .layers
                .beneath_top_mut()
                .expect("a deeper stack always has a Layer beneath the top")
                .tail_mut()
                .set_buffer(&tail_before);
        }
        outcome
    }

    /// Whether Tab on the Cursor's card commits an Item as the subject (§12.4)
    /// rather than doing what Enter does. Any Layer showing Items, wherever they
    /// came from — a listing or another Item's related cards alike. Choosing an
    /// argument (§11.3) is still Enter's act, and a Control or Modifier card has
    /// no item identity to commit.
    pub(crate) fn tab_commits_item_subject(&self) -> bool {
        let top = self.interaction.layers.top();
        matches!(top.kind(), LayerKind::Scope { .. } | LayerKind::Item { .. })
            && top.pending_argument().is_none()
            && matches!(top.cursor().current(), Some(CardKey::Item(_)))
    }

    /// Tab on an Item (§12.4): commit it as a chip and open its Layer, the
    /// same flow §11.3 reaches from the Entry — a subject, then its actions.
    /// Unlike Enter this never runs the default action: committing a subject
    /// is choosing *what*, and the default action is a shortcut past choosing
    /// *how*. A container is the exception, since entering it is its own
    /// commitment (§8.2) and has a chip of its own.
    pub(crate) fn commit_item_subject(&mut self) -> IntentOutcome {
        let Some((subject_ids, subject_items)) = self.item_subject_on_top() else {
            return IntentOutcome::Continue;
        };
        if let Some((_, action)) = self.default_action_for(&subject_items)
            && let (Performer::Core(CoreEffect::EnterContainer), [container]) =
                (action.performer, subject_items.as_slice())
        {
            self.enter_container(container);
            return IntentOutcome::Continue;
        }
        self.push_item_layer_for(subject_ids, &subject_items);
        IntentOutcome::Continue
    }

    /// Commits either a request or Core scope Modifier through the single
    /// Modifier Layer push (§10.1, §12.3). Both Tab and activation reach
    /// here so the card's activation cannot diverge from completion.
    pub(crate) fn commit_modifier(&mut self, modifier: Modifier) -> IntentOutcome {
        if let Some(alias) = self
            .query_aliases
            .iter()
            .find(|a| a.token.id == modifier.id)
        {
            let (scope, qualifier) = (alias.scope.clone(), alias.qualifier.clone());
            if alias.from.is_some() {
                self.interaction.layers.pop();
                self.evict_probe_cache();
            }
            self.commit_modifier(scope);
            return self.commit_modifier(qualifier);
        }
        // Choosing `#size` is choosing to give it a value: open the parenthesis
        // and keep typing, as an Entry would be typed. Nothing is committed
        // until there is a value to commit (§12, §11.3).
        if Self::awaits_value(&modifier) {
            let tail = self.interaction.layers.top().tail().buffer().to_string();
            let cursor = self.interaction.layers.top().tail().text_cursor();
            if let Some((range, _)) = sigil::token_ranges(&tail)
                .find(|(range, _)| range.contains(&cursor) || range.end == cursor)
            {
                let opened = format!("{}{}(", &tail[..range.start], modifier.label);
                self.interaction
                    .layers
                    .top_mut()
                    .tail_mut()
                    .set_buffer(&format!("{opened}{}", &tail[range.end..]));
            }
            return IntentOutcome::Continue;
        }
        // The chip stands for what was committed; the text is what was typed.
        // Completing the tail before the push would leave the completed word
        // behind it, so going back would show `#history` where `#h` was typed.
        // Popping must return the Layer exactly as it was left (§12), so the
        // typed text is kept and put back beneath the new Layer.
        let typed = self.interaction.layers.top().tail().buffer().to_string();
        let pending = self.interaction.layers.top().pending_argument().cloned();
        // A scope is its domain's own glyph and name, as its card shows it,
        // not the `@` it is typed with; anything else says what it declared.
        let (glyph, label, kind) = match self.scope_cards.get(&modifier.id) {
            Some(card) => (
                card.glyph.clone(),
                card.name.clone(),
                CommittedTokenKind::Scope,
            ),
            None => (
                modifier.glyph.clone(),
                modifier.name().to_string(),
                CommittedTokenKind::Modifier,
            ),
        };
        self.interaction.layers.push_scope_with_token(
            CommittedToken {
                key: CardKey::Modifier(modifier.id),
                label,
                glyph,
                kind,
            },
            pending,
        );
        self.interaction
            .layers
            .beneath_top_mut()
            .expect("a push leaves the Layer it came from beneath the top")
            .tail_mut()
            .set_buffer(&typed);
        IntentOutcome::Continue
    }

    /// Enters `container` (§8.2, §9.1's `CoreEffect::EnterContainer`):
    /// commits its token and pushes a Scope layer bound to it, carrying
    /// forward whatever pending argument resolution (§11.3) the Layer
    /// being left was carrying. Shared by `activate_in_scope`'s
    /// Enter-driven path and `advance`'s Right-driven path so drilling
    /// has exactly one implementation regardless of which key reached it
    /// (§12.3: the Entry and the Layer stack are one state).
    pub(crate) fn enter_container(&mut self, container: &Item) {
        // §12.3, §12.4: entering a container commits a token, in
        // lockstep with the push below — never one without the other.
        // Asked here, at the moment of the push, not precomputed for
        // every item a search returns (§1.2, and the Provider trait's
        // own doc comment on `commit`).
        let committed_token = self.commit_token_for(container);
        let pending = self.interaction.layers.top().pending_argument().cloned();
        self.interaction
            .layers
            .push_scope(container.clone(), committed_token, pending);
    }

    /// Asks whichever Provider emitted `item` how it commits into the
    /// Entry (§12.3, §12.4) — the same shape as `children_of`: Core hands
    /// the item back to its emitter and asks a question only the emitter
    /// can answer, routed by provenance rather than assumed from shape.
    /// `None` if no Provider claims `item` or the one that does declines
    /// to commit it; either way the caller proceeds without a token
    /// rather than treating the absence as an error.
    pub(crate) fn commit_token_for(&self, item: &Item) -> Option<CommittedToken> {
        self.providers
            .iter()
            .find_map(|provider| provider.commit(item))
    }

    /// Refreshes §12.2's ghost text from the rendered card under the real
    /// Cursor. The read is deliberately after every Layer kind has built
    /// its `PresentedCard`s: a card's primary, not its role, determines
    /// whether it extends the tail. There is still no candidate set,
    /// ranking, or ambiguity resolution; moving the Cursor is the whole
    /// mechanism for previewing a different card.
    pub(crate) fn refresh_pending_completion(&mut self) {
        let tail = self.interaction.layers.top().tail().buffer().to_string();
        let cursor = self.interaction.layers.top().tail().text_cursor();
        let range = completion_token_range(&tail, cursor);
        let token = &tail[range.clone()];
        // What the Cursor's card would type. A scope's card reads as its name
        // ("Applications") and keeps the `@apps` that is typed beneath it, so
        // for a Modifier the typed form is its label, not its primary.
        let typed_form = self
            .presented_cards
            .iter()
            .find(|card| card.cursor)
            .filter(|_| !self.awaits_text())
            .map(|card| match &card.key {
                CardKey::Modifier(id) => self
                    .suggestions()
                    .and_then(|found| found.into_iter().find(|modifier| modifier.id == *id))
                    .map_or_else(|| card.spec.primary.clone(), |modifier| modifier.label),
                _ => card.spec.primary.clone(),
            });
        let pending_completion = typed_form
            .filter(|primary| completion_candidate_matches(primary, token))
            .map(|primary| PendingCompletion {
                candidate: primary,
                range,
            });
        self.interaction
            .layers
            .top_mut()
            .tail_mut()
            .set_pending_completion(pending_completion);
    }
}
