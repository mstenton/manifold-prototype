//! Controls: the selectable behaviour of Core itself (§3.3).

use super::*;

impl Core {
    /// The Controls Core authors onto the current top Layer (§3.3, §4.2,
    /// §9.1): a container-bound Scope layer's Back Control, or a
    /// confirmation Layer's Cancel and Confirm (§11.4) — its flow shape
    /// deliberately gets no Back Control. Completion authors nothing here
    /// (§12.2): ghost text is a read of the Cursor's own item, not a
    /// Control.
    ///
    /// Asked fresh here rather than stored on the Layer: Back's label and
    /// glyph depend on whoever owns the Layer it would return to, and
    /// that answer is only ever needed at the point a Control is
    /// authored (render, or an `Activate` that lands on one) — not
    /// precomputed for a Layer nothing has looked at yet.
    pub(crate) fn controls(&self) -> Vec<Control> {
        if let Some((pending, _)) = self.interaction.layers.top().confirmation()
            && self.awaits_text()
        {
            // Enter in the entry means "use what I typed", so submitting is
            // where the Cursor starts, the reverse of a confirmation.
            let (label, glyph) = match pending.requirement {
                ArgumentRequirement::Secret(_) => ("Unlock".to_string(), "\u{f09c}".to_string()),
                _ => (pending.action.label.clone(), pending.action.glyph.clone()),
            };
            return vec![
                Control {
                    id: confirm_control_id(),
                    label,
                    glyph,
                    performer: Performer::Core(CoreEffect::InvokePending),
                    emphasis: ControlEmphasis::Normal,
                    default_cursor_eligible: true,
                    sigil_addressable: false,
                },
                Control {
                    id: cancel_control_id(),
                    label: "Cancel".to_string(),
                    glyph: "\u{f060}".to_string(),
                    performer: Performer::Core(CoreEffect::PopLayer),
                    emphasis: ControlEmphasis::Normal,
                    default_cursor_eligible: false,
                    sigil_addressable: false,
                },
            ];
        }
        if matches!(
            self.interaction.layers.top().kind(),
            LayerKind::Confirmation { .. }
        ) {
            return vec![
                Control {
                    id: cancel_control_id(),
                    label: "Cancel".to_string(),
                    glyph: "\u{f060}".to_string(),
                    performer: Performer::Core(CoreEffect::PopLayer),
                    emphasis: ControlEmphasis::Normal,
                    default_cursor_eligible: true,
                    sigil_addressable: false,
                },
                Control {
                    id: confirm_control_id(),
                    label: "Confirm".to_string(),
                    glyph: "\u{f071}".to_string(),
                    performer: Performer::Core(CoreEffect::InvokePending),
                    emphasis: ControlEmphasis::Destructive,
                    default_cursor_eligible: false,
                    sigil_addressable: false,
                },
            ];
        }

        if self.interaction.layers.top().container().is_none() {
            return Vec::new();
        }

        let destination = self.interaction.layers.beneath_top().expect(
            "a container-bound Layer is never the root, so a Layer beneath it always exists",
        );
        let presentation = self.back_presentation_for(destination);

        vec![Control {
            id: back_control_id(),
            label: presentation.primary,
            glyph: presentation.glyph,
            performer: Performer::Core(CoreEffect::PopLayer),
            emphasis: ControlEmphasis::Normal,
            // §7.1, §10.6: Back is always available and never what was
            // being looked for, so it declares itself ineligible to be
            // where a fresh Cursor lands — the same property `establish`
            // reads to keep a first-time landing from being a null
            // gesture.
            default_cursor_eligible: false,
            sigil_addressable: false,
        }]
    }

    /// The Controls currently occupying the ordinary result list. A parsed
    /// sigil replaces the scope query's source; otherwise this is the Layer's
    /// own authored set.
    pub(crate) fn visible_controls(&self) -> Vec<Control> {
        self.sigil_controls().unwrap_or_else(|| self.controls())
    }

    /// What to type, what happens next, and whether the last try failed.
    pub(crate) fn secret_fields(&self) -> Vec<PanelField> {
        let (Some((pending, _)), Some(prompt)) = (
            self.interaction.layers.top().confirmation(),
            self.secret_prompt(),
        ) else {
            return Vec::new();
        };
        let field = |label: &str, value: String| PanelField {
            label: label.to_string(),
            value: PanelValue {
                value,
                binding: None,
            },
            progress: None,
        };
        let then = match &pending.subject[..] {
            [item] => format!(
                "{} for {}",
                pending.action.label, item.presentation_hints.primary
            ),
            _ => pending.action.label.clone(),
        };
        let mut fields = vec![
            field("Type", prompt.secret.to_string()),
            field("Then", then),
        ];
        if self.refusal() == Some(&Unavailable::Failed) {
            fields.push(field("Last try", "That did not unlock it".to_string()));
        }
        fields
    }

