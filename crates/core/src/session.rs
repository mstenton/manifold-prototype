//! Session: what a Core is attached to, what it remembers of the user's choices, and the read-only views of its state.

use super::*;

impl Core {
    /// Attaches the session to the window it was invoked from (§8.3). Called
    /// before the first render by an invocation that asks for it. With no
    /// window, or no window manager to say, the session is unattached.
    pub fn use_pins(&mut self, book: manifold_vocab::PinBook) {
        self.pins = book;
    }

    pub fn attach(&mut self) {
        let source = SourceRouter {
            integrators: Arc::clone(&self.integrators),
        };
        let request = SourceRequest {
            kind: RequestKind("attachment".into()),
            payload: Box::new(AttachmentRequest),
        };
        self.attachment = source
            .source(&request)
            .ok()
            .and_then(|response| response.payload.downcast::<Option<Attachment>>().ok())
            .and_then(|window| *window);
        if let Some(window) = &self.attachment {
            self.rooted = self
                .providers
                .iter()
                .position(|provider| provider.attach(window, &source));
        }
    }

    /// The `@name` that addresses the one Provider this session has, if it
    /// has exactly one and that Provider has a scope: what it is a mode of.
    pub fn sole_scope(&self) -> Option<String> {
        match (self.providers.len(), self.scope_modifiers.as_slice()) {
            (1, [(_, modifier)]) => Some(modifier.label.clone()),
            _ => None,
        }
    }

    /// Starts the session with an expression already committed, as if each
    /// of its tokens were typed and completed (`@files #hidden`). A token
    /// that does not commit (nothing offers it, or its Provider is not
    /// loaded) ends it there and is dropped, so a stale invocation opens
    /// plainly and never activates whatever the Cursor happens to be on.
    ///
    /// What it commits is pinned: this is the mode the session was opened
    /// as, so Escape beneath it exits and Backspace does not take it off.
    pub fn begin(&mut self, expression: &str) {
        for token in expression.split_whitespace() {
            let before = self.committed_tokens().len();
            let _ = self.set_buffer(token);
            self.handle_intent(Intent::Complete);
            if self.committed_tokens().len() == before {
                let _ = self.set_buffer("");
                break;
            }
        }
        self.floor = self.interaction.layers.depth();
        self.pinned = self.committed_tokens().len();
    }

    /// Returns this Core to the state `new` made it, for the next person to ask:
    /// what is typed, committed, selected and shown is gone, and so is what the
    /// last session held live (its leases are released).
    ///
    /// What was *learned* stays, because that is what a Core that outlives one
    /// session is for: the relations, attributes and pictures already resolved,
    /// the premise answers that have not yet expired, and whatever the Providers
    /// have indexed. Nothing the user did leaks across: not the Entry, the Layer
    /// stack, a pinned mode, the window attached to, or a pending answer.
    pub fn reset_session(&mut self) {
        self.interaction = Interaction::new();
        self.floor = 1;
        self.pinned = 0;
        self.attachment = None;
        self.rooted = None;
        self.last_outcome = None;
        if let Some(usage) = &mut self.usage {
            usage.refresh();
        }
        for integrator in self.integrators.iter() {
            integrator.end_launch();
        }
        for provider in &mut self.providers {
            provider.end_launch();
        }
        self.masked_tail.clear();
        self.invocation_unavailable.clear();
        self.invocation_subject_unavailable.clear();
        self.search_unavailable.clear();
        self.awaiting.clear();
        self.busy = None;
        self.folded.clear();
        self.borrowed.clear();
        self.presented_cards.clear();
        self.presented_sections.clear();
        self.presented_card_sections.clear();
        self.presented_panel = None;
        self.presented_hints.clear();
        self.presented_placeholder = None;
        self.presented_tokens.clear();
        self.searching = false;
        self.query_changed = false;
        self.pending_picture = None;
        self.bound_values.clear();
        self.live_rerun_due.clear();
        self.live_rerun_last.clear();
        self.live_rerun_authors.clear();
        self.reminded = false;
        // Not `visibility = default` alone: the leases it held must be let go.
        self.visibility = VisibilityReport::default();
        self.release_leases();
    }

    pub fn attachment(&self) -> Option<&Attachment> {
        self.attachment.as_ref()
    }

    /// Keeps the usage record at `path` (§10.6).
    pub fn record_usage_in(&mut self, path: std::path::PathBuf) {
        self.usage = Some(usage::Usage::new(path));
    }

    /// Records a choice of things a result list offered, with what had been
    /// typed to reach them.
    pub(crate) fn record_choice(&self, subject: &[Item]) {
        let Some(usage) = &self.usage else { return };
        for item in subject {
            let Some((author, typed)) = self.interaction.layers.listing_of(&item.identity) else {
                continue;
            };
            if let Some(domain) = &self.domains[author]
                && let Some(key) = self.providers[author].usage_key(item)
            {
                // Words that narrow the request name nothing.
                let typed: Vec<&str> = typed
                    .split_whitespace()
                    .filter(|word| !word.starts_with(['@', '#', '!', ':']))
                    .collect();
                usage.record(domain, &key, &typed.join(" ").to_lowercase());
            }
        }
    }

    pub(crate) fn used(&self, author: usize, item: &Item, typed: &str) -> Used {
        match (&self.usage, &self.domains[author]) {
            // With nothing typed there is nothing to refine, and the record
            // is not read.
            (Some(usage), Some(domain)) if !typed.is_empty() => self.providers[author]
                .usage_key(item)
                .map(|key| usage.used(domain, &key, typed))
                .unwrap_or_default(),
            _ => Used::default(),
        }
    }

