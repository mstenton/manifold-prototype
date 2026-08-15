//! A layer-shell Frontend (§4): it turns Core's borrowed presentation into a
//! `wl_shm` surface and translates compositor keys into Core's neutral `Key`.
//!
//! SCTK's keyboard support deliberately brings libxkbcommon through its
//! `xkbcommon` feature. Wayland keymaps arrive as xkb keymap file descriptors;
//! SCTK owns that protocol detail so no xkb type crosses this Frontend boundary.
//!
//! This Frontend's interim ten-card viewport is an honest degradation (§15),
//! not a result limit: Core owns ordering (§10.6), and result limits belong to
//! composition (§9.3). Until Core owns that limit, this Frontend paints fewer
//! cards than it receives while retaining the Cursor's card in its viewport.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    error::Error,
    num::NonZeroU32,
    path::PathBuf,
};

use calloop::EventLoop;
use calloop_wayland_source::WaylandSource;
use cosmic_text::{
    Attrs, Buffer, Color as TextColor, Family, FontSystem, Metrics, Shaping, SwashCache,
    fontdb::Source,
};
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
    shm::{
        Shm, ShmHandler,
        slot::{Slot, SlotPool},
    },
};
use tiny_skia::{Color, Paint, PixmapMut, Rect as SkiaRect, Transform};
use wayland_client::{
    Connection, QueueHandle,
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_seat, wl_shm, wl_surface},
};