    /// Why the last attempt at the pending action was refused.
    pub(crate) fn refusal(&self) -> Option<&Unavailable> {
        let (pending, _) = self.interaction.layers.top().confirmation()?;
        self.invocation_unavailable
            .get(&(pending.adapter, pending.action.id.clone()))
    }

    /// Whether the entry is currently the argument of a pending action (§11.3).
    pub(crate) fn awaits_text(&self) -> bool {
        matches!(
            self.interaction.layers.top().confirmation(),
            Some((
                PendingArgument {
                    requirement: ArgumentRequirement::Text { .. } | ArgumentRequirement::Secret(_),
                    ..
                },
                _
            ))
        )
    }

    /// Controls offered by a sigil expression. They are deliberately distinct
    /// from `controls`: that function authors a current Layer's spatial or flow
    /// controls, while this vocabulary addresses Manifold (§9.1, §12).
    pub(crate) fn sigil_controls(&self) -> Option<Vec<Control>> {
        // Typed text is a value, so nothing in it is read as a sigil.
        if self.awaits_text() {
            return None;
        }
        let tail = self.interaction.layers.top().tail().buffer();
        if tail.ends_with(' ') && sigil::tokens(tail).count() == 1 {
            return None;
        }
        let token = sigil::tokens(tail).last()?;
        if token.starts_with('#') || token.starts_with('@') {
            return None;
        }
        let (partial, answerers) = sigil::lex(token, &self.sigils)?;
        Some(
            answerers
                .iter()
                .flat_map(|answerer| match answerer {
                    sigil::SigilAuthority::Core(answer) => answer(partial),
                    sigil::SigilAuthority::Providers => self
                        .providers
                        .iter()
                        .flat_map(|provider| provider.modifier_candidates(partial))
                        .collect(),
                    sigil::SigilAuthority::Scopes => self.scope_sigil_candidates(partial),
                })
                .filter_map(|candidate| match candidate {
                    manifold_provider::SigilCandidate::Control(control) => Some(control),
                    manifold_provider::SigilCandidate::Modifier(_)
                    | manifold_provider::SigilCandidate::Scope(_) => None,
                })
                .collect(),
        )
    }

    /// The Cursor-movement keys for the Controls Core authors onto the
    /// current top Layer (§4.2, §9.1) — enough to move the Cursor onto
    /// Back, Cancel or Confirm, without asking any Provider or Adapter
    /// the label/glyph question `controls` exists to answer, which pure
    /// movement never needs.
    pub(crate) fn control_keys(&self) -> Vec<CardKey> {
        self.visible_controls()
            .into_iter()
            .map(|control| CardKey::Control(control.id))
            .collect()
    }

    /// What a Back Control looks like when returning to `destination`
    /// (§9.1): asked of whoever owns `destination`, the same lazy routing
    /// `children_of` and `commit_token_for` already use — Core hands the
    /// question to the owner and does not interpret the answer. A
    /// container-bound destination is routed by provenance, exactly like
    /// those two; an unbound destination (the root, or a Layer reached by
    /// typing a prefix) has a single owner only when exactly one Provider
    /// is registered at all, since with more than one there is no way to
    /// say which of them the listing belongs to (§9.1: "a scope Layer
    /// with several Providers contributing has no idiom to inherit").
    /// Core's own default fills in wherever the owner declines, or there
    /// is no single owner to ask.
    pub(crate) fn back_presentation_for(&self, destination: &Layer) -> PresentationHints {
        let answered = match destination.container() {
            Some(container) => self
                .providers
                .iter()
                .find_map(|provider| provider.back_presentation(Some(container))),
            None => match self.providers.as_slice() {
                [only] => only.back_presentation(None),
                _ => None,
            },
        };

        answered.unwrap_or_else(|| PresentationHints {
            found_in: None,
            gauges: Default::default(),
            glyph: DEFAULT_BACK_GLYPH.to_string(),
            primary: DEFAULT_BACK_LABEL.to_string(),
            supporting: Vec::new(),
            bound_slots: Vec::new(),
            trailing: Vec::new(),
            visual: None,
        })
    }
}
