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

mod backdrop;
mod fonts;
mod layout;
mod motion;
mod paint;
mod pointer;
mod preview;
mod pulse;
mod theme;
mod trace;

pub use trace::mark;

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    error::Error,
    num::NonZeroU32,
    time::Instant,
};

use calloop::{EventLoop, LoopHandle};
use calloop_wayland_source::WaylandSource;
use cosmic_text::SwashCache;
use manifold_core::{Core, Intent, IntentOutcome, Key, NamedKey, VisibilityReport};
use manifold_frontend::{
    EntryView, Frontend, PresentedCard, PresentedHint, PresentedPanel, PresentedSection,
};
use manifold_session::{LocalSession, Session};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers as SeatModifiers, RawModifiers},
        pointer::{
            CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer,
        },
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
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
};

use crate::{
    backdrop::Backdrop,
    fonts::Fonts,
    layout::Layout,
    motion::{Glide, Pose},
    paint::Painter,
    pointer::{Click, Mouse},
    preview::Previews,
    pulse::Pulse,
    theme::{
        ARRIVE_FADE, CHIP_FADE, ICON_SIZE, Metrics, OPEN_FADE, OPEN_FROM, PANEL_VISUAL, PULSE_FADE,
        SURFACE_HEIGHT,
    },
};

#[derive(Default, Clone)]
struct Frame {
    tokens: Vec<manifold_vocab::CommittedToken>,
    /// How much of the newest chip has faded in, while it is; None once it
    /// is whole.
    chip_fade: Option<u8>,
    /// How much of the panel has faded in, while it is: it is a different
    /// panel from the one before, not the same one with new values.
    panel_fade: Option<u8>,
    /// How many of the leading tokens are pinned (see `EntryView`).
    pinned: usize,
    tail: String,
    text_cursor: usize,
    ghost: Option<String>,
    placeholder: Option<String>,
    /// What the search is still waiting for, trailing the query.
    busy: Option<String>,
    /// How strongly that note is drawn in this frame; it breathes.
    busy_strength: u8,
    panel: Option<PresentedPanel>,
    cards: Vec<PresentedCard>,
    /// A heading gets its own non-selectable row before the following card.
    section_headings: BTreeMap<manifold_vocab::CardKey, String>,
    /// Why a section has nothing to offer (§5.10).
    notices: Vec<String>,
    hints: Vec<PresentedHint>,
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
    pointer: Option<ThemedPointer>,
    backdrop: Option<Backdrop>,
    loop_handle: LoopHandle<'static, Self>,
    modifiers: SeatModifiers,
    frame: Frame,
    visible_cards: BTreeSet<manifold_vocab::CardKey>,
    viewport_start: usize,
    /// The wheel moved the view, so it stays put until the Cursor moves.
    scrolled: bool,
    /// The Cursor's card in the last presentation.
    cursor_card: Option<manifold_vocab::CardKey>,
    mouse: Mouse,
    previews: Previews,
    clicks: VecDeque<Click>,
    /// Scrolling changed which cards are visible and Core has not been told.
    report_due: bool,
    /// The cards Core was last told are visible, and whether the frame was
    /// rendered before it knew about some of them.
    reported: BTreeSet<manifold_vocab::CardKey>,
    details_due: bool,
    compositor: CompositorState,
    /// What the output's size sets. The defaults until the first configure
    /// tells it, which is also when the layout is made again.
    metrics: Metrics,
    /// Whether `metrics` has been fitted to the output yet.
    sized: bool,
    /// Whether this is the toast surface rather than the launcher.
    toasts: bool,
    /// The newest layout, drawn once the surface is configured.
    layout: Option<Layout>,
    /// The height the compositor gave the surface; none until it has.
    surface_height: Option<u32>,
    /// The window's height in the frame on screen.
    shown_height: u32,
    /// Where the animated parts stood in the frame on screen.
    pose: Option<Pose>,
    glide: Option<Glide>,
    /// The height that currently takes clicks.
    input_height: u32,
    /// A frame callback is outstanding, so another must not be asked for: each
    /// would start its own chain of redraws.
    frame_pending: bool,
    /// The tallest the window has been, so how far down a buffer may be painted.
    painted_height: u32,
    /// When the text cursor last started a blink, restarted by every key so it
    /// stays solid while typing.
    blink_since: Instant,
    /// How strongly the frame on screen shows the text cursor.
    caret: u8,
    /// The blink phase that frame was drawn in, so a new one is noticed.
    caret_phase: u128,
    /// When the note of what a search waits for appeared, so it breathes from
    /// whole; none while there is no note. And the step the frame on screen
    /// was drawn in.
    busy_since: Option<Instant>,
    breath_step: u128,
    /// When the first frame was drawn; the window fades in from then.
    opened: Option<Instant>,
    /// How many chips the last presentation had, and when one was added.
    chips_seen: usize,
    chip_since: Option<Instant>,
    /// When the panel last became a different panel, and what it was.
    panel_since: Option<Instant>,
    panel_shape: Option<Vec<String>>,
    /// Every card the last presentation had, so a new one can be told.
    known_cards: BTreeSet<manifold_vocab::CardKey>,
    /// Cards that were new, and when each arrived; they fade in.
    arriving: BTreeMap<manifold_vocab::CardKey, Instant>,
    /// What each live card's bound slots showed in the last presentation.
    bound_seen: BTreeMap<manifold_vocab::CardKey, Vec<(manifold_vocab::CardSlot, String)>>,
    /// Live cards whose values just changed, when, and which slots.
    pulses: BTreeMap<
        manifold_vocab::CardKey,
        (
            Instant,
            std::collections::BTreeSet<manifold_vocab::CardSlot>,
        ),
    >,
    /// Something on screen is still moving, so the next frame callback draws
    /// again. Everything that animates feeds this one flag.
    animating: bool,
    keys: VecDeque<Press>,
    fonts: Fonts,
    swash_cache: SwashCache,
    exit_after_first_frame: bool,
    closed: bool,
}