const WIDTH: u32 = 980;
const ENTRY_SCREEN_Y: i32 = 264;
const TOP_CHROME: u32 = 20;
const SURFACE_MARGIN: i32 = ENTRY_SCREEN_Y - TOP_CHROME as i32;
const ENTRY_HEIGHT: u32 = 40;
const BOTTOM_CHROME: u32 = 20;
const INITIAL_SLOT_HEIGHT: u32 = TOP_CHROME + ENTRY_HEIGHT + BOTTOM_CHROME;
const CARD_GAP: u32 = 6;
const MAX_VISIBLE_CARDS: usize = 10;
const CARD_PADDING_Y: u32 = 8;
const CARD_PADDING_X: i32 = 24;
const TEXT_SIZE: f32 = 16.0;
const LINE_HEIGHT: f32 = 22.0;
const PRIMARY_FONT: &str = "/usr/share/fonts/noto/NotoSans-Regular.ttf";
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
    /// A heading is painted inside the following card's allocation, with its
    /// own subdued treatment rather than becoming a selectable card row.
    section_headings: BTreeMap<manifold_vocab::CardKey, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Geometry {
    height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EntryLayout {
    rect: Rect,
    text_x: i32,
    text_y: i32,
    cursor_y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CardLayout {
    rect: Rect,
    text_x: i32,
    text_y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PanelLayout {
    rect: Rect,
    text_x: i32,
    text_y: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Layout {
    geometry: Geometry,
    entry: EntryLayout,
    panel: Option<PanelLayout>,
    first_card: usize,
    cards: Vec<CardLayout>,
}

impl Layout {
    fn anchor(&self) -> i32 {
        SURFACE_MARGIN + self.entry.rect.y
    }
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
    slots: [Slot; 2],
    slot_size: usize,
    queue: Option<QueueHandle<Self>>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    modifiers: SeatModifiers,
    frame: Frame,
    visible_cards: BTreeSet<manifold_vocab::CardKey>,
    viewport_start: usize,
    geometry: Option<Geometry>,
    awaiting: Option<Layout>,
    acknowledged: Option<(u32, u32)>,
    next_slot: usize,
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

    // The slots begin at the entry-only size. `request_layout` grows them from
    // measured content before a newly configured surface can be drawn.
    let slot_size = slot_size(INITIAL_SLOT_HEIGHT);
    let mut pool = SlotPool::new(slot_size * 2, &shm)?;
    let first = pool.new_slot(slot_size)?;
    pool.raw_data_mut(&first).fill(0);
    let second = pool.new_slot(slot_size)?;
    pool.raw_data_mut(&second).fill(0);

    let mut frontend =
        WaylandFrontend::new(&globals, &qh, shm, layer, pool, [first, second], slot_size)?;
    frontend.queue = Some(qh);
    present_and_report(&mut core, &mut frontend);

    let mut event_loop: EventLoop<WaylandFrontend> = EventLoop::try_new()?;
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
        slots: [Slot; 2],
        slot_size: usize,
    ) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            registry_state: RegistryState::new(globals),
            output_state: OutputState::new(globals, qh),
            seat_state: SeatState::new(globals, qh),
            shm,
            layer,
            pool,
            slots,
            slot_size,
            queue: None,
            keyboard: None,
            modifiers: SeatModifiers::default(),
            frame: Frame::default(),
            visible_cards: BTreeSet::new(),
            viewport_start: 0,
            geometry: None,
            awaiting: None,
            acknowledged: None,
            next_slot: 0,
            keys: VecDeque::new(),
            events: VecDeque::new(),
            font_system: explicit_font_system()?,
            swash_cache: SwashCache::new(),
            exit_after_first_frame: std::env::var_os("MANIFOLD_WAYLAND_ONESHOT").is_some(),
            closed: false,
        })
    }

    fn request_layout(&mut self, layout: Layout) {
        assert_eq!(
            layout.anchor(),
            ENTRY_SCREEN_Y,
            "Entry screen anchor must remain invariant"
        );
        let geometry = layout.geometry;
        self.ensure_slot_size(geometry.height)
            .expect("Wayland shm pool must grow for measured card content");
        self.awaiting = Some(layout);
        self.layer.set_size(WIDTH, geometry.height);
        self.layer.commit();
    }

    fn ensure_slot_size(&mut self, height: u32) -> std::io::Result<()> {
        let required = slot_size(height);
        if required <= self.slot_size {
            return Ok(());
        }
        let first = self.pool.new_slot(required)?;
        self.pool.raw_data_mut(&first).fill(0);
        let second = self.pool.new_slot(required)?;
        self.pool.raw_data_mut(&second).fill(0);
        self.slots = [first, second];
        self.slot_size = required;
        Ok(())
    }

    fn redraw(&mut self) {
        let cursor = self
            .frame
            .cards
            .iter()
            .position(|card| card.cursor)
            .unwrap_or(0);
        let (viewport_start, layout) = layout_for_cards_with_panel(
            &mut self.font_system,
            self.frame.panel.as_ref(),
            &self.frame.cards,
            &self.frame.section_headings,
            self.viewport_start,
            cursor,
        );
        self.viewport_start = viewport_start;
        self.visible_cards = self.frame.cards[layout.first_card..]
            .iter()
            .take(layout.cards.len())
            .map(|card| card.key.clone())
            .collect();
        let geometry = layout.geometry;
        if self.geometry == Some(geometry) && self.acknowledged == Some((WIDTH, geometry.height)) {
            self.draw(&layout);
        } else {
            self.request_layout(layout);
        }
    }

    fn draw(&mut self, layout: &Layout) {
        let Some(qh) = self.queue.clone() else {
            return;
        };
        let geometry = layout.geometry;
        // A buffer is never attached until a configure for this exact
        // geometry has been acknowledged.
        if self.acknowledged != Some((WIDTH, geometry.height)) {
            return;
        }
        let slot = &self.slots[self.next_slot];
        let buffer = self
            .pool
            .create_buffer_in(
                slot,
                WIDTH as i32,
                geometry.height as i32,
                (WIDTH * 4) as i32,
                wl_shm::Format::Argb8888,
            )
            .expect("measured layout must fit its resized shm slot");
        self.next_slot = (self.next_slot + 1) % self.slots.len();
        let Some(canvas) = buffer.canvas(&mut self.pool) else {
            return;
        };
        paint_surface(
            canvas,
            layout,
            &self.frame,
            &mut self.font_system,
            &mut self.swash_cache,
        );
        self.layer
            .wl_surface()
            .damage_buffer(0, 0, WIDTH as i32, geometry.height as i32);
        self.layer
            .wl_surface()
            .frame(&qh, FrameCallbackData(self.layer.wl_surface().clone()));
        if buffer.attach_to(self.layer.wl_surface()).is_ok() {
            self.layer.commit();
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
        let unavailable: Vec<_> = sections
            .iter()
            .filter_map(|section| section.unavailable.as_ref())
            .map(|reason| reason.text().to_string())
            .collect();
        if !unavailable.is_empty() {
            let panel = self.frame.panel.get_or_insert_with(|| PresentedPanel {
                spec: manifold_vocab::PanelSpec {
                    heading: manifold_vocab::PanelValue {
                        value: "Unavailable".to_string(),
                        binding: None,
                    },
                    visual: None,
                    fields: Vec::new(),
                },
                bound_unavailable: Default::default(),
            });
            panel.spec.fields.push(manifold_vocab::PanelField {
                label: "Unavailable".to_string(),
                value: manifold_vocab::PanelValue {
                    value: unavailable.join(", "),
                    binding: None,
                },
            });
        }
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
    for (name, path) in [("emoji", EMOJI_FONT), ("CJK", CJK_FONT)] {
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

#[cfg(test)]
fn layout(card_heights: &[u32], first_card: usize) -> Layout {
    layout_with_panel(card_heights, first_card, None)
}

fn layout_with_panel(card_heights: &[u32], first_card: usize, panel_height: Option<u32>) -> Layout {
    let first_card = first_card.min(card_heights.len());
    let card_heights =
        &card_heights[first_card..card_heights.len().min(first_card + MAX_VISIBLE_CARDS)];
    let entry_y = TOP_CHROME as i32;
    let entry = EntryLayout {
        rect: Rect {
            x: 0,
            y: entry_y,
            width: WIDTH,
            height: ENTRY_HEIGHT,
        },
        text_x: CARD_PADDING_X,
        text_y: entry_y + 8,
        cursor_y: entry_y + 5,
    };
    let panel = panel_height.map(|height| PanelLayout {
        rect: Rect {
            x: 0,
            y: entry.rect.y + entry.rect.height as i32 + CARD_GAP as i32,
            width: WIDTH,
            height,
        },
        text_x: CARD_PADDING_X,
        text_y: entry.rect.y + entry.rect.height as i32 + CARD_GAP as i32 + CARD_PADDING_Y as i32,
    });
    let geometry = Geometry {
        height: layout_height_with_panel(card_heights, panel_height),
    };
    let mut cards = Vec::with_capacity(card_heights.len());
    let mut y = panel
        .map(|panel| panel.rect.y + panel.rect.height as i32 + CARD_GAP as i32)
        .unwrap_or(entry.rect.y + entry.rect.height as i32 + BOTTOM_CHROME as i32);
    for height in card_heights {
        cards.push(CardLayout {
            rect: Rect {
                x: 0,
                y,
                width: WIDTH,
                height: *height,
            },
            text_x: CARD_PADDING_X,
            text_y: y + CARD_PADDING_Y as i32,
        });
        y += *height as i32 + CARD_GAP as i32;
    }
    Layout {
        geometry,
        entry,
        panel,
        first_card,
        cards,
    }
}

#[cfg(test)]
fn layout_for_cards(
    font_system: &mut FontSystem,
    cards: &[PresentedCard],
    current_viewport_start: usize,
    cursor: usize,
) -> (usize, Layout) {
    let card_heights: Vec<_> = cards
        .iter()
        .map(|card| card_height(font_system, card))
        .collect();
    let start = viewport_start(current_viewport_start, card_heights.len(), cursor);
    (start, layout(&card_heights, start))
}

fn layout_for_cards_with_panel(
    font_system: &mut FontSystem,
    panel: Option<&PresentedPanel>,
    cards: &[PresentedCard],
    headings: &BTreeMap<manifold_vocab::CardKey, String>,
    current_viewport_start: usize,
    cursor: usize,
) -> (usize, Layout) {
    let card_heights: Vec<_> = cards
        .iter()
        .map(|card| rendered_card_height(font_system, card, headings.get(&card.key)))
        .collect();
    let start = viewport_start(current_viewport_start, card_heights.len(), cursor);
    let panel_height = panel.map(|panel| measured_height(font_system, &panel_text(panel)));
    (start, layout_with_panel(&card_heights, start, panel_height))
}

fn viewport_start(current: usize, card_count: usize, cursor: usize) -> usize {
    let current = current.min(card_count.saturating_sub(MAX_VISIBLE_CARDS));
    if cursor < current {
        cursor
    } else if cursor >= current + MAX_VISIBLE_CARDS {
        cursor + 1 - MAX_VISIBLE_CARDS
    } else {
        current
    }
}

fn stacked_height(card_heights: &[u32]) -> u32 {
    card_heights.iter().sum::<u32>() + card_heights.len().saturating_sub(1) as u32 * CARD_GAP
}

fn layout_height(card_heights: &[u32]) -> u32 {
    TOP_CHROME + ENTRY_HEIGHT + BOTTOM_CHROME + stacked_height(card_heights)
}

fn layout_height_with_panel(card_heights: &[u32], panel_height: Option<u32>) -> u32 {
    layout_height(card_heights)
        + panel_height
            .map(|height| height + CARD_GAP * 2)
            .unwrap_or(0)
}

fn slot_size(height: u32) -> usize {
    WIDTH as usize * height as usize * 4
}

fn measured_height(font_system: &mut FontSystem, text: &str) -> u32 {
    let mut buffer = text_buffer(font_system, text);
    buffer.shape_until_scroll(font_system, false);
    let content = buffer
        .layout_runs()
        .map(|run| run.line_height.ceil() as u32)
        .sum::<u32>()
        .max(LINE_HEIGHT.ceil() as u32);
    content + CARD_PADDING_Y * 2
}

fn card_height(font_system: &mut FontSystem, card: &PresentedCard) -> u32 {
    let mut text = card_primary(card);
    for line in &card.spec.supporting {
        text.push('\n');
        text.push_str(line);
    }
    measured_height(font_system, &text)
}

fn rendered_card_height(
    font_system: &mut FontSystem,
    card: &PresentedCard,
    heading: Option<&String>,
) -> u32 {
    card_height(font_system, card)
        + heading
            .map(|heading| measured_height(font_system, heading) - CARD_PADDING_Y * 2)
            .unwrap_or(0)
}

fn card_primary(card: &PresentedCard) -> String {
    let markers = card.spec.markers.join("");
    let markers = if markers.is_empty() {
        String::new()
    } else {
        format!(" [{markers}]")
    };
    let unavailable = card
        .unavailable
        .as_ref()
        .map(|reason| format!("\nunavailable: {}", reason.text()))
        .unwrap_or_default();
    format!(
        "{} {}{}{}",
        card.spec.glyph, card.spec.primary, markers, unavailable
    )
}

fn panel_text(panel: &PresentedPanel) -> String {
    let visual = panel
        .spec
        .visual
        .as_ref()
        .map(|visual| format!("{} ", visual.glyph))
        .unwrap_or_default();
    std::iter::once(format!("{visual}{}", panel.spec.heading.value))
        .chain(
            panel
                .spec
                .fields
                .iter()
                .map(|field| format!("{}: {}", field.label, field.value.value)),
        )
        .collect::<Vec<_>>()
        .join("\n")
}

fn text_buffer(font_system: &mut FontSystem, text: &str) -> Buffer {
    let mut buffer = Buffer::new(font_system, Metrics::new(TEXT_SIZE, LINE_HEIGHT));
    buffer.set_size(Some((WIDTH - 2 * CARD_PADDING_X as u32) as f32), None);
    buffer.set_text(
        text,
        &Attrs::new().family(Family::Name("Noto Sans")),
        Shaping::Advanced,
        None,
    );
    buffer
}

fn paint_surface(
    canvas: &mut [u8],
    layout: &Layout,
    frame: &Frame,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
) {
    {
        let mut pixmap = PixmapMut::from_bytes(canvas, WIDTH, layout.geometry.height)
            .expect("surface dimensions fit canvas");
        pixmap.fill(Color::from_rgba8(0, 0, 0, 0));
        for (card, card_layout) in frame
            .cards
            .iter()
            .skip(layout.first_card)
            .zip(&layout.cards)
        {
            card_background(&mut pixmap, card_layout.rect, card);
        }
        if let (Some(panel), Some(panel_layout)) = (&frame.panel, layout.panel) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(28, 28, 28, 235));
            fill_rect(&mut pixmap, panel_layout.rect, &paint);
            let _ = panel;
        }
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(34, 34, 34, 245));
        fill_rect(&mut pixmap, layout.entry.rect, &paint);
    }

    for (card, card_layout) in frame
        .cards
        .iter()
        .skip(layout.first_card)
        .zip(&layout.cards)
    {
        let heading = frame.section_headings.get(&card.key);
        let heading_height = heading
            .map(|heading| measured_height(font_system, heading) - CARD_PADDING_Y * 2)
            .unwrap_or(0);
        if let Some(heading) = heading {
            draw_text(
                canvas,
                card_layout.text_x,
                card_layout.text_y,
                heading,
                TextColor::rgb(142, 164, 190),
                font_system,
                swash_cache,
            );
        }
        let primary = card_primary(card);
        draw_text(
            canvas,
            card_layout.text_x,
            card_layout.text_y + heading_height as i32,
            &primary,
            TextColor::rgb(238, 238, 238),
            font_system,
            swash_cache,
        );
        let mut y = card_layout.text_y + measured_height(font_system, &primary) as i32
            - (CARD_PADDING_Y * 2) as i32;
        // Dim text is this Frontend's provisional supporting-line theme;
        // providers supply only the complete text (§10.2, §10.3).
        for line in &card.spec.supporting {
            draw_text(
                canvas,
                card_layout.text_x,
                y,
                line,
                TextColor::rgb(166, 166, 166),
                font_system,
                swash_cache,
            );
            y += measured_height(font_system, line) as i32 - (CARD_PADDING_Y * 2) as i32;
        }
    }
    if let (Some(panel), Some(panel_layout)) = (&frame.panel, layout.panel) {
        draw_text(
            canvas,
            panel_layout.text_x,
            panel_layout.text_y,
            &panel_text(panel),
            TextColor::rgb(210, 210, 210),
            font_system,
            swash_cache,
        );
    }
    draw_entry(canvas, layout.entry, frame, font_system, swash_cache);
}

fn card_background(pixmap: &mut PixmapMut<'_>, rect: Rect, card: &PresentedCard) {
    let mut paint = Paint::default();
    let color = if card.cursor {
        Color::from_rgba8(73, 92, 116, 245)
    } else if card.selected {
        Color::from_rgba8(61, 74, 88, 245)
    } else {
        Color::from_rgba8(24, 24, 24, 235)
    };
    paint.set_color(color);
    fill_rect(pixmap, rect, &paint);
}

fn draw_entry(
    canvas: &mut [u8],
    layout: EntryLayout,
    frame: &Frame,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
) {
    let mut x = layout.text_x;
    for (glyph, label) in &frame.tokens {
        let token = format!("[{glyph} {label}] ");
        x += draw_text(
            canvas,
            x,
            layout.text_y,
            &token,
            TextColor::rgb(203, 214, 230),
            font_system,
            swash_cache,
        );
    }
    let cursor_bytes = frame.text_cursor.min(frame.tail.len());
    let prefix = &frame.tail[..cursor_bytes];
    let cursor_x = x + text_width(font_system, prefix);
    x += draw_text(
        canvas,
        x,
        layout.text_y,
        &frame.tail,
        TextColor::rgb(248, 248, 248),
        font_system,
        swash_cache,
    );
    if let Some(ghost) = &frame.ghost {
        draw_text(
            canvas,
            x,
            layout.text_y,
            ghost,
            TextColor::rgba(150, 150, 150, 150),
            font_system,
            swash_cache,
        );
    }
    let mut pixmap =
        PixmapMut::from_bytes(canvas, WIDTH, (canvas.len() / 4 / WIDTH as usize) as u32)
            .expect("surface dimensions fit canvas");
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(248, 248, 248, 255));
    fill_rect(
        &mut pixmap,
        Rect {
            x: cursor_x,
            y: layout.cursor_y,
            width: 1,
            height: LINE_HEIGHT as u32,
        },
        &paint,
    );
    let _ = x;
}

