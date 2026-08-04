//! A layer-shell Frontend (§4): it turns Core's borrowed presentation into a
//! `wl_shm` surface and translates compositor keys into Core's neutral `Key`.
//!
//! SCTK's keyboard support deliberately brings libxkbcommon through its
//! `xkbcommon` feature. Wayland keymaps arrive as xkb keymap file descriptors;
//! SCTK owns that protocol detail so no xkb type crosses this Frontend boundary.

use std::{
    collections::VecDeque,
    error::Error,
    num::NonZeroU32,
    path::PathBuf,
};

use calloop::EventLoop;
use calloop_wayland_source::WaylandSource;
use cosmic_text::{fontdb::Source, Attrs, Buffer, Color as TextColor, Family, FontSystem, Metrics, Shaping, SwashCache};
use manifold_core::{Core, IntentOutcome, Key, NamedKey};
use manifold_frontend::{EntryView, Frontend, PresentedCard};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers as SeatModifiers, RawModifiers},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
    shm::{slot::{Slot, SlotPool}, Shm, ShmHandler},
};
use tiny_skia::{Color, Paint, PixmapMut, Rect, Transform};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_seat, wl_shm, wl_surface},
    Connection, QueueHandle,
};

const WIDTH: u32 = 980;
const MAX_HEIGHT: u32 = 880;
const ENTRY_SCREEN_Y: i32 = 264;
const TOP_CHROME: u32 = 20;
const ENTRY_HEIGHT: u32 = 40;
const BOTTOM_CHROME: u32 = 20;
const CARD_GAP: u32 = 6;
const CARD_PADDING_Y: u32 = 8;
const CARD_PADDING_X: i32 = 24;
const TEXT_SIZE: f32 = 16.0;
const LINE_HEIGHT: f32 = 22.0;

#[derive(Default)]
struct Frame {
    tokens: Vec<(String, String)>,
    tail: String,
    text_cursor: usize,
    ghost: Option<String>,
    cards: Vec<PresentedCard>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Geometry {
    height: u32,
    margin: i32,
    entry_y: i32,
    above: usize,
    visible: usize,
}

impl Geometry {
    fn anchor(self) -> i32 {
        self.margin + self.entry_y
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
    queue: Option<QueueHandle<Self>>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    modifiers: SeatModifiers,
    frame: Frame,
    geometry: Option<Geometry>,
    awaiting: Option<Geometry>,
    acknowledged: Option<(u32, u32)>,
    next_slot: usize,
    keys: VecDeque<Key>,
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
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Overlay, Some("manifold"), None);
    layer.set_anchor(Anchor::TOP);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);

    // Two maximum-size slots are allocated and touched before the first
    // configure, so later resizes only create buffers from live shared memory.
    let mut pool = SlotPool::new((WIDTH * MAX_HEIGHT * 4 * 2) as usize, &shm)?;
    let first = pool.new_slot((WIDTH * MAX_HEIGHT * 4) as usize)?;
    pool.raw_data_mut(&first).fill(0);
    let second = pool.new_slot((WIDTH * MAX_HEIGHT * 4) as usize)?;
    pool.raw_data_mut(&second).fill(0);

    let mut frontend = WaylandFrontend::new(&globals, &qh, shm, layer, pool, [first, second])?;
    frontend.queue = Some(qh);
    let presentation = core.render();
    frontend.present(presentation.entry, presentation.cards);

    let mut event_loop: EventLoop<WaylandFrontend> = EventLoop::try_new()?;
    WaylandSource::new(conn, event_queue).insert(event_loop.handle()).map_err(|_| "insert Wayland source")?;