/// Runs the Wayland event loop. The loop, rather than Core, owns the ordering
/// of neutral key resolution, intent dispatch, render, and present (§9.1).
/// Core is borrowed, leaving the caller to decide whether the session's state
/// is worth destroying before the surface goes.
/// How an invocation asks the window to be composed (§9.3): a named default
/// with its own parameters, never a different Provider selection or theme.
#[derive(Debug, Clone, Copy, Default)]
pub struct Composition {
    /// Which surface this is.
    pub surface: Surface,
    /// Show at most this many cards (`dmenu -l`). It can only shorten the
    /// list: the window's height is fixed, so asking for more than it holds
    /// changes nothing.
    pub lines: Option<usize>,
}

/// The most toasts shown together.
const TOAST_LINES: usize = 5;

/// What the window is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Surface {
    /// The launcher: an Entry, a list, a panel; takes the keyboard.
    #[default]
    Launcher,
    /// Cards in a corner and nothing else: no Entry, no keyboard, and clicks
    /// pass through to what is beneath. For what arrives while nothing else is
    /// open (a notification). It is the same painting as the launcher's cards,
    /// not a second renderer.
    Toasts,
}

/// Runs against a Core in this process.
pub fn run(core: &mut Core) -> Result<(), Box<dyn Error>> {
    run_composed(&mut LocalSession::new(core), Composition::default())
}

