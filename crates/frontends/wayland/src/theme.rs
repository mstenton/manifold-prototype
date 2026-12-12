//! This Frontend's theme (§10.3): what roles look like in pixels. Nothing
//! upstream of here knows any of these values.

use std::time::Duration;

use cosmic_text::Color as TextColor;
use manifold_vocab::{CommittedTokenKind, StatusLevel};
use tiny_skia::Color as FillColor;

/// The window's width and the Entry's place on a 2560 by 1440 output, where
/// this theme was tuned, and what they are when the output's size is unknown.
pub(crate) const DEFAULT_WIDTH: u32 = 980;
pub(crate) const DEFAULT_ENTRY_Y: i32 = 264;
/// What a theme scales with the output: its width and where the Entry sits are
/// fractions of the output's logical size, held between limits so a small
/// screen is not crowded and a huge one is not sparse. (980 and 264 on the
/// output they were tuned at.)
const WIDTH_FRACTION: f32 = 0.383;
const MIN_WIDTH: u32 = 640;
pub(crate) const MAX_WIDTH: u32 = 1100;
const ENTRY_FRACTION: f32 = 0.1834;
/// Space between the window edge and its content.
pub(crate) const PADDING: u32 = 10;

/// The sizes the output sets, fixed for a session: the Entry never moves
/// (§9.3), and resizing a surface makes the compositor stretch the last
/// buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Metrics {
    pub width: u32,
    /// Where the Entry sits on screen.
    pub entry_y: i32,
    /// How tall the surface is, at most `SURFACE_HEIGHT`.
    pub surface_height: u32,
}

impl Metrics {
    pub(crate) const DEFAULT: Self = Self {
        width: DEFAULT_WIDTH,
        entry_y: DEFAULT_ENTRY_Y,
        surface_height: SURFACE_HEIGHT,
    };

    /// For an output of this logical size; the default where it is not known.
    pub(crate) fn for_output((width, height): (u32, u32)) -> Self {
        if width == 0 || height == 0 {
            return Self::DEFAULT;
        }
        let entry_y = ((height as f32 * ENTRY_FRACTION).round() as i32).max(PADDING as i32);
        let margin = (entry_y - PADDING as i32) as u32;
        Self {
            width: ((width as f32 * WIDTH_FRACTION) as u32)
                .clamp(MIN_WIDTH, MAX_WIDTH)
                .min(width),
            entry_y,
            // Never past the bottom of the output.
            surface_height: SURFACE_HEIGHT.min(
                height
                    .saturating_sub(margin)
                    .max(ENTRY_HEIGHT + 2 * PADDING),
            ),
        }
    }

    /// For the toast surface: narrow, in the corner, and tall enough that it
    /// never needs resizing (the same reason as the launcher's).
    pub(crate) fn toasts((width, height): (u32, u32)) -> Self {
        let entry_y = (TOAST_MARGIN + PADDING) as i32;
        Self {
            width: if width == 0 {
                TOAST_WIDTH
            } else {
                TOAST_WIDTH.min(width)
            },
            entry_y,
            surface_height: if height == 0 {
                SURFACE_HEIGHT
            } else {
                SURFACE_HEIGHT.min(height.saturating_sub(TOAST_MARGIN))
            },
        }
    }

    /// The surface's distance from the top of the output.
    pub(crate) fn margin(self) -> i32 {
        self.entry_y - PADDING as i32
    }
}

/// The surface is at most this tall, and for its whole life and the window is painted into
/// as much of it as the content needs, the rest left transparent. Resizing a
/// surface lets the compositor stretch the previous buffer for a refresh,
/// which shows as the window bouncing.
pub(crate) const SURFACE_HEIGHT: u32 = 900;
/// The toast surface: how wide, and how far from the corner it is.
pub(crate) const TOAST_WIDTH: u32 = 380;
pub(crate) const TOAST_MARGIN: u32 = 16;