fn text_width(font_system: &mut FontSystem, text: &str) -> i32 {
    let mut buffer = text_buffer(font_system, text);
    buffer.shape_until_scroll(font_system, false);
    buffer
        .layout_runs()
        .flat_map(|run| run.glyphs.iter())
        .map(|glyph| glyph.x + glyph.w)
        .fold(0.0, f32::max)
        .round() as i32
}

fn draw_text(
    canvas: &mut [u8],
    x: i32,
    y: i32,
    text: &str,
    color: TextColor,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
) -> i32 {
    let width = text_width(font_system, text);
    let mut buffer = text_buffer(font_system, text);
    buffer.shape_until_scroll(font_system, false);
    buffer.draw(
        font_system,
        swash_cache,
        color,
        |glyph_x, glyph_y, _, _, glyph_color| {
            let pixel_x = x + glyph_x;
            let pixel_y = y + glyph_y;
            if pixel_x < 0 || pixel_y < 0 || pixel_x >= WIDTH as i32 {
                return;
            }
            let offset = (pixel_y as usize * WIDTH as usize + pixel_x as usize) * 4;
            if offset + 3 < canvas.len() {
                let source = premultiplied_bgra(glyph_color.as_rgba());
                // wl_shm's ARGB8888 bytes are premultiplied. cosmic-text gives
                // mask coverage as alpha with the requested foreground colour.
                // Glyph raster passes can overlap, so source-copy would erase
                // previously painted card pixels wherever coverage is low.
                blend_premultiplied_bgra(&mut canvas[offset..offset + 4], source);
            }
        },
    );
    width
}