pub fn run_composed<S: Session>(
    core: &mut S,
    composition: Composition,
) -> Result<(), Box<dyn Error>> {
    let toasts = composition.surface == Surface::Toasts;
    // A few at a time: more than that is a wall, and the rest are in the history.
    if let Some(lines) = composition.lines.or(toasts.then_some(TOAST_LINES)) {
        layout::limit_lines(lines);
    }
    if toasts {
        layout::toasts_only();
    }
    let conn = Connection::connect_to_env()?;
    trace::mark("wl_connect");
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh = event_queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)?;
    let layer_shell = LayerShell::bind(&globals, &qh)?;
    let shm = Shm::bind(&globals, &qh)?;
    // First, so the window stacks above it.
    // A surface that stays up dims nothing and closes on nothing.
    let backdrop = if toasts {
        None
    } else {
        Backdrop::new(&globals, &qh, &compositor, &layer_shell, &shm)?
    };
    let surface = compositor.create_surface(&qh);
    if toasts {
        // Clicks belong to what is beneath, from the first commit: an empty
        // region, and it is never given an area.
        surface.set_input_region(Some(Region::new(&compositor)?.wl_region()));
    }
    let layer =
        layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("manifold"), None);
    // Anchored to every edge with no size, so the first configure reports the
    // output's own: the window's size is a fraction of it (see `Metrics`).
    // That configure is answered by sizing the surface for good, so nothing
    // is drawn at this stage.
    layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(if toasts {
        KeyboardInteractivity::None
    } else {
        KeyboardInteractivity::Exclusive
    });
    layer.set_size(0, 0);
    layer.commit();

    // Room for two buffers at the widest, so the pool rarely grows.
    let pool = SlotPool::new(slot_size(theme::MAX_WIDTH, SURFACE_HEIGHT) * 2, &shm)?;

    let mut event_loop: EventLoop<'static, WaylandFrontend> = EventLoop::try_new()?;
    let mut frontend = WaylandFrontend::new(
        &globals,
        &qh,
        compositor,
        shm,
        layer,
        pool,
        event_loop.handle(),
    )?;
    frontend.queue = Some(qh);
    frontend.backdrop = backdrop;
    frontend.toasts = toasts;
    present_and_report(core, &mut frontend);
    trace::mark("frontend_ready");

    WaylandSource::new(conn.clone(), event_queue)
        .insert(event_loop.handle())
        .map_err(|_| "insert Wayland source")?;
    // Whatever the session learns without being asked (a player's value, a
    // live re-run, a frame pushed by the daemon) arrives as a wake-up, so the
    // loop sleeps until a key, a frame callback, a timer or this.
    if let Some(wake) = core.waker() {
        let (sender, channel) = calloop::channel::channel();
        std::thread::spawn(move || {
            for () in wake {
                if sender.send(()).is_err() {
                    break;
                }
            }
        });
        event_loop
            .handle()
            .insert_source(channel, |_, _, _| {})
            .map_err(|_| "insert wake source")?;
    }

    let (decoded, pictures) = calloop::channel::channel();
    frontend.previews = Previews::new(decoded);
    event_loop
        .handle()
        .insert_source(pictures, |event, _, frontend| {
            if let calloop::channel::Event::Msg(picture) = event {
                frontend.previews.insert(picture);
                frontend.draw();
            }
        })
        .map_err(|_| "insert preview source")?;

    while !frontend.closed {
        // Core resolves a card's lazy details only once told it is visible,
        // and a report never renders (§9.1). Rendering once more is this
        // loop's own choice, made after the first frame is up and no key is
        // waiting, so neither pays for it (§1.2).
        if frontend.details_due && frontend.pose.is_some() && frontend.keys.is_empty() {
            // The frame already drawn goes out before this work starts.
            conn.flush()?;
            present_and_report(core, &mut frontend);
            // The same cards, now with their details: nothing more is owed.
            frontend.details_due = false;
        }
        // Sleeps until whichever is due first: a live re-run or the blink.
        let now = Instant::now();
        let blink = motion::next_blink(frontend.blink_since, now);
        let breath = frontend
            .busy_since
            .map_or(blink, |since| motion::next_breath(since, now));
        let deadline = core
            .next_wakeup()
            .map_or(blink, |live| live.min(blink))
            .min(breath);
        event_loop.dispatch(deadline.saturating_duration_since(now), &mut frontend)?;
        if !frontend.keys.is_empty() {
            frontend.blink_since = Instant::now();
            // A key acts at the Cursor, so the view returns to it.
            if std::mem::take(&mut frontend.scrolled) {
                frontend.redraw();
                frontend.report_due = true;
            }
        }
        // A re-run came due, or a player sent several values at once: one frame.
        if core.changed() {
            present_and_report(core, &mut frontend);
        }
        let exited = handle_keys(
            core,
            &mut frontend,
            |frontend| &mut frontend.keys,
            present_and_report,
        );
        frontend.closed |= exited;
        // A Core that cannot be reached is the end of the session, not a hang.
        frontend.closed |= core.ended();
        while let Some(click) = frontend.clicks.pop_front() {
            if frontend.closed {
                break;
            }
            frontend.closed |= handle_click(core, click);
            if !frontend.closed {
                present_and_report(core, &mut frontend);
            }
        }
        if std::mem::take(&mut frontend.report_due) {
            report(core, &mut frontend);
        }
        // The pending note moves one step, which is a frame of its own.
        if !frontend.closed
            && frontend.busy_since.is_some_and(|since| {
                frontend.breath_step != motion::breath_step(since, Instant::now())
            })
        {
            frontend.draw();
        }
        // A new phase starts a fade, which the frame callbacks then carry.
        if !frontend.closed
            && frontend.caret_phase != motion::blink_phase(frontend.blink_since, Instant::now())
        {
            frontend.draw();
        }
    }
    Ok(())
}