    pub(crate) fn remind_providers(&mut self) {
        let Some(usage) = &self.usage else { return };
        if std::mem::replace(&mut self.reminded, true) {
            return;
        }
        for (provider, domain) in self.providers.iter().zip(&self.domains) {
            if let Some(domain) = domain {
                provider.remember(&usage.keys(domain));
            }
        }
    }

    /// When construction finished, including registration (§1.2).
    pub fn constructed_at(&self) -> Instant {
        self.constructed_at
    }

    /// What the last invocation reported (§11's last paragraph, §11.5) —
    /// `None` if nothing has been invoked yet, or if the last `Activate`
    /// opened an action Layer or entered a container instead of invoking
    /// anything. `Ok` is the structural fact an Integrator reported;
    /// `Err` is one of §11.5's closed reasons.
    pub fn last_outcome(&self) -> Option<&Result<Outcome, Unavailable>> {
        self.last_outcome.as_ref()
    }

    /// Declares a key this session's Frontend needs for itself (§9.5) —
    /// an escape hatch, not an action. Called once per key, after
    /// construction; a Frontend that reserves nothing need never call
    /// this.
    pub fn reserve_key(&mut self, key: Key) {
        self.bindings.reserve(key);
    }

    /// Makes `!name` expand to `@scope` (§12).
    /// Names a Provider that serves typed values and nothing else (§11.3).
    pub fn add_value_provider(&mut self, provider: Box<dyn Provider>) {
        self.value_providers.push(provider);
    }

    pub fn add_bang(&mut self, name: &str, scope: &str) {
        self.bangs.push((name.to_string(), scope.to_string()));
    }

    /// Offers, after a global search's results, to ask `scope` for the same
    /// text (§12). `label` completes as "label for text".
    pub fn add_fallback(&mut self, scope: &str, label: &str, glyph: &str) {
        self.fallbacks
            .push((scope.to_string(), label.to_string(), glyph.to_string()));
    }

    /// Moves actions' suggested keys to the ones asked for, `None` leaving an
    /// action without one (§9.5, §14). A key with a fixed meaning is not
    /// taken from it: see [`Bindings::is_fixed`](crate::Bindings::is_fixed).
    pub fn set_key_overrides(
        &mut self,
        overrides: impl IntoIterator<Item = (ActionId, Option<Key>)>,
    ) {
        self.key_overrides = overrides.into_iter().collect();
    }

    /// What `key` means (§9.5, §1.1): the fixed table, followed by
    /// suggested bindings resolved around Frontend reservations. `None`
    /// is a legitimate answer — an unbound key, or a non-fixed key the
    /// Frontend reserved, is not an error — and the caller decides what
    /// to do with it (a reserved key is the Frontend's own to handle; an
    /// unbound one is ignored).
    pub fn resolve_key(&self, key: Key) -> Option<Intent> {
        self.bindings.resolve(key)
    }

    /// Where the user is (§2), on the Layer currently on top of the stack
    /// — each Layer owns its own Cursor now (§9.1), so this always reads
    /// the top one, never a Layer beneath it. Always answers, never
    /// `Option`: §2 says the Cursor is always exactly one card, and that
    /// must hold on every Layer kind, not only a Scope layer — an Action
    /// layer's Cursor moves over its own bid cards (`CardKey::Action`)
    /// rather than over Items, but it is still a Cursor.
    pub fn cursor(&self) -> &Cursor {
        self.interaction.layers.top().cursor()
    }

    /// What the user has marked (§2), on the Layer currently on top. Same
    /// reasoning as `cursor`: every Layer kind has a Selection.
    pub fn selection(&self) -> &Selection {
        self.interaction.layers.top().selection()
    }

    /// The current Layer's own editable tail — its buffer and text-cursor
    /// position (§2, §12.3). Per-Layer now, not a single buffer shared
    /// across the stack: entering a Layer starts a fresh tail, and
    /// popping restores the one beneath exactly (see `Layer::tail`'s own
    /// doc comment). The grammar's scope/subject/action positions
    /// (§12.3's other structure) still do not exist; this answers only
    /// the tail half of the Entry, not the full parse state.
    pub fn entry(&self) -> &Entry {
        self.interaction.layers.top().tail()
    }

    /// Every committed token currently visible in the Entry (§12.3,
    /// §12.4), root to top. The other half of the parse state `entry`
    /// does not carry — see `LayerStack::committed_tokens`.
    pub fn committed_tokens(&self) -> Vec<CommittedToken> {
        self.interaction.layers.committed_tokens()
    }

    /// The Subject (§2, §4.4): the Selection if non-empty, otherwise the
    /// Cursor's card — read from the top of the Layer stack. Computed on
    /// every call, never stored. §4.4's Subject is what an action
    /// targets, and that is always items, so this is `interaction::subject`
    /// (the Selection-or-Cursor rule over whatever `CardKey`s a Layer's
    /// Cursor/Selection hold) filtered down to the `Item` variant, not a
    /// Subject computed only when the top Layer happens to be a Scope
    /// layer. Still empty on an Action layer today, because that Layer's
    /// own Cursor/Selection move over its bid cards (`CardKey::Action`),
    /// none of which are `Item`s — but that is the filter doing its job,
    /// not a special case for the Layer kind (see `Layer::item_subject`).
    pub fn subject(&self) -> Vec<&ItemId> {
        self.interaction.layers.top().item_subject()
    }

    /// The Layer currently on top of the stack (§9.1) — how a caller
    /// (a test, or eventually a Frontend building the context panel per
    /// §9.4) reads what kind of Layer is active and, for an action
    /// Layer, its fixed subject and bid cards.
    pub fn top_layer(&self) -> &Layer {
        self.interaction.layers.top()
    }
}
