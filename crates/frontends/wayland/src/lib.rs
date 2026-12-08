//! A layer-shell Frontend (§4): it turns Core's borrowed presentation into a
//! `wl_shm` surface and translates compositor keys into Core's neutral `Key`.
//!
//! SCTK's keyboard support deliberately brings libxkbcommon through its
//! `xkbcommon` feature. Wayland keymaps arrive as xkb keymap file descriptors;
//! SCTK owns that protocol detail so no xkb type crosses this Frontend boundary.
//!
//! The ten-card viewport is an honest degradation (§15), not a result limit:
//! Core owns ordering (§10.6), and result limits belong to composition (§9.3).
//! This file is the Wayland plumbing; `theme`, `layout` and `paint` are the
//! presentation.

mod layout;
mod paint;
mod theme;

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    error::Error,
    num::NonZeroU32,
    path::PathBuf,
};

use calloop::{EventLoop, LoopHandle};
use calloop_wayland_source::WaylandSource;
use cosmic_text::{FontSystem, SwashCache, fontdb::Source};
use manifold_core::{Core, IntentOutcome, Key, NamedKey, VisibilityReport};
use manifold_frontend::{EntryView, Frontend, PresentedCard, PresentedPanel, PresentedSection};
use manifold_vocab::IntegratorEvent;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers as SeatModifiers, RawModifiers},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use wayland_client::{
    Connection, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_seat, wl_shm, wl_surface},
};

use crate::{
    layout::Layout,
    paint::Painter,
    theme::{ENTRY_SCREEN_Y, SURFACE_MARGIN, WIDTH},
};

/// Room for two full-height buffers up front, so ordinary resizes never grow
/// the pool (`docs/notes/resize-model-measurement.md`).
const POOL_HEIGHT: u32 = 600;
const PRIMARY_FONT: &str = "/usr/share/fonts/noto/NotoSans-Regular.ttf";
/// Providers and Core declare glyphs from the Nerd Font private-use range.
const SYMBOL_FONT: &str = "/usr/share/fonts/TTF/SymbolsNerdFont-Regular.ttf";
const EMOJI_FONT: &str = "/usr/share/fonts/noto/NotoColorEmoji.ttf";
const CJK_FONT: &str = "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc";

#[derive(Default)]
struct Frame {
    tokens: Vec<(String, String)>,
    tail: String,
    text_cursor: usize,
    ghost: Option<String>,
    panel: Option<PresentedPanel>,
    cards: Vec<PresentedCard>,
    /// A heading gets its own non-selectable row before the following card.
    section_headings: BTreeMap<manifold_vocab::CardKey, String>,
    /// Why a section has nothing to offer (§5.10).
    notices: Vec<String>,
}

/// The realisation state owned by this Frontend. Core is deliberately not a
/// field: `run` drives Core beside this value, preserving §9.1's loop-owner
/// sequencing without a coordinator object.
pub struct WaylandFrontend {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    layer: LayerSurface,
    pool: SlotPool,
    queue: Option<QueueHandle<Self>>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    loop_handle: LoopHandle<'static, Self>,
    modifiers: SeatModifiers,
    frame: Frame,
    visible_cards: BTreeSet<manifold_vocab::CardKey>,
    viewport_start: usize,
    /// The newest layout, drawn once the surface has its height.
    layout: Option<Layout>,
    requested_height: Option<u32>,
    acknowledged: Option<(u32, u32)>,
    keys: VecDeque<Key>,
    events: VecDeque<IntegratorEvent>,
    font_system: FontSystem,
    swash_cache: SwashCache,
    exit_after_first_frame: bool,
    closed: bool,
}