impl WaylandFrontend {
    fn new(
        globals: &wayland_client::globals::GlobalList,
        qh: &QueueHandle<Self>,
        compositor: CompositorState,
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
            pointer: None,
            backdrop: None,
            loop_handle,
            modifiers: SeatModifiers::default(),
            frame: Frame::default(),
            visible_cards: BTreeSet::new(),
            viewport_start: 0,
            scrolled: false,
            cursor_card: None,
            mouse: Mouse::default(),
            previews: Previews::default(),
            clicks: VecDeque::new(),
            report_due: false,
            reported: BTreeSet::new(),
            details_due: false,
            compositor,
            metrics: Metrics::DEFAULT,
            sized: false,
            toasts: false,
            layout: None,
            surface_height: None,
            shown_height: 0,
            pose: None,
            glide: None,
            input_height: 0,
            frame_pending: false,
            painted_height: 0,
            blink_since: Instant::now(),
            caret: 255,
            caret_phase: 0,
            busy_since: None,
            breath_step: 0,
            opened: None,
            chips_seen: 0,
            chip_since: None,
            panel_since: None,
            panel_shape: None,
            known_cards: BTreeSet::new(),
            arriving: BTreeMap::new(),
            bound_seen: BTreeMap::new(),
            pulses: BTreeMap::new(),
            animating: false,
            keys: VecDeque::new(),
            fonts: Fonts::named()?,
            swash_cache: SwashCache::new(),
            exit_after_first_frame: std::env::var_os("MANIFOLD_WAYLAND_ONESHOT").is_some(),
            closed: false,
        })
    }

    fn redraw(&mut self) {
        let cursor_card = self
            .frame
            .cards
            .iter()
            .find(|card| card.cursor)
            .map(|card| card.key.clone());
        if cursor_card != self.cursor_card {
            self.cursor_card = cursor_card;
            self.scrolled = false;
        }
        let layout = layout::layout(
            &self.frame,
            self.viewport_start,
            !self.scrolled,
            self.metrics.width,
        );
        self.viewport_start = layout.first_card;
        let visible_cards: BTreeSet<_> = self.frame.cards[layout.first_card..]
            .iter()
            .take(layout.cards.len())
            .map(|card| card.key.clone())
            .collect();
        let same_cards = visible_cards == self.visible_cards;
        self.visible_cards = visible_cards;
        assert_eq!(
            layout.anchor(self.metrics.margin()),
            self.metrics.entry_y,
            "Entry screen anchor must remain invariant"
        );
        // The first frame appears whole. A highlight glides only across an
        // unchanged list; over new results it would point at the wrong rows.
        self.glide = self.pose.map(|mut from| {
            let same_list = self.layout.as_ref().is_some_and(|old| {
                old.first_card == layout.first_card && old.cards == layout.cards
            }) && same_cards;
            if !same_list {
                from.highlight = None;
            }
            Glide::new(from, Instant::now())
        });
        // A card the last list did not have fades in, unless it is the first
        // list: the window's own fade covers that. A card only scrolled into
        // view is not new, and fading it would make moving the Cursor lag.
        let now = Instant::now();
        if self.pose.is_some() {
            for card in self.frame.cards[layout.first_card..]
                .iter()
                .take(layout.cards.len())
                .filter(|card| !self.known_cards.contains(&card.key))
            {
                self.arriving.insert(card.key.clone(), now);
            }
        }
        self.known_cards = self
            .frame
            .cards
            .iter()
            .map(|card| card.key.clone())
            .collect();
        // A live value that changed flashes, once the first frame is up.
        let mut seen = BTreeMap::new();
        for card in self
            .frame
            .cards
            .iter()
            .filter(|card| !card.spec.bound_slots.is_empty())
        {
            let reading = pulse::bound_values(card);
            if self.pose.is_some()
                && let Some(before) = self.bound_seen.get(&card.key)
            {
                let moved = pulse::changed(before, &reading);
                if !moved.is_empty() {
                    let entry = self
                        .pulses
                        .entry(card.key.clone())
                        .or_insert_with(|| (now, Default::default()));
                    entry.0 = now;
                    entry.1.extend(moved);
                }
            }
            seen.insert(card.key.clone(), reading);
        }
        self.bound_seen = seen;
        self.layout = Some(layout);
        self.draw();
    }

    fn draw(&mut self) {
        let (Some(qh), Some(layout), Some(surface_height)) = (
            self.queue.clone(),
            self.layout.as_ref(),
            self.surface_height,
        ) else {
            return;
        };
        let target = Pose {
            height: layout.height.min(surface_height),
            ..Pose::of(layout)
        };
        let (pose, moving) = self
            .glide
            .map_or((target, false), |glide| glide.at(target, Instant::now()));
        if !moving {
            self.glide = None;
        }
        let height = pose.height;
        for card in self.frame.cards[layout.first_card..]
            .iter()
            .take(layout.cards.len())
        {
            if let Some(visual) = &card.spec.visual {
                self.previews.request(
                    &visual.image,
                    layout::card_shape(card)
                        .well
                        .unwrap_or((ICON_SIZE, ICON_SIZE)),
                );
            }
        }
        if let Some(visual) = self
            .frame
            .panel
            .as_ref()
            .and_then(|p| p.spec.visual.as_ref())
            && !visual.image.value.is_empty()
        {
            let path = std::path::Path::new(&visual.image.value);
            self.previews.request(path, (PANEL_VISUAL, PANEL_VISUAL));
        }
        let hover = self
            .mouse
            .position
            .and_then(|position| pointer::card_at(layout, position));
        let now = Instant::now();
        let opened = *self.opened.get_or_insert(now);
        let (opacity, opening) = motion::rise(OPEN_FROM, OPEN_FADE, now.duration_since(opened));
        // A finished arrival is whole, so it leaves the map.
        self.arriving
            .retain(|_, since| now.duration_since(*since) < ARRIVE_FADE);
        let arriving: BTreeMap<_, _> = self
            .arriving
            .iter()
            .map(|(key, since)| {
                let (alpha, _) = motion::rise(0, ARRIVE_FADE, now.duration_since(*since));
                (key.clone(), alpha)
            })
            .collect();
        self.chip_since = self
            .chip_since
            .filter(|since| now.duration_since(*since) < CHIP_FADE);
        self.panel_since = self
            .panel_since
            .filter(|since| now.duration_since(*since) < ARRIVE_FADE);
        self.frame.panel_fade = self
            .panel_since
            .map(|since| motion::rise(0, ARRIVE_FADE, now.duration_since(since)).0);
        self.frame.chip_fade = self
            .chip_since
            .map(|since| motion::rise(0, CHIP_FADE, now.duration_since(since)).0);
        self.pulses
            .retain(|_, (since, _)| now.duration_since(*since) < PULSE_FADE);
        let pulsing: BTreeMap<_, _> = self
            .pulses
            .iter()
            .map(|(key, (since, slots))| {
                let (faded, _) = motion::rise(0, PULSE_FADE, now.duration_since(*since));
                let pulse = Pulse {
                    strength: 255 - faded,
                    slots: slots.clone(),
                };
                (key.clone(), pulse)
            })
            .collect();
        self.busy_since = self
            .frame
            .busy
            .as_ref()
            .map(|_| self.busy_since.unwrap_or(now));
        if let Some(since) = self.busy_since {
            self.frame.busy_strength = motion::breath(since, now);
            self.breath_step = motion::breath_step(since, now);
        }
        let (caret, caret_moving) = motion::caret(self.blink_since, now);
        self.caret = caret;
        self.caret_phase = motion::blink_phase(self.blink_since, now);
        self.animating = moving
            || opening
            || caret_moving
            || !arriving.is_empty()
            || !pulsing.is_empty()
            || self.chip_since.is_some()
            || self.panel_since.is_some();
        // The pool hands out memory the compositor is not still reading, and
        // grows if every buffer is busy. Fixed alternating slots could not,
        // and repeating keys can outrun buffer release.
        let (buffer, canvas) = self
            .pool
            .create_buffer(
                self.metrics.width as i32,
                surface_height as i32,
                (self.metrics.width * 4) as i32,
                wl_shm::Format::Argb8888,
            )
            .expect("Wayland shm pool must hold the surface");
        Painter {
            canvas,
            width: self.metrics.width,
            height: surface_height,
            stale: self.painted_height,
            caret: self.caret,
            opacity,
            arriving: &arriving,
            pulsing: &pulsing,
            pose,
            hover,
            previews: &self.previews,
            fonts: &mut self.fonts,
            swash: &mut self.swash_cache,
        }
        .paint(layout, &self.frame);
        trace::mark("painted");
        let surface = self.layer.wl_surface();
        // Rows the window has left need repainting as transparent too.
        let changed = height.max(self.shown_height);
        surface.damage_buffer(0, 0, self.metrics.width as i32, changed as i32);
        // Clicks on the transparent remainder belong to whatever is under it.
        if !self.toasts
            && target.height != self.input_height
            && let Ok(region) = Region::new(&self.compositor)
        {
            region.add(0, 0, self.metrics.width as i32, target.height as i32);
            surface.set_input_region(Some(region.wl_region()));
            self.input_height = target.height;
        }
        if !self.frame_pending {
            surface.frame(&qh, FrameCallbackData(surface.clone()));
            self.frame_pending = true;
        }
        if buffer.attach_to(surface).is_ok() {
            self.layer.commit();
            self.shown_height = height;
            self.pose = Some(pose);
            self.painted_height = self.painted_height.max(height);
        }
    }

    /// Moves the view by `cards`, leaving the Cursor where it is.
    fn scroll(&mut self, cards: isize) {
        let last = layout::scroll_limit(&self.frame);
        let start = self.viewport_start.saturating_add_signed(cards).min(last);
        if start != self.viewport_start {
            self.viewport_start = start;
            self.scrolled = true;
            self.report_due = true;
            self.redraw();
        }
    }

    fn card_under(&self, position: (f64, f64)) -> Option<usize> {
        pointer::card_at(self.layout.as_ref()?, position)
    }

    fn window_pointer(&mut self, event: &PointerEvent) {
        match event.kind {
            PointerEventKind::Motion { .. } => {
                let before = self.mouse.position.and_then(|at| self.card_under(at));
                self.mouse.position = Some(event.position);
                if before != self.card_under(event.position) {
                    self.draw();
                }
            }
            PointerEventKind::Leave { .. } => {
                if self.mouse.position.take().is_some() {
                    self.draw();
                }
            }
            PointerEventKind::Press { button, time, .. } => {
                let hint = self.layout.as_ref().and_then(|layout| {
                    let index = pointer::hint_at(layout, event.position)?;
                    Some(self.frame.hints.get(index)?.key)
                });
                if let Some(click) = hint.and_then(|key| pointer::press_hint(button, key)) {
                    self.clicks.push_back(click);
                    return;
                }
                let card = self.layout.as_ref().and_then(|layout| {
                    let index = pointer::card_at(layout, event.position)?;
                    let card = self.frame.cards.get(layout.first_card + index)?;
                    Some(card.key.clone())
                });
                self.clicks
                    .extend(self.mouse.press(button, card, self.modifiers.ctrl, time));
            }
            PointerEventKind::Axis { vertical, .. } => {
                let cards = self.mouse.scroll(vertical);
                self.scroll(cards);
            }
            _ => {}
        }
    }

    /// Holding a key repeats movement and editing, never a commitment: a held
    /// Enter must not activate twice, nor a held Escape unwind every Layer.
    fn queue_repeat(&mut self, event: KeyEvent) {
        if repeats(event.keysym) {
            self.queue_key(event, true);
        }
    }

    fn queue_key(&mut self, event: KeyEvent, held: bool) {
        if let Some(key) = neutral_key(event, self.modifiers) {
            self.keys.push_back(Press { key, held });
        }
    }
}