    while !frontend.closed {
        event_loop.dispatch(None, &mut frontend)?;
        while let Some(key) = frontend.keys.pop_front() {
            let Some(intent) = core.resolve_key(key) else {
                continue;
            };
            if core.handle_intent(intent) == IntentOutcome::Exited {
                frontend.closed = true;
                break;
            }
            let presentation = core.render();
            frontend.present(presentation.entry, presentation.cards);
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
    ) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            registry_state: RegistryState::new(globals),
            output_state: OutputState::new(globals, qh),
            seat_state: SeatState::new(globals, qh),
            shm,
            layer,
            pool,
            slots,
            queue: None,
            keyboard: None,
            modifiers: SeatModifiers::default(),
            frame: Frame::default(),
            geometry: None,
            awaiting: None,
            acknowledged: None,
            next_slot: 0,
            keys: VecDeque::new(),
            font_system: explicit_font_system()?,
            swash_cache: SwashCache::new(),
            exit_after_first_frame: std::env::var_os("MANIFOLD_WAYLAND_ONESHOT").is_some(),
            closed: false,
        })
    }

    fn request_geometry(&mut self, geometry: Geometry) {
        assert_eq!(geometry.anchor(), ENTRY_SCREEN_Y, "margin + entry y must remain invariant");
        self.awaiting = Some(geometry);
        // Layer-shell double-buffers size and margin. Issuing both before one
        // commit keeps §9.3's Entry anchor atomic across a resize.
        self.layer.set_size(WIDTH, geometry.height);
        self.layer.set_margin(geometry.margin, 0, 0, 0);
        self.layer.commit();
    }

    fn redraw(&mut self) {
        let heights = self.card_heights();
        let geometry = geometry(&heights);
        if self.geometry == Some(geometry) && self.acknowledged == Some((WIDTH, geometry.height)) {
            self.draw(geometry);
        } else {
            self.request_geometry(geometry);
        }
    }

    fn card_heights(&mut self) -> Vec<u32> {
        self.frame
            .cards
            .iter()
            .map(|card| {
                let text = format!("{} {}", card.spec.glyph, card.spec.primary);
                measured_height(&mut self.font_system, &text)
            })
            .collect()
    }

    fn draw(&mut self, geometry: Geometry) {
        let Some(qh) = self.queue.clone() else {
            return;
        };
        // A buffer is never attached until a configure for this exact
        // geometry has been acknowledged.
        if self.acknowledged != Some((WIDTH, geometry.height)) {
            return;
        }
        let slot = &self.slots[self.next_slot];
        let Ok(buffer) = self.pool.create_buffer_in(
            slot,
            WIDTH as i32,
            geometry.height as i32,
            (WIDTH * 4) as i32,
            wl_shm::Format::Argb8888,
        ) else {
            return;
        };
        self.next_slot = (self.next_slot + 1) % self.slots.len();
        let Some(canvas) = buffer.canvas(&mut self.pool) else {
            return;
        };
        paint_surface(
            canvas,
            geometry,
            &self.frame,
            &mut self.font_system,
            &mut self.swash_cache,
        );
        self.layer.wl_surface().damage_buffer(0, 0, WIDTH as i32, geometry.height as i32);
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

impl Frontend for WaylandFrontend {
    fn present(&mut self, entry: EntryView<'_>, cards: &[PresentedCard]) {
        self.frame.tokens = entry
            .tokens
            .iter()
            .map(|token| (token.glyph.clone(), token.label.clone()))
            .collect();
        self.frame.tail = entry.tail.to_string();
        self.frame.text_cursor = entry.text_cursor;
        self.frame.ghost = entry.ghost.map(str::to_string);
        self.frame.cards = cards.to_vec();
        self.redraw();
    }
}

fn explicit_font_system() -> Result<FontSystem, Box<dyn Error>> {
    let cjk = std::env::var("HOME")
        .map(PathBuf::from)
        .map(|home| home.join("scratch/resize-spike/NotoSansCJKsc-Regular.otf"))?;
    let paths = [
        PathBuf::from("/usr/share/fonts/noto/NotoSans-Regular.ttf"),
        PathBuf::from("/usr/share/fonts/noto/NotoColorEmoji.ttf"),
        cjk,
    ];
    if let Some(absent) = paths.iter().find(|path| !path.is_file()) {
        return Err(format!("required explicit font is absent: {}", absent.display()).into());
    }
    Ok(FontSystem::new_with_fonts(paths.map(Source::File)))
}

fn geometry(card_heights: &[u32]) -> Geometry {
    let mut used = TOP_CHROME + ENTRY_HEIGHT + BOTTOM_CHROME;
    let mut visible: usize = 0;
    for height in card_heights {
        let next = used + *height + if visible == 0 { 0 } else { CARD_GAP };
        if next > MAX_HEIGHT {
            break;
        }
        used = next;
        visible += 1;
    }
    let above = visible.div_ceil(2);
    let above_height = card_heights[..above].iter().sum::<u32>()
        + above.saturating_sub(1) as u32 * CARD_GAP;
    let below = visible - above;
    let below_height = card_heights[above..visible].iter().sum::<u32>()
        + below.saturating_sub(1) as u32 * CARD_GAP;
    let entry_y = (TOP_CHROME + above_height) as i32;
    let height = TOP_CHROME + above_height + ENTRY_HEIGHT + BOTTOM_CHROME + below_height;
    Geometry {
        height,
        margin: ENTRY_SCREEN_Y - entry_y,
        entry_y,
        above,
        visible,
    }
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
    geometry: Geometry,
    frame: &Frame,
    font_system: &mut FontSystem,
    swash_cache: &mut SwashCache,
) {
    {
        let mut pixmap = PixmapMut::from_bytes(canvas, WIDTH, geometry.height).expect("surface dimensions fit canvas");
        pixmap.fill(Color::from_rgba8(0, 0, 0, 0));
        let heights: Vec<u32> = frame
            .cards
            .iter()
            .map(|card| measured_height(font_system, &format!("{} {}", card.spec.glyph, card.spec.primary)))
            .collect();
        let mut y = TOP_CHROME as f32;
        for (index, height) in heights[..geometry.above].iter().enumerate() {
            card_background(&mut pixmap, y, *height, &frame.cards[index]);
            y += *height as f32 + CARD_GAP as f32;
        }
        y = geometry.entry_y as f32 + ENTRY_HEIGHT as f32;
        for (index, height) in heights[geometry.above..geometry.visible].iter().enumerate() {
            card_background(&mut pixmap, y, *height, &frame.cards[index + geometry.above]);
            y += *height as f32 + CARD_GAP as f32;
        }
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(34, 34, 34, 245));
        fill_rect(&mut pixmap, 0.0, geometry.entry_y as f32, WIDTH as f32, ENTRY_HEIGHT as f32, &paint);
    }

    let mut y = TOP_CHROME as i32;
    for (index, card) in frame.cards[..geometry.above].iter().enumerate() {
        draw_text(canvas, CARD_PADDING_X, y + CARD_PADDING_Y as i32, &format!("{} {}", card.spec.glyph, card.spec.primary), TextColor::rgb(238, 238, 238), font_system, swash_cache);
        y += measured_height(font_system, &format!("{} {}", card.spec.glyph, card.spec.primary)) as i32 + CARD_GAP as i32;
        let _ = index;
    }
    draw_entry(canvas, geometry.entry_y + 8, frame, font_system, swash_cache);
    y = geometry.entry_y + ENTRY_HEIGHT as i32;
    for card in &frame.cards[geometry.above..geometry.visible] {
        draw_text(canvas, CARD_PADDING_X, y + CARD_PADDING_Y as i32, &format!("{} {}", card.spec.glyph, card.spec.primary), TextColor::rgb(238, 238, 238), font_system, swash_cache);
        y += measured_height(font_system, &format!("{} {}", card.spec.glyph, card.spec.primary)) as i32 + CARD_GAP as i32;
    }
}