/// Runs the Wayland event loop. The loop, rather than Core, owns the ordering
/// of neutral key resolution, intent dispatch, render, and present (§9.1).
pub fn run(mut core: Core) -> Result<(), Box<dyn Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)?;
    let layer_shell = LayerShell::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;
    let surface = compositor.create_surface(&qh);
    let layer =
        layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("manifold"), None);
    layer.set_anchor(Anchor::TOP);
    layer.set_margin(SURFACE_MARGIN, 0, 0, 0);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);

    let pool = SlotPool::new(slot_size(POOL_HEIGHT) * 2, &shm)?;

    let mut event_loop: EventLoop<'static, WaylandFrontend> = EventLoop::try_new()?;
    let mut frontend = WaylandFrontend::new(&globals, &qh, shm, layer, pool, event_loop.handle())?;
    frontend.queue = Some(qh);
    present_and_report(&mut core, &mut frontend);

    WaylandSource::new(conn, event_queue)
        .insert(event_loop.handle())
        .map_err(|_| "insert Wayland source")?;
    let receiver = core
        .take_event_receiver()
        .expect("Core installs exactly one IntegratorEvent receiver");
    let (sender, channel) = calloop::channel::channel();
    std::thread::spawn(move || {
        for event in receiver {
            let _ = sender.send(event);
        }
    });
    event_loop
        .handle()
        .insert_source(channel, |event, _, frontend| {
            if let calloop::channel::Event::Msg(event) = event {
                frontend.events.push_back(event);
            }
        })
        .map_err(|_| "insert BindValue source")?;

    while !frontend.closed {
        let timeout = core
            .next_live_rerun()
            .map(|deadline| deadline.saturating_duration_since(std::time::Instant::now()));
        event_loop.dispatch(timeout, &mut frontend)?;
        if core.run_due_live_reruns() {
            present_and_report(&mut core, &mut frontend);
        }
        while let Some(event) = frontend.events.pop_front() {
            if core.handle_event(event) || core.run_due_live_reruns() {
                present_and_report(&mut core, &mut frontend);
            }
        }
        while let Some(key) = frontend.keys.pop_front() {
            let Some(intent) = core.resolve_key(key) else {
                continue;
            };
            if core.handle_intent(intent) == IntentOutcome::Exited {
                frontend.closed = true;
                break;
            }
            present_and_report(&mut core, &mut frontend);
        }
    }
    Ok(())
}

impl WaylandFrontend {
    fn new(
        globals: &wayland_client::globals::GlobalList,
        qh: &QueueHandle<Self>,
        shm: Shm,
        layer: LayerSurface,
        pool: SlotPool,
        loop_handle: LoopHandle<'static, Self>,
    ) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            registry_state: RegistryState::new(globals),
            output_state: OutputState::new(globals, qh),
            seat_state: SeatState::new(globals, qh),
            shm,
            layer,
            pool,
            queue: None,
            keyboard: None,
            loop_handle,
            modifiers: SeatModifiers::default(),
            frame: Frame::default(),
            visible_cards: BTreeSet::new(),
            viewport_start: 0,
            layout: None,
            requested_height: None,
            acknowledged: None,
            keys: VecDeque::new(),
            events: VecDeque::new(),
            font_system: explicit_font_system()?,
            swash_cache: SwashCache::new(),
            exit_after_first_frame: std::env::var_os("MANIFOLD_WAYLAND_ONESHOT").is_some(),
            closed: false,
        })
    }

    fn redraw(&mut self) {
        let layout = layout::layout(&self.frame, self.viewport_start);
        self.viewport_start = layout.first_card;
        self.visible_cards = self.frame.cards[layout.first_card..]
            .iter()
            .take(layout.cards.len())
            .map(|card| card.key.clone())
            .collect();
        assert_eq!(
            layout.anchor(),
            ENTRY_SCREEN_Y,
            "Entry screen anchor must remain invariant"
        );
        let height = layout.height;
        self.layout = Some(layout);
        // Compare against what was last *requested*: a configure still in
        // flight for an older height must not win over this layout.
        if self.requested_height != Some(height) {
            self.requested_height = Some(height);
            self.layer.set_size(WIDTH, height);
            self.layer.commit();
        } else {
            self.draw();
        }
    }

    fn draw(&mut self) {
        let (Some(qh), Some(layout)) = (self.queue.clone(), self.layout.as_ref()) else {
            return;
        };
        let height = layout.height;
        // A buffer is never attached until a configure for this exact
        // geometry has been acknowledged.
        if self.acknowledged != Some((WIDTH, height)) {
            return;
        }
        // The pool hands out memory the compositor is not still reading, and
        // grows if every buffer is busy. Fixed alternating slots could not,
        // and repeating keys can outrun buffer release.
        let (buffer, canvas) = self
            .pool
            .create_buffer(
                WIDTH as i32,
                height as i32,
                (WIDTH * 4) as i32,
                wl_shm::Format::Argb8888,
            )
            .expect("Wayland shm pool must hold the surface");
        Painter {
            canvas,
            height,
            fonts: &mut self.font_system,
            swash: &mut self.swash_cache,
        }
        .paint(layout, &self.frame);
        self.layer
            .wl_surface()
            .damage_buffer(0, 0, WIDTH as i32, height as i32);
        self.layer
            .wl_surface()
            .frame(&qh, FrameCallbackData(self.layer.wl_surface().clone()));
        if buffer.attach_to(self.layer.wl_surface()).is_ok() {
            self.layer.commit();
        }
    }

    /// Holding a key repeats movement and editing, never a commitment: a held
    /// Enter must not activate twice, nor a held Escape unwind every Layer.
    fn queue_repeat(&mut self, event: KeyEvent) {
        if repeats(event.keysym) {
            self.queue_key(event);
        }
    }

    fn queue_key(&mut self, event: KeyEvent) {
        if let Some(key) = neutral_key(event, self.modifiers) {
            self.keys.push_back(key);
        }
    }
}