fn premultiplied_bgra([red, green, blue, alpha]: [u8; 4]) -> [u8; 4] {
    let premultiply = |component| component as u16 * alpha as u16 / 255;
    [
        premultiply(blue) as u8,
        premultiply(green) as u8,
        premultiply(red) as u8,
        alpha,
    ]
}

fn blend_premultiplied_bgra(destination: &mut [u8], source: [u8; 4]) {
    let inverse_alpha = u16::from(255 - source[3]);
    for component in 0..4 {
        destination[component] = source[component]
            .saturating_add((u16::from(destination[component]) * inverse_alpha / 255) as u8);
    }
}

fn fill_rect(pixmap: &mut PixmapMut<'_>, rect: Rect, paint: &Paint) {
    if let Some(rect) = SkiaRect::from_xywh(
        rect.x as f32,
        rect.y as f32,
        rect.width as f32,
        rect.height as f32,
    ) {
        pixmap.fill_rect(rect, paint, Transform::identity(), None);
    }
}

fn neutral_key(event: KeyEvent, modifiers: SeatModifiers) -> Option<Key> {
    let key = match event.keysym {
        Keysym::Up => Key::named(NamedKey::Up),
        Keysym::Down => Key::named(NamedKey::Down),
        Keysym::Left => Key::named(NamedKey::Left),
        Keysym::Right => Key::named(NamedKey::Right),
        Keysym::Return => Key::named(NamedKey::Enter),
        Keysym::Escape => Key::named(NamedKey::Escape),
        Keysym::Tab => Key::named(NamedKey::Tab),
        Keysym::BackSpace => Key::named(NamedKey::Backspace),
        _ => Key::char(event.utf8?.chars().next()?),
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
        let Some(layout) = self.awaiting.take() else {
            return;
        };
        let geometry = layout.geometry;
        let width = NonZeroU32::new(configure.new_size.0).map_or(WIDTH, NonZeroU32::get);
        let height = NonZeroU32::new(configure.new_size.1).map_or(geometry.height, NonZeroU32::get);
        self.acknowledged = Some((width, height));
        if (width, height) == (WIDTH, geometry.height) {
            self.geometry = Some(geometry);
            self.draw(&layout);
        } else {
            self.request_layout(layout);
        }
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
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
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
        self.queue_key(event);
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
mod tests {
    use super::*;

    #[test]
    fn entry_anchor_is_invariant_as_variable_card_heights_change() {
        let frames = [
            layout(&[38], 0),
            layout(&[38, 52, 41], 0),
            layout(&[38, 52, 41, 67, 44], 0),
            layout(&[38; 20], 10),
            layout(&[38, 52], 0),
        ];
        let frame = Frame::default();
        let mut font_system = FontSystem::new();
        let mut swash_cache = SwashCache::new();

        for layout in &frames {
            let mut canvas = vec![0; (WIDTH * layout.geometry.height * 4) as usize];
            paint_surface(
                &mut canvas,
                layout,
                &frame,
                &mut font_system,
                &mut swash_cache,
            );
            let painted_y = entry_painted_y(&canvas, layout.geometry.height)
                .expect("Entry background must be painted into the surface");
            assert_eq!(painted_y, TOP_CHROME as i32);
            assert_eq!(SURFACE_MARGIN + painted_y, ENTRY_SCREEN_Y);
        }
    }

    #[test]
    fn context_panel_growth_leaves_the_entry_anchor_fixed() {
        let absent = layout_with_panel(&[38], 0, None);
        let present = layout_with_panel(&[38], 0, Some(90));
        assert_eq!(absent.anchor(), ENTRY_SCREEN_Y);
        assert_eq!(present.anchor(), ENTRY_SCREEN_Y);
        assert_eq!(absent.entry, present.entry);
        assert!(present.cards[0].rect.y > absent.cards[0].rect.y);
    }

    #[test]
    fn cap_paints_exactly_ten_cards() {
        let frame = layout(&[38; 12], 0);
        assert_eq!(frame.cards.len(), MAX_VISIBLE_CARDS);
    }

    #[test]
    fn viewport_scrolls_only_when_cursor_crosses_an_edge() {
        let down_past_tenth = viewport_start(0, 20, 10);
        assert_eq!(down_past_tenth, 1);
        assert_eq!(viewport_start(down_past_tenth, 20, 9), 1);
        assert_eq!(viewport_start(down_past_tenth, 20, 1), 1);
        assert_eq!(viewport_start(down_past_tenth, 20, 0), 0);
    }

    #[test]
    fn glyph_pixels_are_premultiplied_and_composited_source_over() {
        assert_eq!(premultiplied_bgra([255, 255, 255, 0]), [0, 0, 0, 0]);
        let mut card_background = [24, 24, 24, 235];
        let source = premultiplied_bgra([238, 238, 238, 128]);

        blend_premultiplied_bgra(&mut card_background, source);

        assert_ne!(card_background, source);
        assert_eq!(card_background[3], 245);
        assert!(
            card_background[..3]
                .iter()
                .all(|component| *component > source[0])
        );

        let before = card_background;
        blend_premultiplied_bgra(&mut card_background, [0, 0, 0, 0]);
        assert_eq!(card_background, before);
    }

    #[test]
    fn supporting_lines_increase_a_cards_measured_height() {
        let mut font_system = FontSystem::new();
        let floor = PresentedCard {
            key: manifold_vocab::CardKey::Item(manifold_vocab::ItemId::from_str("notes.txt")),
            spec: manifold_vocab::CardSpec {
                glyph: "f".to_string(),
                primary: "notes.txt".to_string(),
                markers: Vec::new(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                bound_unavailable: Default::default(),
            },
            cursor: false,
            selected: false,
            unavailable: None,
        };
        let enriched = PresentedCard {
            spec: manifold_vocab::CardSpec {
                supporting: vec![
                    "Size: 14 bytes".to_string(),
                    "Modified: 1 seconds since Unix epoch".to_string(),
                ],
                ..floor.spec.clone()
            },
            ..floor.clone()
        };

        assert_eq!(
            card_height(&mut font_system, &enriched),
            card_height(&mut font_system, &floor) + 2 * LINE_HEIGHT as u32
        );
    }

    #[test]
    fn changing_a_bound_primary_from_nine_to_ten_does_not_reflow_the_card() {
        let mut font_system = FontSystem::new();
        let card = |primary: &str| PresentedCard {
            key: manifold_vocab::CardKey::Item(manifold_vocab::ItemId::from_str("counter")),
            spec: manifold_vocab::CardSpec {
                glyph: "#".to_string(),
                primary: primary.to_string(),
                markers: Vec::new(),
                supporting: Vec::new(),
                bound_slots: Vec::new(),
                bound_unavailable: Default::default(),
            },
            cursor: false,
            selected: false,
            unavailable: None,
        };

        assert_eq!(
            card_height(&mut font_system, &card("9")),
            card_height(&mut font_system, &card("10"))
        );
    }

    #[test]
    fn metadata_rich_cards_keep_supporting_lines_as_the_viewport_grows() {
        let cards: Vec<_> = (0..MAX_VISIBLE_CARDS)
            .map(|index| PresentedCard {
                key: manifold_vocab::CardKey::Item(manifold_vocab::ItemId::from_str(&format!(
                    "file-{index}"
                ))),
                spec: manifold_vocab::CardSpec {
                    glyph: "f".to_string(),
                    primary: format!("file-{index}"),
                    markers: Vec::new(),
                    supporting: vec![
                        "Path: /home/marcus/Downloads/file".to_string(),
                        "Size: 1024 bytes".to_string(),
                        "Modified: 1784440998 seconds since Unix epoch".to_string(),
                    ],
                    bound_slots: Vec::new(),
                    bound_unavailable: Default::default(),
                },
                cursor: index == MAX_VISIBLE_CARDS - 1,
                selected: false,
                unavailable: None,
            })
            .collect();
        let mut font_system = FontSystem::new();

        let (start, listing) = layout_for_cards(&mut font_system, &cards, 0, MAX_VISIBLE_CARDS - 1);
        let (_, single) = layout_for_cards(&mut font_system, &cards[..1], 0, 0);

        assert_eq!(start, 0);
        assert_eq!(listing.cards.len(), MAX_VISIBLE_CARDS);
        assert_eq!(listing.cards[0].rect.height, single.cards[0].rect.height);
        assert!(listing.geometry.height > 880);
        assert!(slot_size(listing.geometry.height) > slot_size(880));
    }

    fn entry_painted_y(canvas: &[u8], height: u32) -> Option<i32> {
        (0..height).find_map(|y| {
            let alpha = canvas[(y as usize * WIDTH as usize) * 4 + 3];
            (alpha == 245).then_some(y as i32)
        })
    }
}