fn card_background(pixmap: &mut PixmapMut<'_>, y: f32, height: u32, card: &PresentedCard) {
    let mut paint = Paint::default();
    let color = if card.cursor {
        Color::from_rgba8(73, 92, 116, 245)
    } else if card.selected {
        Color::from_rgba8(61, 74, 88, 245)
    } else {
        Color::from_rgba8(24, 24, 24, 235)
    };
    paint.set_color(color);
    fill_rect(pixmap, 0.0, y, WIDTH as f32, height as f32, &paint);
}

fn draw_entry(canvas: &mut [u8], y: i32, frame: &Frame, font_system: &mut FontSystem, swash_cache: &mut SwashCache) {
    let mut x = CARD_PADDING_X;
    for (glyph, label) in &frame.tokens {
        let token = format!("[{glyph} {label}] ");
        x += draw_text(canvas, x, y, &token, TextColor::rgb(203, 214, 230), font_system, swash_cache);
    }
    let cursor_bytes = frame.text_cursor.min(frame.tail.len());
    let prefix = &frame.tail[..cursor_bytes];
    let cursor_x = x + text_width(font_system, prefix);
    x += draw_text(canvas, x, y, &frame.tail, TextColor::rgb(248, 248, 248), font_system, swash_cache);
    if let Some(ghost) = &frame.ghost {
        draw_text(canvas, x, y, ghost, TextColor::rgba(150, 150, 150, 150), font_system, swash_cache);
    }
    let mut pixmap = PixmapMut::from_bytes(canvas, WIDTH, (canvas.len() / 4 / WIDTH as usize) as u32)
        .expect("surface dimensions fit canvas");
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(248, 248, 248, 255));
    fill_rect(&mut pixmap, cursor_x as f32, (y - 3) as f32, 1.0, LINE_HEIGHT, &paint);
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
    buffer.draw(font_system, swash_cache, color, |glyph_x, glyph_y, _, _, glyph_color| {
        let pixel_x = x + glyph_x;
        let pixel_y = y + glyph_y;
        if pixel_x < 0 || pixel_y < 0 || pixel_x >= WIDTH as i32 {
            return;
        }
        let offset = (pixel_y as usize * WIDTH as usize + pixel_x as usize) * 4;
        if offset + 3 < canvas.len() {
            let pixels = premultiplied_bgra(glyph_color.as_rgba());
            // wl_shm's ARGB8888 bytes are premultiplied. cosmic-text gives
            // mask coverage as alpha with the requested foreground colour;
            // copying unmultiplied white into transparent pixels turns every
            // glyph's bounding box white in the compositor.
            canvas[offset..offset + 4].copy_from_slice(&pixels);
        }
    });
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