/// The report follows `present`: Wayland's layout has selected the exact
/// viewport it will paint, including the cursor-preserving scroll position.
fn present_and_report(core: &mut Core, frontend: &mut WaylandFrontend) {
    let presentation = core.render();
    frontend.present(
        presentation.entry,
        presentation.panel,
        presentation.cards,
        presentation.sections,
    );
    core.report_visibility(VisibilityReport {
        cards: frontend.visible_cards.clone(),
        context_panel: frontend.frame.panel.is_some(),
    });
}

impl Frontend for WaylandFrontend {
    fn present(
        &mut self,
        entry: EntryView<'_>,
        panel: Option<&PresentedPanel>,
        cards: &[PresentedCard],
        sections: &[PresentedSection],
    ) {
        self.frame.tokens = entry
            .tokens
            .iter()
            .map(|token| (token.glyph.clone(), token.label.clone()))
            .collect();
        self.frame.tail = entry.tail.to_string();
        self.frame.text_cursor = entry.text_cursor;
        self.frame.ghost = entry.ghost.map(str::to_string);
        self.frame.panel = panel.cloned();
        self.frame.notices = sections
            .iter()
            .filter_map(|section| {
                let reason = section.unavailable.as_ref()?.text();
                Some(match &section.heading {
                    Some(heading) => format!("{heading} unavailable: {reason}"),
                    None => format!("unavailable: {reason}"),
                })
            })
            .collect();
        self.frame.section_headings.clear();
        if sections.is_empty() {
            self.frame.cards = cards.to_vec();
        } else {
            self.frame.cards.clear();
            for section in sections {
                for (index, card) in section.cards.iter().enumerate() {
                    if index == 0
                        && let Some(heading) = &section.heading
                    {
                        self.frame
                            .section_headings
                            .insert(card.key.clone(), heading.clone());
                    }
                    self.frame.cards.push(card.clone());
                }
            }
        }
        self.redraw();
    }
}

fn explicit_font_system() -> Result<FontSystem, Box<dyn Error>> {
    let primary = PathBuf::from(PRIMARY_FONT);
    if !primary.is_file() {
        return Err(format!("required primary font is absent: {}", primary.display()).into());
    }

    let mut fonts = vec![Source::File(primary)];
    for (name, path) in [
        ("symbol", SYMBOL_FONT),
        ("emoji", EMOJI_FONT),
        ("CJK", CJK_FONT),
    ] {
        let path = PathBuf::from(path);
        if path.is_file() {
            fonts.push(Source::File(path));
        } else {
            eprintln!(
                "Wayland frontend fallback font is absent ({name}): {}; continuing with reduced coverage",
                path.display()
            );
        }
    }
    Ok(FontSystem::new_with_fonts(fonts))
}

fn slot_size(height: u32) -> usize {
    WIDTH as usize * height as usize * 4
}

fn repeats(keysym: Keysym) -> bool {
    !matches!(keysym, Keysym::Return | Keysym::KP_Enter | Keysym::Escape)
}

fn neutral_key(event: KeyEvent, modifiers: SeatModifiers) -> Option<Key> {
    let key = match event.keysym {
        Keysym::Up => Key::named(NamedKey::Up),
        Keysym::Down => Key::named(NamedKey::Down),
        Keysym::Left => Key::named(NamedKey::Left),
        Keysym::Right => Key::named(NamedKey::Right),
        Keysym::Return | Keysym::KP_Enter => Key::named(NamedKey::Enter),
        Keysym::Escape => Key::named(NamedKey::Escape),
        Keysym::Tab => Key::named(NamedKey::Tab),
        Keysym::BackSpace => Key::named(NamedKey::Backspace),
        // With Control held, xkb's UTF-8 is the terminal-style control byte
        // (Ctrl+A is U+0001). Core binds the key itself (§9.5), so a chord
        // reads the keysym instead.
        keysym if modifiers.ctrl => Key::char(keysym.key_char()?.to_ascii_lowercase()),
        // Delete and friends also produce control bytes; those are not text.
        _ => Key::char(event.utf8?.chars().next().filter(|c| !c.is_control())?),
    };
    Some(if modifiers.ctrl {
        key.with_control()
    } else {
        key
    })
}