pub(crate) const ENTRY_HEIGHT: u32 = 40;
/// Between the window's blocks: the Entry, the context panel and the list.
pub(crate) const BLOCK_GAP: u32 = 8;
// A card's height follows its declared shape and never its values, so nothing
// arriving late can reflow it (§10.5).
/// The §10.2 one-line floor.
pub(crate) const ROW_HEIGHT: u32 = 32;
/// A card with a supporting line.
pub(crate) const TALL_ROW_HEIGHT: u32 = 50;
/// A card with a prominent visual.
pub(crate) const VISUAL_ROW_HEIGHT: u32 = 64;
pub(crate) const THUMBNAIL_WIDTH: u32 = 88;
pub(crate) const THUMBNAIL_HEIGHT: u32 = 56;
/// A card whose visual is dominant: the picture leads and takes more room.
pub(crate) const DOMINANT_ROW_HEIGHT: u32 = 96;
pub(crate) const DOMINANT_WIDTH: u32 = 128;
pub(crate) const DOMINANT_HEIGHT: u32 = 80;
/// The most supporting lines a plain card shows; more would make rows a
/// small document, which is what Inspection is for (§13).
pub(crate) const SUPPORTING_LINES: usize = 2;
/// An accessory visual, drawn in the glyph's place.
pub(crate) const ICON_SIZE: u32 = 24;
/// The side of the square a panel's prominent visual takes.
pub(crate) const PANEL_VISUAL: u32 = 110;
/// The size a glyph is set at when it leads a panel: most of the well.
pub(crate) const PANEL_LEAD_SIZE: f32 = 72.0;
/// How strong a picture's wash is where it starts, and how far across the
/// card it reaches.
pub(crate) const WASH_ALPHA: u8 = 38;
/// How far a picture's colour is pulled toward the grey of its own
/// lightness, of 255. A vivid icon would otherwise outshout the plain rows
/// around it; the picture itself still says what it is.
pub(crate) const PICTURE_CALM: u8 = 90;
/// The wash under a row that has only a glyph, against `WASH_ALPHA` for one
/// with a picture: about a third, enough that it is not blank.
pub(crate) const KIND_WASH_ALPHA: u8 = 26;
/// How far a glyph moves from the text colour toward its kind's hue.
pub(crate) const KIND_GLYPH_MIX: u8 = 215;
/// The hues a glyph's kind can take: few, muted, and apart from the chip hues
/// (teal, violet, amber) and from the match highlight's yellow, so a colour
/// keeps one meaning wherever it appears.
///
/// None is a red or an orange: those are the status colours, and a row's kind
/// must not read as a warning.
const KIND_HUES: [[u8; 3]; 4] = [
    [92, 132, 214],
    [92, 168, 112],
    [84, 170, 200],
    [176, 150, 110],
];

/// What a row with only a glyph is tinted by.
#[derive(Clone, Copy)]
pub(crate) struct KindAccent {
    pub wash: [u8; 3],
    pub glyph: Rgba,
}

/// The accent a glyph's kind takes. The theme is a Frontend property (§10):
/// a Provider declares a glyph and never a colour, and since a glyph means
/// one thing everywhere (§10.4), the same glyph has the same hue everywhere.
/// A stable hash onto a small palette, so nothing new is declared and no two
/// runs disagree. None for a card with no glyph.
pub(crate) fn kind_accent(glyph: &str) -> Option<KindAccent> {
    let glyph = glyph.trim();
    if glyph.is_empty() {
        return None;
    }
    // FNV-1a: small, and the same on every machine.
    let hash = glyph.chars().fold(0x811c_9dc5_u32, |hash, character| {
        (hash ^ u32::from(character)).wrapping_mul(0x0100_0193)
    });
    let [red, green, blue] = KIND_HUES[hash as usize % KIND_HUES.len()];
    Some(KindAccent {
        wash: [red, green, blue],
        glyph: crate::theme::TEXT.mixed(Rgba(red, green, blue, 255), KIND_GLYPH_MIX),
    })
}

/// `tint` pulled toward the grey of its own lightness by `PICTURE_CALM`.
pub(crate) fn calmed(tint: [u8; 3]) -> [u8; 3] {
    let grey = ((u16::from(tint[0]) * 3 + u16::from(tint[1]) * 6 + u16::from(tint[2])) / 10) as u8;
    let toward = Rgba(grey, grey, grey, 255);
    let mixed = Rgba(tint[0], tint[1], tint[2], 255).mixed(toward, PICTURE_CALM);
    [mixed.0, mixed.1, mixed.2]
}
pub(crate) const WASH_REACH: f32 = 0.55;
/// What a changed live value flashes toward, and for how long.
pub(crate) const PULSE: Rgba = Rgba(150, 200, 255, 255);
pub(crate) const PULSE_FADE: Duration = Duration::from_millis(900);
/// How far a live slot showing its fallback moves toward muted, of 255.
pub(crate) const STALE_MIX: u8 = 200;
/// Typed text found in a card's name: its colour, and the fill behind it.
pub(crate) const MATCH_TEXT: Rgba = Rgba(232, 206, 118, 255);
pub(crate) const MATCH_FILL: Rgba = Rgba(255, 214, 90, 30);
/// What a status looks like. The state is also in words, in the marker the
/// status names, so the tint is a second cue and never the only one (§10.4).
pub(crate) fn status_color(level: StatusLevel) -> Rgba {
    match level {
        StatusLevel::Good => Rgba(140, 200, 144, 255),
        StatusLevel::Active => Rgba(128, 180, 232, 255),
        StatusLevel::Warning => Rgba(232, 192, 100, 255),
        StatusLevel::Critical => Rgba(236, 114, 102, 255),
        StatusLevel::Inactive => MUTED,
    }
}