fn fill_rect(pixmap: &mut PixmapMut<'_>, x: f32, y: f32, width: f32, height: f32, paint: &Paint) {
    if let Some(rect) = Rect::from_xywh(x, y, width, height) {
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
    Some(if modifiers.ctrl { key.with_control() } else { key })
}

impl CompositorHandler for WaylandFrontend {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        // The measurement harness exits only after the compositor has
        // acknowledged a presented frame, not merely after an attach.
        if self.exit_after_first_frame {
            self.closed = true;
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl LayerShellHandler for WaylandFrontend {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.closed = true;
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, configure: LayerSurfaceConfigure, _: u32) {
        let Some(geometry) = self.awaiting.take() else {
            return;
        };
        let width = NonZeroU32::new(configure.new_size.0).map_or(WIDTH, NonZeroU32::get);
        let height = NonZeroU32::new(configure.new_size.1).map_or(geometry.height, NonZeroU32::get);
        self.acknowledged = Some((width, height));
        if (width, height) == (WIDTH, geometry.height) {
            self.geometry = Some(geometry);
            self.draw(geometry);
        } else {
            self.request_geometry(geometry);
        }
    }
}

impl OutputHandler for WaylandFrontend {
    fn output_state(&mut self) -> &mut OutputState { &mut self.output_state }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl SeatHandler for WaylandFrontend {
    fn seat_state(&mut self) -> &mut SeatState { &mut self.seat_state }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seat_state.get_keyboard(qh, &seat, None).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard && let Some(keyboard) = self.keyboard.take() {
            keyboard.release();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for WaylandFrontend {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32, _: &[u32], _: &[Keysym]) {}
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {}
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) { self.queue_key(event); }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, event: KeyEvent) { self.queue_key(event); }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, _: KeyEvent) {}
    fn update_modifiers(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, modifiers: SeatModifiers, _: RawModifiers, _: u32) { self.modifiers = modifiers; }
}

impl ShmHandler for WaylandFrontend {
    fn shm_state(&mut self) -> &mut Shm { &mut self.shm }
}

impl ProvidesRegistryState for WaylandFrontend {
    fn registry(&mut self) -> &mut RegistryState { &mut self.registry_state }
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
            geometry(&[38]),
            geometry(&[38, 52, 41]),
            geometry(&[38, 52, 41, 67, 44]),
            geometry(&[38, 52]),
        ];
        assert!(frames.iter().all(|frame| frame.anchor() == ENTRY_SCREEN_Y));
    }

    #[test]
    fn cap_stops_before_the_next_card_exceeds_surface_height() {
        let frame = geometry(&[100, 100, 100, 100, 100, 100, 100, 100, 100]);
        assert!(frame.height <= MAX_HEIGHT);
        assert!(frame.visible < 9);
    }

    #[test]
    fn transparent_glyph_pixels_do_not_leave_unpremultiplied_colour() {
        assert_eq!(premultiplied_bgra([255, 255, 255, 0]), [0, 0, 0, 0]);
    }
}