/// A key as it arrived. Only here is a held key told from a pressed one.
#[derive(Clone, Copy)]
struct Press {
    key: Key,
    held: bool,
}

/// A held Backspace clears typed text and stops at the last commitment;
/// removing that takes a press of its own (§12). A shortcut is a commitment
/// too: holding it must not skip song after song. Asked as each key is handled,
/// since the keys queued ahead of it decide whether text is left.
/// What makes one panel the same panel as another: the labels of its fields,
/// and its heading where that is fixed text. A bound heading or value is the
/// panel's own live content, so it is not part of the shape.
fn panel_shape(panel: &PresentedPanel) -> Vec<String> {
    let mut shape: Vec<String> = panel.spec.fields.iter().map(|f| f.label.clone()).collect();
    if panel.spec.heading.binding.is_none() {
        shape.push(panel.spec.heading.value.clone());
    }
    shape.push(panel.spec.visual.is_some().to_string());
    shape
}

fn stops_at_commitment(core: &impl Session, press: Press, intent: &Intent) -> bool {
    press.held
        && match intent {
            Intent::DeleteBackward => core.buffer_is_empty(),
            Intent::Shortcut(_) => true,
            _ => false,
        }
}

/// Applies the queued keys, calling `present` wherever a frame is owed.
/// Returns whether one of them ended the session.
fn handle_keys<C: Session, S>(
    core: &mut C,
    state: &mut S,
    queue: impl Fn(&mut S) -> &mut VecDeque<Press>,
    mut present: impl FnMut(&mut C, &mut S),
) -> bool {
    while let Some(press) = queue(state).pop_front() {
        let Some(intent) = core.resolve_key(press.key) else {
            continue;
        };
        if stops_at_commitment(core, press, &intent) {
            continue;
        }
        let edits_text = is_text_edit(&intent);
        if core.handle_intent(intent) == IntentOutcome::Exited {
            return true;
        }
        // Keys pile up behind a slow frame. Only the text after the last edit
        // is worth searching for; anything else waiting, an activation or a
        // Cursor move, must first see these results. An edit that is about to
        // be ignored will not draw, so it does not count.
        let next = queue(state).front().copied();
        if edits_text
            && next.is_some_and(|next| {
                core.resolve_key(next.key).is_some_and(|intent| {
                    is_text_edit(&intent) && !stops_at_commitment(core, next, &intent)
                })
            })
        {
            continue;
        }
        present(core, state);
    }
    false
}