/// A trailing bar's size, and a trailing graph's.
pub(crate) const METER_WIDTH: i32 = 48;
pub(crate) const METER_HEIGHT: u32 = 4;
pub(crate) const SPARK_WIDTH: i32 = 56;
pub(crate) const SPARK_HEIGHT: i32 = 18;
/// A graph shows this many samples across its width, newest at the right, so
/// one filling up grows in from the right and nothing rescales as it does.
pub(crate) const GRAPH_SAMPLES: usize = 24;
pub(crate) const GRAPH_PADDING: i32 = 4;
/// How much of a graph's line the area beneath it keeps, of 255.
pub(crate) const GRAPH_AREA_ALPHA: u8 = 56;
/// A badge: a trailing marker set as a pill.
pub(crate) const BADGE_HEIGHT: u32 = 18;
pub(crate) const BADGE_PADDING: i32 = 6;
/// Half the height: a pill, the same shape as a chip.
pub(crate) const BADGE_RADIUS: f32 = BADGE_HEIGHT as f32 / 2.0;
pub(crate) const ACCESSORY_GAP: i32 = 6;
pub(crate) const PROGRESS_HEIGHT: u32 = 4;
/// Reserved for the time beside a progress bar, so the bar's end does not move
/// as the digits change (§10.5).
pub(crate) const PROGRESS_TEXT: i32 = 112;
/// The most the cards and their headings may take together.
pub(crate) const LIST_HEIGHT: u32 = 560;
pub(crate) const ROW_GAP: u32 = 2;
pub(crate) const HEADING_HEIGHT: u32 = 24;
pub(crate) const PANEL_PADDING: u32 = 6;
pub(crate) const MAX_VISIBLE_CARDS: usize = 10;

/// How long the text cursor spends shown, then hidden.
pub(crate) const BLINK: Duration = Duration::from_millis(530);

/// How long the note of what a search is waiting for takes to dim and come
/// back, how often it is redrawn while it does, and how dim it gets. Stepped
/// like the blink and not drawn on every frame: a search can take seconds, and
/// a whole window repainted at the display's rate for that long is a cost
/// out of proportion to a note (§1.2).
pub(crate) const BREATH: Duration = Duration::from_millis(1600);
pub(crate) const BREATH_STEP: Duration = Duration::from_millis(100);
pub(crate) const BREATH_FLOOR: u8 = 60;

/// How long the text cursor takes to fade between shown and hidden.
pub(crate) const CARET_FADE: Duration = Duration::from_millis(140);

/// The window opens from this much of its strength, so the first frame is
/// already readable (§1.2), and settles to all of it over `OPEN_FADE`.
pub(crate) const OPEN_FROM: u8 = 110;
pub(crate) const OPEN_FADE: Duration = Duration::from_millis(80);

/// A card new to the list rises from nothing over this long.
pub(crate) const ARRIVE_FADE: Duration = Duration::from_millis(90);

/// How long the window takes to change height, and the Cursor's highlight to
/// change rows.
pub(crate) const GLIDE: Duration = Duration::from_millis(90);

/// How far in from its edge a clipped line of text starts to fade.
pub(crate) const FADE_WIDTH: i32 = 28;

pub(crate) const TEXT_SIZE: f32 = 16.0;
pub(crate) const SMALL_TEXT_SIZE: f32 = 13.0;
/// Section headings: smaller than other small text, and spaced.
pub(crate) const LABEL_TEXT_SIZE: f32 = 11.0;
pub(crate) const LABEL_TRACKING: f32 = 0.09;
pub(crate) const LINE_HEIGHT: f32 = 22.0;