impl CompositorHandler for WaylandFrontend {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        // The measurement harness exits only after the compositor has
        // acknowledged a presented frame, not merely after an attach.
        if self.exit_after_first_frame {
            self.closed = true;
        }
    }
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for WaylandFrontend {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.closed = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let Some(height) = self.requested_height else {
            return;
        };
        // Zero means the size is the client's to choose.
        let width = NonZeroU32::new(configure.new_size.0).map_or(WIDTH, NonZeroU32::get);
        let height = NonZeroU32::new(configure.new_size.1).map_or(height, NonZeroU32::get);
        self.acknowledged = Some((width, height));
        // A mismatch is an answer to an older request; `draw` ignores it.
        self.draw();
    }
}

impl OutputHandler for WaylandFrontend {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl SeatHandler for WaylandFrontend {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            // The compositor only announces a repeat rate; the client owns the
            // timer, which SCTK runs as a source on this loop.
            self.keyboard = self
                .seat_state
                .get_keyboard_with_repeat(
                    qh,
                    &seat,
                    None,
                    self.loop_handle.clone(),
                    Box::new(|frontend, _, event| frontend.queue_repeat(event)),
                )
                .ok();
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for WaylandFrontend {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }
    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }
    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.queue_key(event);
    }
    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.queue_repeat(event);
    }
    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }
    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: SeatModifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.modifiers = modifiers;
    }
}

impl ShmHandler for WaylandFrontend {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for WaylandFrontend {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

delegate_registry!(WaylandFrontend);
smithay_client_toolkit::delegate_dispatch2!(WaylandFrontend);

#[cfg(test)]
mod fixtures {
    use super::*;
    use manifold_vocab::{CardKey, CardSpec, ItemId, PanelField, PanelSpec, PanelValue};

    pub(crate) fn card(name: &str) -> PresentedCard {
        PresentedCard {
            key: CardKey::Item(ItemId::from_str(name)),
            spec: CardSpec {
                glyph: "f".to_string(),
                primary: name.to_string(),
                markers: Vec::new(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                bound_unavailable: Default::default(),
            },
            cursor: false,
            selected: false,
            unavailable: None,
        }
    }

    /// `count` cards named by index, with the Cursor on the first.
    pub(crate) fn frame(count: usize) -> Frame {
        let mut frame = Frame {
            cards: (0..count).map(|index| card(&index.to_string())).collect(),
            ..Frame::default()
        };
        if let Some(first) = frame.cards.first_mut() {
            first.cursor = true;
        }
        frame
    }

    pub(crate) fn panel(fields: usize) -> PresentedPanel {
        let value = |text: &str| PanelValue {
            value: text.to_string(),
            binding: None,
        };
        PresentedPanel {
            spec: PanelSpec {
                heading: value("Actions for notes.txt"),
                visual: None,
                fields: (0..fields)
                    .map(|index| PanelField {
                        label: format!("Field {index}"),
                        value: value("value"),
                    })
                    .collect(),
            },
            bound_unavailable: Default::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(keysym: Keysym, utf8: Option<&str>) -> KeyEvent {
        KeyEvent {
            time: 0,
            raw_code: 0,
            keysym,
            utf8: utf8.map(str::to_string),
        }
    }

    #[test]
    fn control_chords_name_the_key_not_the_control_byte_xkb_produces() {
        let control = SeatModifiers {
            ctrl: true,
            ..SeatModifiers::default()
        };
        assert_eq!(
            neutral_key(press(Keysym::a, Some("\u{1}")), control),
            Some(Key::char('a').with_control())
        );
        assert_eq!(
            neutral_key(press(Keysym::space, Some("\0")), control),
            Some(Key::char(' ').with_control())
        );
    }

    #[test]
    fn keypad_enter_activates_and_unmapped_control_bytes_are_not_text() {
        let none = SeatModifiers::default();
        assert_eq!(
            neutral_key(press(Keysym::KP_Enter, Some("\r")), none),
            Some(Key::named(NamedKey::Enter))
        );
        assert_eq!(
            neutral_key(press(Keysym::Delete, Some("\u{7f}")), none),
            None
        );
    }

    #[test]
    fn only_movement_and_editing_keys_repeat() {
        assert!(repeats(Keysym::Down) && repeats(Keysym::BackSpace) && repeats(Keysym::a));
        assert!(!repeats(Keysym::Return) && !repeats(Keysym::KP_Enter));
        assert!(!repeats(Keysym::Escape));
    }
}