/// Returns whether the click ended the session. What follows the pointing
/// happens only if the Cursor got there: keys handled first may have replaced
/// the card, and acting on whatever took its place would be a misfire.
fn handle_click(core: &mut impl Session, click: Click) -> bool {
    if let Some(card) = click.card {
        let _ = core.handle_intent(Intent::PointAt(card.clone()));
        if core.cursor() != Some(&card) {
            return false;
        }
    }
    click
        .then
        .is_some_and(|intent| core.handle_intent(intent) == IntentOutcome::Exited)
}

/// The report follows `present`: Wayland's layout has selected the exact
/// viewport it will paint, including the cursor-preserving scroll position.
fn present_and_report(core: &mut impl Session, frontend: &mut WaylandFrontend) {
    let shown = core.frame();
    frontend.present(
        EntryView {
            tokens: &shown.tokens,
            pinned: shown.pinned,
            tail: &shown.tail,
            text_cursor: shown.text_cursor,
            ghost: shown.ghost.as_deref(),
            placeholder: shown.placeholder.as_deref(),
            busy: shown.busy.as_deref(),
        },
        shown.panel.as_ref(),
        &shown.cards,
        &shown.sections,
        &shown.hints,
    );
    report(core, frontend);
}

fn report(core: &mut impl Session, frontend: &mut WaylandFrontend) {
    if !frontend.visible_cards.is_subset(&frontend.reported) {
        frontend.details_due = true;
    }
    frontend.reported.clone_from(&frontend.visible_cards);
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
        hints: &[PresentedHint],
    ) {
        self.frame.hints = hints.to_vec();
        // A chip that was not there fades in, but not the first frame's: the
        // window's own fade covers that.
        if self.pose.is_some() && entry.tokens.len() > self.chips_seen {
            self.chip_since = Some(Instant::now());
        }
        self.chips_seen = entry.tokens.len();
        self.frame.tokens = entry.tokens.to_vec();
        self.frame.pinned = entry.pinned;
        self.frame.tail = entry.tail.to_string();
        self.frame.text_cursor = entry.text_cursor;
        self.frame.ghost = entry.ghost.map(str::to_string);
        self.frame.placeholder = entry.placeholder.map(str::to_string);
        self.frame.busy = entry.busy.map(str::to_string);
        // A panel that became another kind of panel fades in. A value changing
        // inside the same panel (a new track in the player) does not: that is
        // the panel doing its job.
        let shape = panel.map(panel_shape);
        if self.pose.is_some() && shape.is_some() && shape != self.panel_shape {
            self.panel_since = Some(Instant::now());
        }
        self.panel_shape = shape;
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

/// Edits to the Entry that need no results to act on.
fn is_text_edit(intent: &Intent) -> bool {
    matches!(intent, Intent::Insert(_) | Intent::DeleteBackward)
}

fn slot_size(width: u32, height: u32) -> usize {
    width as usize * height as usize * 4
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
        trace::mark("frame_callback");
        self.frame_pending = false;
        if self.animating {
            self.draw();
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
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        trace::mark("configure");
        if let Some(backdrop) = &self.backdrop
            && backdrop.layer.wl_surface() == layer.wl_surface()
        {
            backdrop.configure(configure.new_size);
            return;
        }
        // The first configure reports the output, and is answered by sizing
        // the surface to fit it. The one after that is the surface's own.
        if !self.sized {
            self.sized = true;
            if self.toasts {
                self.metrics = Metrics::toasts(configure.new_size);
                layer.set_anchor(Anchor::TOP | Anchor::RIGHT);
                layer.set_margin(self.metrics.margin(), theme::TOAST_MARGIN as i32, 0, 0);
            } else {
                self.metrics = Metrics::for_output(configure.new_size);
                layer.set_anchor(Anchor::TOP);
                layer.set_margin(self.metrics.margin(), 0, 0, 0);
            }
            layer.set_size(self.metrics.width, self.metrics.surface_height);
            layer.commit();
            // The layout so far was made at the default width.
            self.redraw();
            return;
        }
        // Zero means the size is the client's to choose.
        let height = NonZeroU32::new(configure.new_size.1)
            .map_or(self.metrics.surface_height, NonZeroU32::get);
        if self.surface_height != Some(height) {
            // The first buffers start blank; after a change of size, reused
            // pool memory may be painted anywhere.
            if self.surface_height.is_some() {
                self.painted_height = height;
            }
            self.surface_height = Some(height);
            // Nothing on screen matches yet, so the whole surface is damaged.
            self.shown_height = height;
        }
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
        if capability == Capability::Pointer && self.pointer.is_none() {
            let image = self.compositor.create_surface(qh);
            self.pointer = self
                .seat_state
                .get_pointer_with_theme::<_, ()>(
                    qh,
                    &seat,
                    self.shm.wl_shm(),
                    image,
                    ThemeSpec::default(),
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
        if capability == Capability::Pointer {
            // Dropping it releases it.
            self.pointer = None;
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
        self.queue_key(event, false);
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

impl PointerHandler for WaylandFrontend {
    fn pointer_frame(
        &mut self,
        conn: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            // The pointer's image is the entered client's to set. Unset, it
            // stays as the window beneath left it: a text beam, or hidden.
            if matches!(event.kind, PointerEventKind::Enter { .. })
                && let Some(pointer) = &self.pointer
            {
                let _ = pointer.set_cursor(conn, CursorIcon::Default);
            }
            if &event.surface == self.layer.wl_surface() {
                self.window_pointer(event);
            } else if matches!(event.kind, PointerEventKind::Press { .. }) {
                // The only other surface is the backdrop: a press outside.
                self.closed = true;
            }
        }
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
                gauges: Default::default(),
                primary_matches: Vec::new(),
                supporting_matches: Vec::new(),
                glyph: "f".to_string(),
                primary: name.to_string(),
                markers: Vec::new(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                bound_unavailable: Default::default(),
                visual: None,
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
                        progress: None,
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
    use manifold_provider::{Provider, SearchResult, SigilCandidate, SourceAccess};
    use manifold_vocab::{Modifier, ModifierId, Registrations, ScopeName};

    /// A Provider with one Modifier, enough to make a commitment.
    struct Lua;

    impl Provider for Lua {
        fn completes(&self) -> Option<&dyn manifold_provider::Completes> {
            Some(self)
        }

        fn registrations(&self) -> Registrations {
            Registrations {
                scope: Some(ScopeName("files".to_string())),
                ..Registrations::default()
            }
        }

        fn search(&self, _: &str, _: &[ModifierId], _: &dyn SourceAccess) -> SearchResult {
            SearchResult::default()
        }
    }

    impl manifold_provider::Completes for Lua {
        fn modifier_candidates(&self, partial: &str) -> Vec<SigilCandidate> {
            ["lua"]
                .iter()
                .filter(|name| name.starts_with(partial))
                .map(|name| {
                    SigilCandidate::Modifier(Modifier::new(
                        ModifierId::from_str(name),
                        &format!("#{name}"),
                        "#",
                    ))
                })
                .collect()
        }
    }

    fn committed_then_typed(text: &str) -> Core {
        let mut core = Core::new(vec![Box::new(Lua)], Vec::new(), Vec::new()).unwrap();
        for character in "#lua ".chars().chain(text.chars()) {
            core.handle_intent(Intent::Insert(character));
            core.render();
        }
        assert_eq!(core.committed_tokens().len(), 1);
        core
    }

    /// Runs the queued Backspaces, returning the tail as each frame showed it.
    fn backspaces(core: &mut Core, held: &[bool]) -> Vec<String> {
        let mut keys: VecDeque<Press> = held
            .iter()
            .map(|&held| Press {
                key: Key::named(NamedKey::Backspace),
                held,
            })
            .collect();
        let mut frames = Vec::new();
        let mut session = LocalSession::new(core);
        handle_keys(
            &mut session,
            &mut (&mut keys, &mut frames),
            |state| state.0,
            |session, state| state.1.push(session.frame().tail.clone()),
        );
        frames
    }

    #[test]
    fn a_held_backspace_clears_text_and_stops_at_the_chip() {
        let mut core = committed_then_typed("ab");

        let frames = backspaces(&mut core, &[false, true, true, true]);

        assert_eq!(core.entry().buffer(), "");
        assert_eq!(core.committed_tokens().len(), 1);
        // The ignored repeats must not swallow the frame showing the cleared
        // text.
        assert_eq!(frames.last().map(String::as_str), Some(""));
    }

    #[test]
    fn a_fresh_press_after_the_hold_removes_the_chip() {
        let mut core = committed_then_typed("a");
        backspaces(&mut core, &[false, true]);

        backspaces(&mut core, &[false]);

        assert!(core.committed_tokens().is_empty());
    }

    #[test]
    fn with_nothing_typed_one_press_removes_the_chip() {
        let mut core = committed_then_typed("");

        backspaces(&mut core, &[false]);

        assert!(core.committed_tokens().is_empty());
    }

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

    #[test]
    fn a_panel_with_new_values_is_the_same_panel_but_a_different_panel_is_not() {
        let mut bound = fixtures::panel(2);
        let before = panel_shape(&bound);
        bound.spec.fields[0].value.value = "changed".to_string();
        assert_eq!(
            panel_shape(&bound),
            before,
            "a value changing is not a new panel"
        );
        assert_ne!(panel_shape(&fixtures::panel(3)), before);
    }
}