pub(crate) const WINDOW_RADIUS: f32 = 12.0;
pub(crate) const RADIUS: f32 = 7.0;
/// A thumbnail, an icon, and the empty well either one fills.
pub(crate) const PICTURE_RADIUS: f32 = 5.0;
/// The panel's larger picture.
pub(crate) const PANEL_PICTURE_RADIUS: f32 = 8.0;

#[derive(Clone, Copy)]
pub(crate) struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    /// tiny-skia writes R,G,B,A bytes, while `wl_shm` ARGB8888 is read as
    /// B,G,R,A, so fills hand it red and blue exchanged.
    pub(crate) fn fill(self) -> FillColor {
        FillColor::from_rgba8(self.2, self.1, self.0, self.3)
    }

    /// Glyph pixels are converted where they are blended, so no exchange here.
    /// This colour moved `toward` another by `amount` of 255.
    pub(crate) fn mixed(self, toward: Rgba, amount: u8) -> Self {
        let mix = |from: u8, to: u8| {
            ((u16::from(from) * (255 - u16::from(amount)) + u16::from(to) * u16::from(amount))
                / 255) as u8
        };
        Self(
            mix(self.0, toward.0),
            mix(self.1, toward.1),
            mix(self.2, toward.2),
            self.3,
        )
    }

    /// The same colour at `opacity` of its own strength, 0 to 255.
    pub(crate) fn faded(self, opacity: u8) -> Self {
        Self(
            self.0,
            self.1,
            self.2,
            (self.3 as u16 * opacity as u16 / 255) as u8,
        )
    }

    pub(crate) fn text(self) -> TextColor {
        TextColor::rgba(self.0, self.1, self.2, self.3)
    }
}

// Translucent so a compositor that blurs behind layer surfaces shows through.
// The window stays opaque enough for text to read where none does.
pub(crate) const BACKGROUND: Rgba = Rgba(16, 16, 18, 140);
/// A wash of white, lifting the Entry and panel off the window.
pub(crate) const RAISED: Rgba = Rgba(255, 255, 255, 16);
/// The Cursor's row: a lift in brightness, with no hue, so it marks where
/// you are without competing with the colour inside cards.
pub(crate) const CURSOR: Rgba = Rgba(255, 255, 255, 30);
/// Secondary text on the Cursor's row: lighter than usual to hold its
/// contrast against the lifted row.
pub(crate) const CURSOR_QUIET: Rgba = Rgba(196, 196, 196, 255);
pub(crate) const ACCENT: Rgba = Rgba(92, 120, 156, 180);
pub(crate) const TEXT: Rgba = Rgba(238, 238, 238, 255);
pub(crate) const TOKEN_TEXT: Rgba = Rgba(203, 214, 230, 255);
pub(crate) const PANEL_TEXT: Rgba = Rgba(210, 210, 210, 255);
pub(crate) const MUTED: Rgba = Rgba(142, 142, 142, 255);

/// What a committed token in the Entry looks like. The role is told by its
/// glyph and label as well, so the colour is a second cue and never the only
/// one (§10.4). The three differ in hue by a wide margin (teal, violet,
/// amber) and sit at about the same lightness, so they tell apart at a
/// glance and none shouts.
#[derive(Clone, Copy)]
pub(crate) struct Chip {
    /// The body, lit from above: a little lighter at the top than the foot.
    pub top: Rgba,
    pub bottom: Rgba,
    /// The glyph, in the kind's own brighter colour, and the label beside it.
    pub glyph: Rgba,
    pub text: Rgba,
}

impl Chip {
    /// A body colour with its light and shade. Deliberately slight: the pop
    /// is a few levels, enough to lift the chip off the field and no more.
    /// The alpha moves with it, since a see-through body shows its lift in
    /// how much of it there is.
    fn lit(body: Rgba, glyph: Rgba, text: Rgba) -> Self {
        let shift = |c: u8, by: i16| (i16::from(c) + by).clamp(0, 255) as u8;
        let tone = |by: i16, alpha: i16| {
            Rgba(
                shift(body.0, by),
                shift(body.1, by),
                shift(body.2, by),
                shift(body.3, alpha),
            )
        };
        Self {
            top: tone(CHIP_LIGHT, CHIP_LIGHT_ALPHA),
            bottom: tone(-CHIP_SHADE, -CHIP_SHADE_ALPHA),
            glyph,
            text,
        }
    }
}

