//! This Frontend's theme (§10.3): what roles look like in pixels. Nothing
//! upstream of here knows any of these values.

use std::time::Duration;

use cosmic_text::Color as TextColor;
use manifold_vocab::CommittedTokenKind;
use tiny_skia::Color as FillColor;

pub(crate) const WIDTH: u32 = 980;
/// Where the Entry sits on screen. It never moves (§9.3).
pub(crate) const ENTRY_SCREEN_Y: i32 = 264;
/// Space between the window edge and its content.
pub(crate) const PADDING: u32 = 10;
pub(crate) const SURFACE_MARGIN: i32 = ENTRY_SCREEN_Y - PADDING as i32;

/// The surface is this tall for its whole life and the window is painted into
/// as much of it as the content needs, the rest left transparent. Resizing a
/// surface lets the compositor stretch the previous buffer for a refresh,
/// which shows as the window bouncing.
pub(crate) const SURFACE_HEIGHT: u32 = 900;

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
/// An accessory visual, drawn in the glyph's place.
pub(crate) const ICON_SIZE: u32 = 24;
/// The side of the square a panel's prominent visual takes.
pub(crate) const PANEL_VISUAL: u32 = 110;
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
pub(crate) const ACCENT: Rgba = Rgba(92, 120, 156, 180);
pub(crate) const TEXT: Rgba = Rgba(238, 238, 238, 255);
pub(crate) const TOKEN_TEXT: Rgba = Rgba(203, 214, 230, 255);
pub(crate) const PANEL_TEXT: Rgba = Rgba(210, 210, 210, 255);
pub(crate) const MUTED: Rgba = Rgba(142, 142, 142, 255);

/// What a committed token in the Entry looks like. The role is told by its
/// glyph and label as well, so the tint is a second cue and never the only
/// one (§10.4). The three sit at about the same lightness, so none shouts.
#[derive(Clone, Copy)]
pub(crate) struct Chip {
    pub fill: Rgba,
    pub text: Rgba,
}

pub(crate) fn chip(kind: CommittedTokenKind) -> Chip {
    match kind {
        // Somewhere entered: the cool blue the Cursor uses.
        CommittedTokenKind::Container => Chip {
            fill: ACCENT,
            text: TOKEN_TEXT,
        },
        // A request changed, as `@` does: violet.
        CommittedTokenKind::Modifier => Chip {
            fill: Rgba(118, 100, 166, 180),
            text: Rgba(224, 216, 238, 255),
        },
        // Something to be done: amber.
        CommittedTokenKind::Action => Chip {
            fill: Rgba(158, 122, 72, 180),
            text: Rgba(238, 226, 208, 255),
        },
    }
}

/// How much of its strength a card keeps when its action cannot run.
pub(crate) const UNAVAILABLE_OPACITY: u8 = 115;
pub(crate) const HINT_HEIGHT: u32 = 28;
/// Fixed, so that Play becoming Pause moves nothing beside it (§10.5).
pub(crate) const HINT_WIDTH: u32 = 180;
/// The unfilled part of a progress bar.
pub(crate) const TRACK: Rgba = Rgba(255, 255, 255, 40);
pub(crate) const GHOST: Rgba = Rgba(150, 150, 150, 255);