pub(crate) fn chip(kind: CommittedTokenKind) -> Chip {
    match kind {
        // Somewhere entered: teal, cooler and greener than the Cursor's blue.
        CommittedTokenKind::Container => Chip::lit(
            Rgba(54, 150, 170, 72),
            Rgba(122, 200, 214, 255),
            Rgba(186, 200, 206, 255),
        ),
        // A request changed, as `@` does: violet leaning to magenta.
        CommittedTokenKind::Modifier => Chip::lit(
            Rgba(148, 92, 196, 72),
            Rgba(190, 154, 226, 255),
            Rgba(202, 192, 214, 255),
        ),
        // A domain addressed with `@`: rose, apart from the violet of the
        // filters that narrow it, so `@files #lua` reads as two kinds.
        CommittedTokenKind::Scope => Chip::lit(
            Rgba(202, 94, 136, 72),
            Rgba(232, 150, 172, 255),
            Rgba(214, 192, 198, 255),
        ),
        // The thing being acted on: green, so the subject sits apart from
        // where it was found (teal), what narrowed it (violet) and what is
        // to be done to it (amber).
        CommittedTokenKind::Item => Chip::lit(
            Rgba(88, 168, 98, 72),
            Rgba(150, 210, 158, 255),
            Rgba(192, 210, 194, 255),
        ),
        // Something to be done: amber, warm and a touch orange.
        CommittedTokenKind::Action => Chip::lit(
            Rgba(204, 124, 40, 72),
            Rgba(226, 170, 98, 255),
            Rgba(214, 200, 184, 255),
        ),
    }
}

/// A pinned token: the mode the session was opened as, not something typed.
/// No colour, so it does not invite being cleared: dim text on a faint
/// neutral highlight, with the same small lift as a chip.
pub(crate) const PINNED: Chip = Chip {
    top: Rgba(255, 255, 255, 22),
    bottom: Rgba(255, 255, 255, 12),
    glyph: Rgba(176, 176, 176, 255),
    text: Rgba(148, 148, 148, 255),
};

/// A chip's height, fixed so a taller Entry does not stretch it.
pub(crate) const CHIP_HEIGHT: u32 = 26;
pub(crate) const CHIP_PADDING: i32 = 10;
pub(crate) const CHIP_GAP: i32 = 6;
/// The most room a chip's label may take, so a long title (a page, a track) is
/// cut with an ellipsis and cannot push the text being typed off the line.
pub(crate) const CHIP_MAX_LABEL: i32 = 260;
/// How much lighter a chip is at the top and darker at the foot, per channel.
pub(crate) const CHIP_LIGHT: i16 = 12;
pub(crate) const CHIP_SHADE: i16 = 8;
pub(crate) const CHIP_LIGHT_ALPHA: i16 = 14;
pub(crate) const CHIP_SHADE_ALPHA: i16 = 10;
/// A newly committed chip fades in over this.
pub(crate) const CHIP_FADE: Duration = Duration::from_millis(110);

/// How much of its strength a card keeps when its action cannot run.
pub(crate) const UNAVAILABLE_OPACITY: u8 = 115;
pub(crate) const HINT_HEIGHT: u32 = 28;
/// Fixed, so that Play becoming Pause moves nothing beside it (§10.5).
pub(crate) const HINT_WIDTH: u32 = 180;
/// The unfilled part of a progress bar.
pub(crate) const TRACK: Rgba = Rgba(255, 255, 255, 40);
pub(crate) const GHOST: Rgba = Rgba(150, 150, 150, 255);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_the_theme_was_tuned_on_keeps_its_old_sizes() {
        assert_eq!(Metrics::for_output((2560, 1440)), Metrics::DEFAULT);
    }

    #[test]
    fn a_smaller_output_gets_a_narrower_window_nearer_the_top() {
        let laptop = Metrics::for_output((1920, 1080));
        assert!(laptop.width < DEFAULT_WIDTH && laptop.entry_y < DEFAULT_ENTRY_Y);
        // And the surface still ends on the output.
        assert!(laptop.margin() + laptop.surface_height as i32 <= 1080);
    }

    #[test]
    fn the_width_is_held_between_limits_and_inside_the_output() {
        assert_eq!(Metrics::for_output((7680, 4320)).width, MAX_WIDTH);
        assert_eq!(Metrics::for_output((1366, 768)).width, MIN_WIDTH);
        assert_eq!(Metrics::for_output((500, 400)).width, 500);
    }

    #[test]
    fn an_unknown_output_gets_the_defaults() {
        assert_eq!(Metrics::for_output((0, 0)), Metrics::DEFAULT);
    }
}
