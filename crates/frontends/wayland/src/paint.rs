//! Pixels. Takes a `Frame` and its `Layout` and fills a `wl_shm` canvas; it
//! decides nothing about where things go.

use manifold_vocab::PresentedHint;
use manifold_vocab::{CardKey, CardSlot, StatusLevel, VisualProminence};
use std::{borrow::Cow, collections::BTreeMap, ops::Range};

use cosmic_text::{Buffer, SwashCache};
use manifold_frontend::{PresentedCard, PresentedPanel};
use tiny_skia::{
    FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder, PixmapMut,
    Point, SpreadMode, Stroke, Transform,
};

use crate::{
    Frame,
    fonts::Fonts,
    layout::{
        CardLayout, Layout, Rect, card_shape, field_grid, has_visual_well, is_heading_only,
        is_toasts,
    },
    motion::Pose,
    preview::{Previews, Thumbnail},
    pulse::Pulse,
    theme::*,
};

const GLYPH_COLUMN: i32 = 14;
const GLYPH_WIDTH: i32 = 24;
const PRIMARY_COLUMN: i32 = 48;
const INSET: i32 = 14;
const PANEL_LABEL_WIDTH: i32 = 160;
/// The label column when two columns share the width.
const PANEL_LABEL_WIDTH_NARROW: i32 = 96;

pub(crate) struct Painter<'a> {
    pub canvas: &'a mut [u8],
    /// The surface's width, which the output sets.
    pub width: u32,
    /// The surface's height; the window usually covers only the top of it.
    pub height: u32,
    /// Rows from the top that any buffer may hold paint in.
    pub stale: u32,
    /// How strongly the text cursor shows in its blink, 0 to 255.
    pub caret: u8,
    /// How much of the whole window shows, for its first moments.
    pub opacity: u8,
    /// Cards still arriving, by how much of each has: those not here are
    /// whole.
    pub arriving: &'a BTreeMap<CardKey, u8>,
    /// Cards whose live values just changed.
    pub pulsing: &'a BTreeMap<CardKey, Pulse>,
    /// The window's height and highlight, which may still be on their way.
    pub pose: Pose,
    /// Which of the layout's cards the pointer is over.
    pub hover: Option<usize>,
    pub previews: &'a Previews,
    pub fonts: &'a mut Fonts,
    pub swash: &'a mut SwashCache,
}

/// A run of text and where it may appear.
#[derive(Clone, Copy)]
struct Style {
    size: f32,
    color: Rgba,
    /// Horizontal span outside which pixels are discarded.
    clip: (i32, i32),
    /// Extra space after each letter, in ems.
    tracking: f32,
    /// The height of the line the text is set in. A glyph drawn large needs a
    /// line to match, or it is placed as if it were body text.
    line_height: f32,
}

impl Style {
    fn new(color: Rgba) -> Self {
        Self {
            size: TEXT_SIZE,
            color,
            clip: (0, i32::MAX),
            tracking: 0.0,
            line_height: LINE_HEIGHT,
        }
    }

    /// A glyph that is the subject itself, as large as a panel's well allows.
    fn lead(color: Rgba) -> Self {
        Self {
            size: PANEL_LEAD_SIZE,
            line_height: PANEL_LEAD_SIZE * 1.25,
            ..Self::new(color)
        }
    }

    /// A section heading: small, spaced out and upper case, so it reads as a
    /// label for what follows and not as one more row.
    fn label(color: Rgba) -> Self {
        Self {
            size: LABEL_TEXT_SIZE,
            tracking: LABEL_TRACKING,
            ..Self::new(color)
        }
    }

    fn small(color: Rgba) -> Self {
        Self {
            size: SMALL_TEXT_SIZE,
            ..Self::new(color)
        }
    }
}

impl Painter<'_> {
    pub(crate) fn paint(&mut self, layout: &Layout, frame: &Frame) {
        self.window(self.pose.height);
        if !is_toasts() {
            self.entry(layout.entry, frame);
        }
        // A growing window reveals each block once it has room for it.
        let floor = self.pose.height as i32 - PADDING as i32;
        let fits = |rect: Rect| rect.bottom() <= floor;
        if let (Some(panel), Some(rect)) = (&frame.panel, layout.panel)
            && fits(rect)
        {
            self.panel_appearing(rect, panel, frame.panel_fade.unwrap_or(255));
        }
        for (hint, rect) in frame.hints.iter().zip(&layout.hints) {
            if fits(*rect) {
                self.hint(*rect, hint);
            }
        }
        for (notice, rect) in frame.notices.iter().zip(&layout.notices) {
            if fits(*rect) {
                self.line(*rect, INSET, notice, Style::small(MUTED));
            }
        }
        // Under the cards, so it can pass between them.
        if let (Some(y), Some(index)) = (self.pose.highlight, layout.cursor)
            && !is_toasts()
        {
            let rect = Rect {
                y,
                ..layout.cards[index].rect
            };
            if fits(rect) {
                self.rounded(rect, RADIUS, CURSOR);
            }
        }
        // Fainter than the Cursor's: pointing at a card does not move to it.
        if let Some(index) = self.hover.filter(|index| Some(*index) != layout.cursor) {
            let rect = layout.cards[index].rect;
            if fits(rect) {
                self.rounded(rect, RADIUS, RAISED);
            }
        }
        for (card, card_layout) in frame
            .cards
            .iter()
            .skip(layout.first_card)
            .zip(&layout.cards)
        {
            if !fits(card_layout.rect) {
                break;
            }
            let appear = self.arriving.get(&card.key).copied().unwrap_or(255);
            if let (Some(heading), Some(rect)) =
                (frame.section_headings.get(&card.key), card_layout.heading)
            {
                // Upper case is how this theme sets a label. The words are the
                // Provider's, unchanged (§10.4).
                self.line(
                    rect,
                    INSET,
                    &heading.to_uppercase(),
                    Style::label(MUTED.faded(appear)),
                );
            }
            self.card(card, *card_layout, appear);
        }
        if let Some(thumb) = layout.scrollbar
            && fits(thumb)
        {
            self.rounded(thumb, 1.5, ACCENT);
        }
        self.veil();
    }

    /// Scales the whole window toward nothing while it opens. The canvas is
    /// premultiplied, so scaling every byte scales opacity and keeps each
    /// pixel a valid colour.
    fn veil(&mut self) {
        if self.opacity == 255 {
            return;
        }
        let rows = (self.pose.height.min(self.height) * self.width * 4) as usize;
        let opacity = u16::from(self.opacity);
        for byte in &mut self.canvas[..rows] {
            *byte = (u16::from(*byte) * opacity / 255) as u8;
        }
    }

    fn window(&mut self, height: u32) {
        // Clearing only what has ever been painted spares the transparent
        // remainder, which is most of the buffer.
        let stale = (self.width * self.stale.min(self.height) * 4) as usize;
        self.canvas[..stale].fill(0);
        let whole = Rect {
            x: 0,
            y: 0,
            width: self.width,
            height,
        };
        if height > 0 {
            self.rounded(whole, WINDOW_RADIUS, BACKGROUND);
        }
    }

    /// Committed tokens, the editable tail, ghost text and the text cursor.
    /// The whole line slides left as needed to keep the cursor in view.
    fn entry(&mut self, rect: Rect, frame: &Frame) {
        self.rounded(rect, RADIUS, RAISED);
        let left = rect.x + INSET;
        let right = rect.x + rect.width as i32 - INSET;
        let text_y = rect.y + (rect.height as i32 - LINE_HEIGHT as i32) / 2;

        // Only the newest chip says its label; the rest are their glyph, so a
        // deep path costs a few characters each and not a line.
        let newest = frame.tokens.len().saturating_sub(1);
        let tokens: Vec<(String, String, i32, Chip)> = frame
            .tokens
            .iter()
            .enumerate()
            .map(|(index, token)| {
                let (glyph, rest) = chip_parts(&token.glyph, &token.label);
                let rest = if index == newest {
                    self.fit(&rest, CHIP_MAX_LABEL)
                } else {
                    String::new()
                };
                let width =
                    self.width(&glyph, Style::new(TEXT)) + self.width(&rest, Style::new(TEXT));
                let look = if index < frame.pinned {
                    PINNED
                } else {
                    chip(token.kind)
                };
                (glyph, rest, width, look)
            })
            .collect();
        let tokens_width: i32 = tokens
            .iter()
            .map(|(_, _, width, _)| width + 2 * CHIP_PADDING + CHIP_GAP)
            .sum();
        let cursor_bytes = frame.text_cursor.min(frame.tail.len());
        let before_cursor = self.width(&frame.tail[..cursor_bytes], Style::new(TEXT));
        let scroll = (left + tokens_width + before_cursor + 2 - right).max(0);

        let clipped = |color| Style {
            clip: (left, right),
            ..Style::new(color)
        };
        let mut x = left - scroll;
        for (index, (glyph, rest, width, chip)) in tokens.iter().enumerate() {
            // Only the newest can be arriving.
            let seen = match frame.chip_fade {
                Some(alpha) if index == newest => alpha,
                _ => 255,
            };
            let outer = width + 2 * CHIP_PADDING;
            let chip_left = x.max(left);
            let chip_right = (x + outer).min(right);
            if chip_right > chip_left {
                let shape = Rect {
                    x: chip_left,
                    y: rect.y + (rect.height - CHIP_HEIGHT) as i32 / 2,
                    width: (chip_right - chip_left) as u32,
                    height: CHIP_HEIGHT,
                };
                self.shaded(
                    shape,
                    CHIP_HEIGHT as f32 / 2.0,
                    chip.top.faded(seen),
                    chip.bottom.faded(seen),
                );
            }
            let inner = x + CHIP_PADDING;
            let used = self.text(inner, text_y, glyph, clipped(chip.glyph.faded(seen)), None);
            if !rest.is_empty() {
                self.text(
                    inner + used,
                    text_y,
                    rest,
                    clipped(chip.text.faded(seen)),
                    None,
                );
            }
            x += outer + CHIP_GAP;
        }

        let cursor_x = x + before_cursor;
        if frame.tail.is_empty()
            && frame.ghost.is_none()
            && let Some(waiting) = &frame.placeholder
        {
            self.text(x + 4, text_y, waiting, clipped(MUTED), None);
        }
        x += self.text(x, text_y, &frame.tail, clipped(TEXT), None);
        if let Some(ghost) = &frame.ghost {
            self.text(x, text_y, ghost, clipped(GHOST), None);
        }
        // What the search is still waiting for, flush right in the bar (§7.1).
        // It is not part of the query and is drawn only where it does not
        // meet what was typed, so typing is never covered by it, and being in
        // the bar it moves no card (§5.12).
        if let Some(busy) = &frame.busy {
            let width = self.width(busy, Style::new(MUTED));
            let at = right - width;
            if x + CHIP_GAP * 3 < at {
                self.text(
                    at,
                    text_y,
                    busy,
                    clipped(MUTED.faded(frame.busy_strength)),
                    None,
                );
            }
        }
        let caret = Rect {
            x: cursor_x,
            y: text_y + 1,
            width: 2,
            height: LINE_HEIGHT as u32 - 2,
        };
        if self.caret > 0 {
            self.rounded(caret, 0.0, TEXT.faded(self.caret));
        }
    }

    /// Selection mark, glyph, any visual, then the primary line with its
    /// supporting line beneath, and trailing accessories flush right (§10.2).
    /// Only the first supporting line is shown; a card has room for one.
    fn card(&mut self, card: &PresentedCard, layout: CardLayout, appear: u8) {
        let rect = layout.rect;
        let middle = rect.y + (rect.height as i32 - LINE_HEIGHT as i32) / 2;
        let right = rect.x + rect.width as i32 - INSET;
        let quiet = if card.cursor { CURSOR_QUIET } else { MUTED };
        // An unavailable card is dimmed as a whole, picture and all. Its
        // reason stays at full strength: that is the part to be read (§10.4).
        let kept = if card.unavailable.is_some() {
            UNAVAILABLE_OPACITY
        } else {
            255
        };
        let body = (u16::from(kept) * u16::from(appear) / 255) as u8;
        // A mark rather than a tint: selection is never colour alone (§10.4).
        if card.selected {
            self.text(
                rect.x + 4,
                middle,
                "•",
                Style::new(TEXT.faded(appear)),
                None,
            );
        }

        // The picture a card shows, whether it is a well or an icon, tints
        // the row behind it.
        let tint = card
            .spec
            .visual
            .as_ref()
            .and_then(|visual| self.previews.get(&visual.image))
            .and_then(|thumbnail| thumbnail.tint);
        // A row with no picture at all is tinted by its glyph's kind, more
        // faintly. A row whose picture is still coming is left plain, so the
        // colour does not change when it arrives.
        let accent = card
            .spec
            .visual
            .is_none()
            .then(|| kind_accent(&card.spec.glyph))
            .flatten();
        if let Some(tint) = tint {
            self.wash(rect, calmed(tint), WASH_ALPHA, body);
        } else if let Some(accent) = accent {
            self.wash(rect, accent.wash, KIND_WASH_ALPHA, body);
        }

        let glyph = one_line(&card.spec.glyph);
        let glyph_width = self.width(&glyph, Style::new(TEXT)).min(GLYPH_WIDTH);
        let glyph_x = rect.x + GLYPH_COLUMN + (GLYPH_WIDTH - glyph_width) / 2;
        let color = TEXT.faded(body);
        // Only the glyph takes the kind's hue; the name stays plain text.
        let glyph_color = accent.map_or(TEXT, |accent| accent.glyph).faded(body);
        let pulsing = self.pulsing;
        let pulse = pulsing.get(&card.key);
        // A live slot showing its fallback is muted; one that just changed
        // flashes. The reason it is muted is said in words beside the card.
        let status = card.spec.gauges.status.as_ref();
        let live = |slot: CardSlot, base: Rgba| {
            if card.spec.bound_unavailable.contains_key(&slot) {
                return base.mixed(MUTED, STALE_MIX);
            }
            // A status tints the glyph and the marker that says it in words.
            let spoken = match (status, &slot) {
                (Some(status), CardSlot::Glyph) => Some(status.level),
                (Some(status), CardSlot::Marker(index)) if *index == status.text => {
                    Some(status.level)
                }
                _ => None,
            };
            if let Some(level) = spoken {
                return base.mixed(status_color(level), 255);
            }
            pulse.map_or(base, |pulse| pulse.tint(&slot, base))
        };
        // An accessory visual takes the glyph's place once it is there; until
        // then, and if it cannot be read, the glyph holds it (§10.2).
        let icon = card
            .spec
            .visual
            .as_ref()
            .filter(|visual| visual.prominence == VisualProminence::Accessory)
            .and_then(|visual| self.previews.get(&visual.image));
        match icon {
            Some(icon) => {
                let well = Rect {
                    x: rect.x + GLYPH_COLUMN + (GLYPH_WIDTH - ICON_SIZE as i32) / 2,
                    y: rect.y + (rect.height - ICON_SIZE) as i32 / 2,
                    width: ICON_SIZE,
                    height: ICON_SIZE,
                };
                self.picture(well, icon, PICTURE_RADIUS, body);
            }
            None => {
                self.text(
                    glyph_x,
                    middle,
                    &glyph,
                    Style::new(live(CardSlot::Glyph, glyph_color)),
                    None,
                );
            }
        }

        let shape = card_shape(card);
        let mut primary_x = rect.x + PRIMARY_COLUMN;
        if let Some((well_width, well_height)) = shape.well {
            let well = Rect {
                x: primary_x,
                y: rect.y + (rect.height - well_height) as i32 / 2,
                width: well_width,
                height: well_height,
            };
            match (&card.spec.visual, &card.spec.gauges.series) {
                (Some(visual), _) => match self.previews.get(&visual.image) {
                    Some(thumbnail) => self.picture(well, thumbnail, PICTURE_RADIUS, body),
                    None => self.rounded(well, PICTURE_RADIUS, RAISED.faded(body)),
                },
                (None, Some(series)) => {
                    self.rounded(well, PICTURE_RADIUS, RAISED.faded(body));
                    let tint = series_tint(card);
                    self.graph(well, &series.samples, tint.faded(body));
                }
                (None, None) => {}
            }
            primary_x += well_width as i32 + INSET;
        }

        let mut primary_right = right;
        let accessories = accessories(card);
        if !accessories.is_empty() {
            let room = (right - primary_x) * 3 / 5;
            let used = self.accessories(
                &accessories,
                right,
                middle,
                room,
                quiet,
                body,
                appear,
                &live,
            );
            primary_right = right - used - INSET;
        }

        let room = Some(primary_right - primary_x);
        let below = &card.spec.supporting[..card.spec.supporting.len().min(shape.supporting)];
        // The lines are centred in the row as one block.
        let block = (1 + below.len() as i32) * LINE_HEIGHT as i32;
        let primary_y = rect.y + (rect.height as i32 - block) / 2;
        self.marked_text(
            primary_x,
            primary_y,
            &card.spec.primary,
            &card.spec.primary_matches,
            Style::new(live(CardSlot::Primary, color)),
            room,
        );
        for (index, line) in below.iter().enumerate() {
            let y = primary_y + (index as i32 + 1) * LINE_HEIGHT as i32;
            let color = live(CardSlot::Supporting(index), quiet.faded(body));
            // Where this line quotes what was found, shown as the name's are.
            let found: Vec<Range<usize>> = card
                .spec
                .supporting_matches
                .iter()
                .filter(|(at, _)| *at == index)
                .map(|(_, range)| range.clone())
                .collect();
            self.marked_text(primary_x, y, line, &found, Style::small(color), room);
        }
    }

    /// A faint wash of `tint` from the card's left edge, fading out by
    /// `WASH_REACH` of its width. Under the text, and weak enough that the
    /// text keeps its contrast; it adds no meaning, so nothing is lost
    /// without it (§10.4).
    fn wash(&mut self, rect: Rect, tint: [u8; 3], alpha: u8, strength: u8) {
        let Some(path) = rounded_path(
            rect.x as f32,
            rect.y as f32,
            rect.width as f32,
            rect.height as f32,
            RADIUS,
        ) else {
            return;
        };
        let start = Rgba(tint[0], tint[1], tint[2], alpha).faded(strength);
        let end = Rgba(tint[0], tint[1], tint[2], 0);
        let Some(shader) = LinearGradient::new(
            Point::from_xy(rect.x as f32, 0.0),
            Point::from_xy(rect.x as f32 + rect.width as f32 * WASH_REACH, 0.0),
            vec![
                GradientStop::new(0.0, start.fill()),
                GradientStop::new(1.0, end.fill()),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        let paint = Paint {
            shader,
            ..Paint::default()
        };
        self.pixmap().fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    /// Lays accessories out from `right` leftward in the author's order, as
    /// many as fit in `room`, and returns the width taken. A badge is a small
    /// pill, a note plain text, a meter a bar and a spark a small graph. The
    /// words are the text form of the rest (§10.4).
    #[allow(clippy::too_many_arguments)]
    fn accessories(
        &mut self,
        accessories: &[Accessory],
        right: i32,
        middle: i32,
        room: i32,
        quiet: Rgba,
        body: u8,
        appear: u8,
        live: &dyn Fn(CardSlot, Rgba) -> Rgba,
    ) -> i32 {
        let mut used = 0;
        // The last is placed first, so when room runs out it is the earliest
        // that goes, which is the decoration before the words.
        for accessory in accessories.iter().rev() {
            let gap = if used > 0 { ACCESSORY_GAP } else { 0 };
            let (text, pad, color) = match accessory {
                Accessory::Badge(text, marker) => {
                    let color = quiet.faded(body);
                    let color = live(CardSlot::Marker(*marker), color);
                    (text, BADGE_PADDING, color)
                }
                Accessory::Note(text) => (text, 0, quiet.faded(appear)),
                Accessory::Meter { permille, level } => {
                    let wanted = METER_WIDTH;
                    if used > 0 && used + gap + wanted > room {
                        break;
                    }
                    let x = right - used - gap - wanted;
                    let bar = Rect {
                        x,
                        y: middle + (LINE_HEIGHT as i32 - METER_HEIGHT as i32) / 2,
                        width: wanted as u32,
                        height: METER_HEIGHT,
                    };
                    self.rounded(bar, 2.0, TRACK.faded(body));
                    let filled = Rect {
                        width: (wanted as u32 * u32::from(*permille) / 1000).max(1),
                        ..bar
                    };
                    if *permille > 0 {
                        self.rounded(filled, 2.0, level_color(*level).faded(body));
                    }
                    used += gap + wanted;
                    continue;
                }
                Accessory::Spark { samples, level } => {
                    let wanted = SPARK_WIDTH;
                    if used > 0 && used + gap + wanted > room {
                        break;
                    }
                    let spark = Rect {
                        x: right - used - gap - wanted,
                        y: middle + (LINE_HEIGHT as i32 - SPARK_HEIGHT) / 2,
                        width: wanted as u32,
                        height: SPARK_HEIGHT as u32,
                    };
                    self.graph(spark, samples, level_color(*level).faded(body));
                    used += gap + wanted;
                    continue;
                }
            };
            let style = Style::small(color);
            let wanted = self.width(text, style) + 2 * pad;
            if used > 0 && used + gap + wanted > room {
                break;
            }
            // The first may be cut to the room, never further.
            let width = wanted.min(room - used - gap).max(0);
            let x = right - used - gap - width;
            if pad > 0 {
                let pill = Rect {
                    x,
                    y: middle + (LINE_HEIGHT as i32 - BADGE_HEIGHT as i32) / 2,
                    width: width as u32,
                    height: BADGE_HEIGHT,
                };
                self.rounded(pill, BADGE_RADIUS, RAISED.faded(appear));
            }
            // Limited to the room, not to `width`: that is rounded, and a
            // limit a fraction short would clip text that fits.
            self.text(x + pad, middle, text, style, Some(width - 2 * pad));
            used += gap + width;
        }
        used
    }

    /// Recent values as an area and a line, newest at the right edge of
    /// `rect`. The horizontal scale is fixed at `GRAPH_SAMPLES` across, so a
    /// graph that is filling grows in from the right and nothing rescales as
    /// it does. Fewer than two samples have no line to draw.
    fn graph(&mut self, rect: Rect, samples: &[u16], color: Rgba) {
        let shown = &samples[samples.len().saturating_sub(GRAPH_SAMPLES)..];
        if shown.len() < 2 {
            return;
        }
        let (left, top) = (
            (rect.x + GRAPH_PADDING) as f32,
            (rect.y + GRAPH_PADDING) as f32,
        );
        let (width, height) = (
            (rect.width as i32 - 2 * GRAPH_PADDING) as f32,
            (rect.height as i32 - 2 * GRAPH_PADDING) as f32,
        );
        let step = width / (GRAPH_SAMPLES - 1) as f32;
        let right_edge = left + width;
        let points: Vec<(f32, f32)> = shown
            .iter()
            .enumerate()
            .map(|(index, value)| {
                let x = right_edge - (shown.len() - 1 - index) as f32 * step;
                let y = top + height * (1.0 - f32::from((*value).min(1000)) / 1000.0);
                (x, y)
            })
            .collect();
        let mut line = PathBuilder::new();
        line.move_to(points[0].0, points[0].1);
        for (x, y) in &points[1..] {
            line.line_to(*x, *y);
        }
        let Some(line) = line.finish() else { return };
        // The area is the same path closed down to the baseline.
        let mut area = PathBuilder::new();
        area.move_to(points[0].0, top + height);
        for (x, y) in &points {
            area.line_to(*x, *y);
        }
        area.line_to(points[points.len() - 1].0, top + height);
        area.close();
        let mut pixmap = self.pixmap();
        if let Some(area) = area.finish() {
            let mut paint = Paint::default();
            paint.set_color(color.faded(GRAPH_AREA_ALPHA).fill());
            pixmap.fill_path(
                &area,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        let mut paint = Paint::default();
        paint.set_color(color.fill());
        let stroke = Stroke {
            width: 1.5,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&line, &paint, &stroke, Transform::identity(), None);
    }

    /// A thumbnail centred in its well, its corners rounded to `radius` so
    /// that a picture and the empty well it replaces have the same shape, at
    /// `opacity` of its own strength.
    fn picture(&mut self, well: Rect, thumbnail: &Thumbnail, radius: f32, opacity: u8) {
        let left = well.x + (well.width.saturating_sub(thumbnail.width) / 2) as i32;
        let top = well.y + (well.height.saturating_sub(thumbnail.height) / 2) as i32;
        let rows = thumbnail.bgra.chunks_exact(thumbnail.width as usize * 4);
        for (row, pixels) in rows.enumerate() {
            let y = top as usize + row;
            for (column, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let offset = (y * self.width as usize + left as usize + column) * 4;
                let coverage = corner_coverage(
                    (column as u32, row as u32),
                    (thumbnail.width, thumbnail.height),
                    radius,
                ) as u16
                    * opacity as u16
                    / 255;
                if coverage == 0 {
                    continue;
                }
                if let Some(under) = self.canvas.get_mut(offset..offset + 4) {
                    // Premultiplied, so scaling every channel scales the
                    // picture's opacity and keeps it a valid colour.
                    let scaled = pixel.map(|channel| (channel as u16 * coverage / 255) as u8);
                    blend_premultiplied_bgra(under, scaled);
                }
            }
        }
    }

    #[cfg(test)]
    fn panel(&mut self, rect: Rect, panel: &PresentedPanel) {
        self.panel_appearing(rect, panel, 255);
    }

    /// The panel at `appear` of its strength, 0 to 255: a panel that has just
    /// changed into another fades in rather than switching in one frame.
    fn panel_appearing(&mut self, rect: Rect, panel: &PresentedPanel, appear: u8) {
        // Only a heading: said quietly, not boxed, so it cannot be taken for
        // a card (a subject's glyph, if it has one, leads the line).
        if is_heading_only(panel) {
            let heading = match &panel.spec.visual {
                Some(visual) => format!("{} {}", visual.glyph, panel.spec.heading.value),
                None => panel.spec.heading.value.clone(),
            };
            self.line(rect, INSET, &heading, Style::new(MUTED.faded(appear)));
            return;
        }
        self.rounded(rect, RADIUS, RAISED.faded(appear));
        let mut line = Rect {
            y: rect.y + PANEL_PADDING as i32,
            height: LINE_HEIGHT as u32,
            ..rect
        };
        let mut heading = panel.spec.heading.value.clone();
        match &panel.spec.visual {
            Some(visual) if has_visual_well(panel) => {
                let well = Rect {
                    x: rect.x + PANEL_PADDING as i32,
                    y: line.y,
                    width: PANEL_VISUAL,
                    height: PANEL_VISUAL,
                };
                match self.previews.get(std::path::Path::new(&visual.image.value)) {
                    Some(thumbnail) => self.picture(well, thumbnail, PANEL_PICTURE_RADIUS, appear),
                    None => {
                        self.rounded(well, PANEL_PICTURE_RADIUS, RAISED.faded(appear));
                        // A subject that is its glyph leads with it, at size and
                        // in its own colours; any other glyph stands in quietly.
                        if visual.prominence == VisualProminence::Dominant {
                            let style = Style::lead(TEXT.faded(appear));
                            let width = advance(&shape(self.fonts, &visual.glyph, style));
                            let x = well.x + (PANEL_VISUAL as i32 - width) / 2;
                            let y = well.y + (PANEL_VISUAL as i32 - style.line_height as i32) / 2;
                            self.text(x, y, &visual.glyph, style, None);
                        } else {
                            let x = well.x + (PANEL_VISUAL as i32 - GLYPH_WIDTH) / 2;
                            let y = well.y + (PANEL_VISUAL as i32 - LINE_HEIGHT as i32) / 2;
                            self.text(x, y, &visual.glyph, Style::new(MUTED.faded(appear)), None);
                        }
                    }
                }
                let taken = (PANEL_VISUAL + PANEL_PADDING) as i32;
                line.x += taken;
                line.width -= taken as u32;
            }
            Some(visual) => heading = format!("{} {heading}", visual.glyph),
            None => {}
        }
        self.line(line, INSET, &heading, Style::new(TEXT.faded(appear)));
        // Every field says what it is, picture or not: a value alone ("2 KB",
        // "1920 × 1080") is not a fact until its name is beside it.
        let (columns, rows) = field_grid(panel);
        let label_width = if columns == 2 {
            PANEL_LABEL_WIDTH_NARROW
        } else {
            PANEL_LABEL_WIDTH
        };
        let cell_width = line.width / columns as u32;
        for (index, field) in panel.spec.fields.iter().take(columns * rows).enumerate() {
            let cell = Rect {
                x: line.x + (index / rows) as i32 * cell_width as i32,
                y: line.y + ((index % rows) as i32 + 1) * LINE_HEIGHT as i32,
                width: cell_width,
                height: LINE_HEIGHT as u32,
            };
            // A field with no name (a Provider's bare supporting line) uses
            // the whole cell for its value.
            let taken = if field.label.is_empty() {
                0
            } else {
                label_width + INSET
            };
            if taken > 0 {
                let label = Rect {
                    width: taken as u32,
                    ..cell
                };
                self.line(
                    label,
                    INSET,
                    &field.label,
                    Style::small(MUTED.faded(appear)),
                );
            }
            match &field.progress {
                Some(progress) => {
                    let bar = Rect {
                        x: cell.x + taken,
                        width: cell.width.saturating_sub(taken as u32),
                        ..cell
                    };
                    self.progress(bar, &progress.value, &field.value.value, appear);
                }
                None => self.line(
                    cell,
                    INSET + taken,
                    &field.value.value,
                    Style::new(PANEL_TEXT.faded(appear)),
                ),
            }
        }
    }

    /// What a key does, then the key. An unavailable one is faint and says so
    /// in its text (§10.4).
    fn hint(&mut self, rect: Rect, hint: &PresentedHint) {
        let (color, label) = match &hint.unavailable {
            Some(reason) => (MUTED, reason.text().to_string()),
            None => (PANEL_TEXT, hint.label.clone()),
        };
        let y = rect.y + (rect.height as i32 - LINE_HEIGHT as i32) / 2;
        let key = hint.key.to_string();
        let width = self.width(&key, Style::small(MUTED)) + 12;
        let well = Rect {
            x: rect.x + INSET,
            y: rect.y + 3,
            width: width as u32,
            height: rect.height - 6,
        };
        self.rounded(well, 4.0, RAISED);
        self.text(well.x + 6, y, &key, Style::small(MUTED), None);
        let x = well.x + width + 8;
        let text = format!("{}  {label}", hint.glyph);
        let room = rect.x + rect.width as i32 - x;
        self.text(x, y, &text, Style::small(color), Some(room));
    }

    /// A bar filled to `fraction`, with its text form after it (§10.4).
    fn progress(&mut self, line: Rect, fraction: &str, text: &str, appear: u8) {
        // No fraction means nothing is under way: the line stays reserved and
        // empty (§10.5).
        let Ok(fraction) = fraction.parse::<f32>() else {
            return;
        };
        let width = line.width as i32 - 2 * INSET - PROGRESS_TEXT;
        let bar = Rect {
            x: line.x + INSET,
            y: line.y + (line.height - PROGRESS_HEIGHT) as i32 / 2,
            width: width.max(0) as u32,
            height: PROGRESS_HEIGHT,
        };
        self.rounded(bar, 2.0, TRACK.faded(appear));
        let fraction = fraction.clamp(0.0, 1.0);
        let filled = Rect {
            width: (bar.width as f32 * fraction).round() as u32,
            ..bar
        };
        if filled.width > 0 {
            self.rounded(filled, 2.0, TOKEN_TEXT.faded(appear));
        }
        let after = Rect {
            x: bar.x + bar.width as i32,
            width: (PROGRESS_TEXT + INSET) as u32,
            ..line
        };
        self.line(after, INSET, text, Style::small(MUTED.faded(appear)));
    }

    /// Text vertically centred in `rect`, starting `indent` in, ellipsized
    /// before it would leave.
    fn line(&mut self, rect: Rect, indent: i32, text: &str, style: Style) {
        let y = rect.y + (rect.height as i32 - LINE_HEIGHT as i32) / 2;
        let room = rect.width as i32 - indent - INSET;
        self.text(rect.x + indent, y, text, style, Some(room));
    }

    fn width(&mut self, text: &str, style: Style) -> i32 {
        advance(&shape(self.fonts, text, style))
    }

    /// `text` cut short with an ellipsis until it fits in `room` pixels.
    /// Cut by characters, never bytes, so a multi-byte character is not split.
    fn fit(&mut self, text: &str, room: i32) -> String {
        if self.width(text, Style::new(TEXT)) <= room {
            return text.to_string();
        }
        let mut kept: Vec<char> = text.chars().collect();
        while !kept.is_empty() {
            kept.pop();
            let candidate: String =
                kept.iter().collect::<String>().trim_end().to_string() + "\u{2026}";
            if self.width(&candidate, Style::new(TEXT)) <= room {
                return candidate;
            }
        }
        "\u{2026}".to_string()
    }

    /// A line of text with the runs in `matches` picked out: set in a
    /// highlight colour over a faint fill. The pieces are drawn one after
    /// another from running advances, so kerning across a boundary is lost,
    /// which is not worth a second drawing pass over the same glyphs.
    fn marked_text(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        matches: &[Range<usize>],
        style: Style,
        room: Option<i32>,
    ) {
        let pieces = pieces(text, matches);
        if pieces.len() == 1 && !pieces[0].1 {
            self.text(x, y, text, style, room);
            return;
        }
        let mut at = x;
        for (range, marked) in pieces {
            let piece = &text[range];
            let left = room.map(|room| room - (at - x));
            if left.is_some_and(|left| left <= 0) {
                break;
            }
            let piece_style = if marked {
                Style {
                    color: style.color.mixed(MATCH_TEXT, 255),
                    ..style
                }
            } else {
                style
            };
            let advance = self.width(piece, piece_style);
            if marked {
                let shown = left.map_or(advance, |left| advance.min(left));
                let fill = Rect {
                    x: at - 1,
                    y: y + 1,
                    width: (shown + 2).max(0) as u32,
                    height: LINE_HEIGHT as u32 - 2,
                };
                self.rounded(fill, 3.0, MATCH_FILL.faded(style.color.3));
            }
            self.text(at, y, piece, piece_style, left);
            at += advance;
        }
    }

    /// Draws one line and returns its advance. Text longer than `max_width`
    /// fades out over its last few pixels rather than ending in an ellipsis,
    /// which takes room from the words and shifts as they change.
    fn text(&mut self, x: i32, y: i32, text: &str, style: Style, max_width: Option<i32>) -> i32 {
        let buffer = shape(self.fonts, text, style);
        let full = advance(&buffer);
        let canvas = &mut *self.canvas;
        let stride = self.width as usize;
        let (left, mut right) = (style.clip.0.max(0), style.clip.1.min(self.width as i32));
        let strength = style.color.3;
        let mut width = full;
        let mut fade = None;
        if let Some(room) = max_width
            && full > room
        {
            right = right.min(x + room);
            fade = Some(right);
            width = room.max(0);
        }
        let mut buffer = buffer;
        buffer.draw(
            &mut self.fonts.system,
            self.swash,
            style.color.text(),
            |glyph_x, glyph_y, _, _, glyph_color| {
                let pixel_x = x + glyph_x;
                let pixel_y = y + glyph_y;
                if pixel_x < left || pixel_x >= right || pixel_y < 0 {
                    return;
                }
                let offset = (pixel_y as usize * stride + pixel_x as usize) * 4;
                if offset + 3 < canvas.len() {
                    // wl_shm's ARGB8888 is premultiplied, and glyph passes can
                    // overlap, so this composites rather than copies.
                    let mut source = premultiplied_bgra(glyph_color.as_rgba());
                    // The shaper takes only the colour's RGB for a glyph's mask,
                    // so its alpha is applied here.
                    let mut kept = u16::from(strength);
                    if let Some(edge) = fade {
                        kept = kept * u16::from(fade_alpha(edge - pixel_x)) / 255;
                    }
                    if kept < 255 {
                        source = source.map(|part| (u16::from(part) * kept / 255) as u8);
                    }
                    blend_premultiplied_bgra(&mut canvas[offset..offset + 4], source);
                }
            },
        );
        width
    }

    fn pixmap(&mut self) -> PixmapMut<'_> {
        PixmapMut::from_bytes(self.canvas, self.width, self.height)
            .expect("surface dimensions fit canvas")
    }

    /// A rounded rectangle lit from above: `top` at its upper edge, `bottom`
    /// at its foot.
    fn shaded(&mut self, rect: Rect, radius: f32, top: Rgba, bottom: Rgba) {
        let Some(path) = rounded_path(
            rect.x as f32,
            rect.y as f32,
            rect.width as f32,
            rect.height as f32,
            radius,
        ) else {
            return;
        };
        let Some(shader) = LinearGradient::new(
            Point::from_xy(0.0, rect.y as f32),
            Point::from_xy(0.0, (rect.y + rect.height as i32) as f32),
            vec![
                GradientStop::new(0.0, top.fill()),
                GradientStop::new(1.0, bottom.fill()),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        let paint = Paint {
            shader,
            ..Paint::default()
        };
        self.pixmap().fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    fn rounded(&mut self, rect: Rect, radius: f32, color: Rgba) {
        let Some(path) = rounded_path(
            rect.x as f32,
            rect.y as f32,
            rect.width as f32,
            rect.height as f32,
            radius,
        ) else {
            return;
        };
        let mut paint = Paint::default();
        paint.set_color(color.fill());
        self.pixmap().fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// tiny-skia has no rounded rectangle; a quadratic per corner is close enough
/// at these radii.
fn rounded_path(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<Path> {
    let radius = radius.min(width / 2.0).min(height / 2.0);
    let (right, bottom) = (x + width, y + height);
    let mut path = PathBuilder::new();
    path.move_to(x + radius, y);
    path.line_to(right - radius, y);
    path.quad_to(right, y, right, y + radius);
    path.line_to(right, bottom - radius);
    path.quad_to(right, bottom, right - radius, bottom);
    path.line_to(x + radius, bottom);
    path.quad_to(x, bottom, x, bottom - radius);
    path.line_to(x, y + radius);
    path.quad_to(x, y, x + radius, y);
    path.close();
    path.finish()
}

/// A file name or stdin line may hold newlines or tabs; a row is one line.
fn one_line(text: &str) -> Cow<'_, str> {
    if text.contains(char::is_control) {
        Cow::Owned(text.replace(char::is_control, " "))
    } else {
        Cow::Borrowed(text)
    }
}

/// A gauge's colour: its status' where it has one, else a plain light grey.
fn level_color(level: Option<StatusLevel>) -> Rgba {
    level.map_or(Rgba(200, 200, 200, 255), status_color)
}

fn series_tint(card: &PresentedCard) -> Rgba {
    level_color(card.spec.gauges.status.as_ref().map(|status| status.level))
}

/// What trails a card (§10.2).
#[derive(Debug, PartialEq, Eq)]
enum Accessory {
    /// A short marker the author or Core declared, set as a pill.
    Badge(String, usize),
    /// The reason an unavailable card cannot run (§5.10), as plain words.
    Note(String),
    /// A bar filled to thousandths: decoration over a marker (§10.4).
    Meter {
        permille: u16,
        level: Option<StatusLevel>,
    },
    /// A small graph, likewise.
    Spark {
        samples: Vec<u16>,
        level: Option<StatusLevel>,
    },
}

/// Markers first, then the reason, which sits at the far right.
fn accessories(card: &PresentedCard) -> Vec<Accessory> {
    let mut parts = Vec::new();
    // Decoration goes first, so it is what gives way when room is short.
    let level = card.spec.gauges.status.as_ref().map(|status| status.level);
    if let Some(series) = &card.spec.gauges.series
        && series.prominence == VisualProminence::Accessory
    {
        parts.push(Accessory::Spark {
            samples: series.samples.clone(),
            level,
        });
    }
    if let Some(meter) = &card.spec.gauges.meter {
        parts.push(Accessory::Meter {
            permille: meter.permille,
            level,
        });
    }
    parts.extend(
        card.spec
            .markers
            .iter()
            .enumerate()
            .map(|(index, marker)| Accessory::Badge(one_line(marker).into_owned(), index)),
    );
    // Why live slots are showing what they last had, once for each reason.
    let mut said = Vec::new();
    let reasons = card
        .spec
        .bound_unavailable
        .values()
        .chain(card.unavailable.as_ref());
    for reason in reasons {
        let note = format!("unavailable: {}", reason.text());
        if !said.contains(&note) {
            said.push(note);
        }
    }
    parts.extend(said.into_iter().map(Accessory::Note));
    parts
}

/// A chip's glyph and the rest of its text, split so each can have its own
/// colour. A label that already starts with its glyph (`@files`) is not
/// given it twice: the glyph is its first part and the rest follows with no
/// gap.
fn chip_parts(glyph: &str, label: &str) -> (String, String) {
    match label.strip_prefix(glyph) {
        Some(rest) => (glyph.to_string(), rest.to_string()),
        None => (glyph.to_string(), format!(" {label}")),
    }
}

fn shape(fonts: &mut Fonts, text: &str, style: Style) -> Buffer {
    fonts.shape(
        &one_line(text),
        style.size,
        style.line_height,
        style.tracking,
    )
}

fn advance(buffer: &Buffer) -> i32 {
    buffer
        .layout_runs()
        .flat_map(|run| run.glyphs.iter())
        .map(|glyph| glyph.x + glyph.w)
        .fold(0.0, f32::max)
        .round() as i32
}

/// `text` cut into runs, each with whether it was matched. Matches that do
/// not fit the text (out of order, past its end, or inside a character) are
/// taken to mean there are none, so a stale list can never split a character
/// or panic. Text with control characters is left whole: it is drawn with
/// them replaced, which would move every offset.
fn pieces(text: &str, matches: &[Range<usize>]) -> Vec<(Range<usize>, bool)> {
    let sound = !text.contains(char::is_control)
        && matches.iter().all(|m| {
            m.start < m.end
                && m.end <= text.len()
                && text.is_char_boundary(m.start)
                && text.is_char_boundary(m.end)
        })
        && matches.windows(2).all(|pair| pair[0].end <= pair[1].start);
    if !sound {
        return vec![(0..text.len(), false)];
    }
    let mut pieces = Vec::new();
    let mut at = 0;
    for m in matches {
        if m.start > at {
            pieces.push((at..m.start, false));
        }
        pieces.push((m.clone(), true));
        at = m.end;
    }
    if at < text.len() || pieces.is_empty() {
        pieces.push((at..text.len(), false));
    }
    pieces
}

/// How much of clipped text survives `distance` pixels short of where it is
/// cut: all of it until `FADE_WIDTH` from the edge, then a straight ramp.
fn fade_alpha(distance: i32) -> u8 {
    (distance.clamp(0, FADE_WIDTH) * 255 / FADE_WIDTH) as u8
}

/// How much of the pixel at `(x, y)` of a `width` by `height` picture lies
/// inside its rounded corners, 0 to 255. Only the corner squares can be
/// partly outside; the circle's edge is anti-aliased over one pixel.
fn corner_coverage((x, y): (u32, u32), (width, height): (u32, u32), radius: f32) -> u8 {
    let radius = radius.min(width as f32 / 2.0).min(height as f32 / 2.0);
    // The pixel's centre, measured from the nearest corner's circle centre.
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    let dx = radius - px.min(width as f32 - px);
    let dy = radius - py.min(height as f32 - py);
    if dx <= 0.0 || dy <= 0.0 {
        return 255;
    }
    let outside = (dx * dx + dy * dy).sqrt() - radius;
    ((0.5 - outside).clamp(0.0, 1.0) * 255.0).round() as u8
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fixtures::frame, layout::layout};

    /// Buffers are reused, so a shorter window must erase what a taller one
    /// left, and leave everything below itself transparent.
    #[test]
    fn a_window_that_shrinks_leaves_nothing_behind() {
        let mut fonts = Fonts::named().expect("the primary face is installed");
        let mut swash = SwashCache::new();
        let mut canvas = vec![0; (DEFAULT_WIDTH * SURFACE_HEIGHT * 4) as usize];
        let mut paint = |canvas: &mut [u8], cards, stale| {
            let frame = frame(cards);
            let layout = layout(&frame, 0, true, DEFAULT_WIDTH);
            let previews = Previews::default();
            Painter {
                previews: &previews,
                canvas,
                width: DEFAULT_WIDTH,
                height: SURFACE_HEIGHT,
                stale,
                caret: 255,
                opacity: 255,
                arriving: &BTreeMap::new(),
                pulsing: &BTreeMap::new(),
                pose: Pose::of(&layout),
                hover: None,
                fonts: &mut fonts,
                swash: &mut swash,
            }
            .paint(&layout, &frame);
            layout.height
        };

        let tall = paint(&mut canvas, 10, 0);
        let short = paint(&mut canvas, 1, tall);

        assert!(short < tall);
        let below = (DEFAULT_WIDTH * short * 4) as usize;
        assert!(canvas[below..].iter().all(|byte| *byte == 0));
        assert!(canvas[..below].iter().any(|byte| *byte != 0));
    }
    use crate::fixtures::card;

    #[test]
    fn fills_are_written_in_wl_shm_byte_order() {
        let mut canvas = [0_u8; 4];
        let mut pixmap = PixmapMut::from_bytes(&mut canvas, 1, 1).unwrap();
        pixmap.fill(Rgba(73, 92, 116, 255).fill());
        assert_eq!(canvas, [116, 92, 73, 255]);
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
    fn long_text_stops_at_its_room_and_fades_into_it() {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 40 * 4) as usize];
        let text = "a-very-long-file-name".repeat(20);
        let mut painter = Painter {
            canvas: &mut canvas,
            width: DEFAULT_WIDTH,
            height: 40,
            stale: 0,
            caret: 255,
            opacity: 255,
            arriving: &BTreeMap::new(),
            pulsing: &BTreeMap::new(),
            pose: Pose {
                height: 40,
                highlight: None,
            },
            hover: None,
            previews: &Previews::default(),
            fonts: &mut fonts,
            swash: &mut swash,
        };
        let drawn = painter.text(10, 0, &text, Style::new(TEXT), Some(200));
        assert_eq!(drawn, 200);

        let column_ink = |x: usize| -> u32 {
            (0..40)
                .map(|y| canvas[(y * DEFAULT_WIDTH as usize + x) * 4 + 3] as u32)
                .sum()
        };
        // Nothing at or past the edge; something well inside it.
        assert_eq!(column_ink(210), 0);
        assert_eq!(column_ink(300), 0);
        assert!((10..180).any(|x| column_ink(x) > 0));
        // The last pixels are fainter than the same glyphs further in: compare
        // the strongest column of each band.
        let strongest = |range: std::ops::Range<usize>| range.map(column_ink).max().unwrap();
        assert!(strongest(205..210) < strongest(100..150));
    }

    #[test]
    fn the_fade_ramps_from_nothing_at_the_edge_to_everything() {
        assert_eq!(fade_alpha(0), 0);
        assert_eq!(fade_alpha(-5), 0);
        assert_eq!(fade_alpha(FADE_WIDTH), 255);
        assert_eq!(fade_alpha(FADE_WIDTH * 3), 255);
        assert!(fade_alpha(FADE_WIDTH / 2) > 100 && fade_alpha(FADE_WIDTH / 2) < 155);
    }

    #[test]
    fn a_label_is_tracked_wider_than_its_plain_text_would_be() {
        let mut fonts = Fonts::named().unwrap();
        let plain = Style {
            size: LABEL_TEXT_SIZE,
            ..Style::new(MUTED)
        };
        let tracked = Style::label(MUTED);
        let width = |fonts: &mut Fonts, style| advance(&shape(fonts, "RECENT", style));
        assert!(width(&mut fonts, tracked) > width(&mut fonts, plain));
    }

    #[test]
    fn an_unavailable_card_is_dimmer_than_an_available_one_but_its_reason_is_not() {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let ink = |unavailable: bool, fonts: &mut Fonts, swash: &mut SwashCache| {
            let mut card = card("notes");
            card.unavailable = unavailable.then_some(manifold_vocab::Unavailable::Disabled);
            let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 40 * 4) as usize];
            let rect = Rect {
                x: 0,
                y: 4,
                width: DEFAULT_WIDTH,
                height: ROW_HEIGHT,
            };
            Painter {
                canvas: &mut canvas,
                width: DEFAULT_WIDTH,
                height: 40,
                stale: 0,
                caret: 255,
                opacity: 255,
                arriving: &BTreeMap::new(),
                pulsing: &BTreeMap::new(),
                pose: Pose {
                    height: 40,
                    highlight: None,
                },
                hover: None,
                previews: &Previews::default(),
                fonts,
                swash,
            }
            .card(
                &card,
                CardLayout {
                    rect,
                    heading: None,
                },
                255,
            );
            // The primary line, left of where the trailing reason sits.
            let strongest = |from: usize, to: usize| {
                (0..40)
                    .flat_map(|y| (from..to).map(move |x| (x, y)))
                    .map(|(x, y)| canvas[(y * DEFAULT_WIDTH as usize + x) * 4 + 3])
                    .max()
                    .unwrap()
            };
            (
                strongest(48, 120),
                strongest(DEFAULT_WIDTH as usize - 220, DEFAULT_WIDTH as usize - 14),
            )
        };
        let (available, _) = ink(false, &mut fonts, &mut swash);
        let (dimmed, reason) = ink(true, &mut fonts, &mut swash);
        assert!(
            u32::from(dimmed) < u32::from(available) * 3 / 4,
            "{dimmed} against {available}"
        );
        assert!(reason > dimmed);
    }

    /// Paints `count` cards with the given opening opacity and arrivals, and
    /// returns the canvas and the window's height.
    fn painted(opacity: u8, arriving: &BTreeMap<CardKey, u8>) -> (Vec<u8>, u32) {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let frame = frame(3);
        let layout = layout(&frame, 0, true, DEFAULT_WIDTH);
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * SURFACE_HEIGHT * 4) as usize];
        Painter {
            canvas: &mut canvas,
            width: DEFAULT_WIDTH,
            height: SURFACE_HEIGHT,
            stale: 0,
            caret: 255,
            opacity,
            arriving,
            pulsing: &BTreeMap::new(),
            pose: Pose::of(&layout),
            hover: None,
            previews: &Previews::default(),
            fonts: &mut fonts,
            swash: &mut swash,
        }
        .paint(&layout, &frame);
        (canvas, layout.height)
    }

    #[test]
    fn a_window_that_is_opening_is_fainter_and_stays_inside_itself() {
        let (whole, height) = painted(255, &BTreeMap::new());
        let (opening, _) = painted(100, &BTreeMap::new());
        let window = (DEFAULT_WIDTH * height * 4) as usize;
        let alpha = |canvas: &[u8]| {
            canvas[3..window]
                .iter()
                .step_by(4)
                .map(|a| *a as u32)
                .sum::<u32>()
        };
        assert!(alpha(&opening) < alpha(&whole) * 2 / 3);
        assert!(opening[window..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_card_that_is_arriving_is_fainter_than_the_same_card_arrived() {
        let frame = frame(3);
        let second = frame.cards[1].key.clone();
        let (whole, _) = painted(255, &BTreeMap::new());
        let (arriving, _) = painted(255, &BTreeMap::from([(second, 20)]));
        // The second card's row; only its text can differ from the window.
        let layout = layout(&frame, 0, true, DEFAULT_WIDTH);
        let rect = layout.cards[1].rect;
        let ink = |canvas: &[u8]| {
            let mut best = 0_u32;
            for y in rect.y..rect.bottom() {
                for x in 48..400 {
                    let at = (y as usize * DEFAULT_WIDTH as usize + x) * 4;
                    // Text is lighter than the window it sits on.
                    best = best.max(u32::from(canvas[at + 2]));
                }
            }
            best
        };
        assert!(ink(&arriving) < ink(&whole));
    }

    #[test]
    fn a_card_with_a_red_picture_is_washed_red_from_the_left() {
        let mut previews = Previews::default();
        // Every opaque pixel red, in wl_shm order.
        let bgra = [0, 0, 220, 255].repeat(24 * 24);
        previews.insert(("cover.png".into(), Some(Thumbnail::new(24, 24, bgra))));
        let mut card = card("album");
        card.spec.visual = Some(manifold_vocab::CardVisual {
            image: "cover.png".into(),
            prominence: manifold_vocab::VisualProminence::Accessory,
        });
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 40 * 4) as usize];
        Painter {
            canvas: &mut canvas,
            width: DEFAULT_WIDTH,
            height: 40,
            stale: 0,
            caret: 255,
            opacity: 255,
            arriving: &BTreeMap::new(),
            pulsing: &BTreeMap::new(),
            pose: Pose {
                height: 40,
                highlight: None,
            },
            hover: None,
            previews: &previews,
            fonts: &mut fonts,
            swash: &mut swash,
        }
        .card(
            &card,
            CardLayout {
                rect: Rect {
                    x: 0,
                    y: 4,
                    width: DEFAULT_WIDTH,
                    height: ROW_HEIGHT,
                },
                heading: None,
            },
            255,
        );
        // Red sits third in a wl_shm pixel; the row is empty at these columns
        // apart from the wash.
        let red_at = |x: usize| canvas[(20 * DEFAULT_WIDTH as usize + x) * 4 + 2];
        let (near, far) = (red_at(2), red_at(DEFAULT_WIDTH as usize - 20));
        assert!(near > 0 && far == 0, "{near} then {far}");
    }

    #[test]
    fn a_pulsing_slot_is_painted_toward_the_highlight() {
        let mut card = card("0:30");
        // No glyph, so no kind hue: this measures the text colour alone.
        card.spec.glyph.clear();
        card.spec.bound_slots = vec![manifold_vocab::BoundSlot {
            slot: CardSlot::Primary,
            subscription: manifold_vocab::SubscriptionName("player".into()),
            field: "position".into(),
        }];
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let mut redness = |strength: Option<u8>| {
            let pulsing = strength
                .map(|strength| {
                    BTreeMap::from([(
                        card.key.clone(),
                        Pulse {
                            strength,
                            slots: [CardSlot::Primary].into(),
                        },
                    )])
                })
                .unwrap_or_default();
            let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 40 * 4) as usize];
            Painter {
                canvas: &mut canvas,
                width: DEFAULT_WIDTH,
                height: 40,
                stale: 0,
                caret: 255,
                opacity: 255,
                arriving: &BTreeMap::new(),
                pulsing: &pulsing,
                pose: Pose {
                    height: 40,
                    highlight: None,
                },
                hover: None,
                previews: &Previews::default(),
                fonts: &mut fonts,
                swash: &mut swash,
            }
            .card(
                &card,
                CardLayout {
                    rect: Rect {
                        x: 0,
                        y: 4,
                        width: DEFAULT_WIDTH,
                        height: ROW_HEIGHT,
                    },
                    heading: None,
                },
                255,
            );
            // Text colour is the same in every pixel it covers; red is the
            // weaker of the two channels once it is pulled toward blue-white.
            let (mut red, mut blue) = (0_u32, 0_u32);
            for pixel in canvas.as_chunks::<4>().0 {
                blue += u32::from(pixel[0]);
                red += u32::from(pixel[2]);
            }
            (red, blue)
        };
        let (plain_red, plain_blue) = redness(None);
        let (pulsed_red, pulsed_blue) = redness(Some(255));
        // TEXT is grey (equal channels); the highlight is bluer than red.
        assert!(plain_blue.abs_diff(plain_red) < plain_red / 20);
        assert!(pulsed_blue > pulsed_red);
    }

    #[test]
    fn text_is_cut_into_matched_and_plain_runs() {
        assert_eq!(pieces("my-notes.md", &[]), [(0..11, false)]);
        let one = std::iter::once(3..8).collect::<Vec<_>>();
        assert_eq!(
            pieces("my-notes.md", &one),
            [(0..3, false), (3..8, true), (8..11, false)]
        );
        let ends = [0..2, 9..11];
        assert_eq!(
            pieces("my-notes.md", &ends),
            [(0..2, true), (2..9, false), (9..11, true)]
        );
    }

    #[test]
    fn matches_that_cannot_be_trusted_leave_the_text_whole() {
        let one = |start, end| std::iter::once(start..end).collect::<Vec<_>>();
        let whole = |matches: &[Range<usize>]| pieces("héllo", matches) == [(0..6, false)];
        // Past the end, inside the two-byte é, backwards, overlapping, empty.
        assert!(whole(&one(2, 9)));
        assert!(whole(&one(2, 3)));
        assert!(whole(&one(4, 2)));
        assert!(whole(&[0..3, 2..5]));
        assert!(whole(&one(3, 3)));
        assert_eq!(
            pieces("a\tb", &std::iter::once(0..1).collect::<Vec<_>>()),
            [(0..3, false)]
        );
    }

    #[test]
    fn a_matched_run_is_painted_in_the_highlight_and_the_rest_is_not() {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 40 * 4) as usize];
        let mut painter = Painter {
            canvas: &mut canvas,
            width: DEFAULT_WIDTH,
            height: 40,
            stale: 0,
            caret: 255,
            opacity: 255,
            arriving: &BTreeMap::new(),
            pulsing: &BTreeMap::new(),
            pose: Pose {
                height: 40,
                highlight: None,
            },
            hover: None,
            previews: &Previews::default(),
            fonts: &mut fonts,
            swash: &mut swash,
        };
        let style = Style::new(TEXT);
        let before = painter.width("aaaa", style);
        let found = std::iter::once(4..8).collect::<Vec<_>>();
        painter.marked_text(10, 0, "aaaabbbb", &found, style, Some(300));
        // Grey text has equal channels; the highlight is yellow: more red
        // than blue.
        let bluish = |from: i32, to: i32| {
            let mut sums = (0_u32, 0_u32);
            for y in 0..40 {
                for x in from..to {
                    let at = (y * DEFAULT_WIDTH as usize + x as usize) * 4;
                    sums.0 += u32::from(canvas[at]);
                    sums.1 += u32::from(canvas[at + 2]);
                }
            }
            sums
        };
        let (plain_blue, plain_red) = bluish(10, 10 + before);
        let (marked_blue, marked_red) = bluish(12 + before, 10 + 2 * before);
        assert!(plain_blue.abs_diff(plain_red) < plain_red / 10);
        assert!(marked_red > marked_blue);
    }

    fn painter_on<'a>(
        canvas: &'a mut [u8],
        fonts: &'a mut Fonts,
        swash: &'a mut SwashCache,
        previews: &'a Previews,
    ) -> Painter<'a> {
        Painter {
            canvas,
            width: DEFAULT_WIDTH,
            height: 60,
            stale: 0,
            caret: 255,
            opacity: 255,
            arriving: Box::leak(Box::default()),
            pulsing: Box::leak(Box::default()),
            pose: Pose {
                height: 60,
                highlight: None,
            },
            hover: None,
            previews,
            fonts,
            swash,
        }
    }

    #[test]
    fn a_graph_is_drawn_inside_its_rect_with_the_newest_value_at_the_right() {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let previews = Previews::default();
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 60 * 4) as usize];
        let rect = Rect {
            x: 100,
            y: 4,
            width: 88,
            height: 52,
        };
        // Low for ever, then high at the very end.
        let mut samples = vec![50_u16; 20];
        samples.push(950);
        painter_on(&mut canvas, &mut fonts, &mut swash, &previews).graph(
            rect,
            &samples,
            Rgba(255, 255, 255, 255),
        );
        let ink = |x: usize, y: usize| canvas[(y * DEFAULT_WIDTH as usize + x) * 4 + 3];
        // Nothing outside the rect.
        assert_eq!(ink(90, 30), 0);
        assert_eq!(ink(200, 30), 0);
        // The right edge reaches the top (a high value); the left has none
        // there, because the graph is only twenty-one samples old.
        let top_rows = |x: usize| (4..16).map(|y| ink(x, y) as u32).sum::<u32>();
        assert!(top_rows(100 + 84) > 0, "newest value is high at the right");
        assert_eq!(top_rows(100 + 8), 0, "oldest end is low and empty above");
    }

    #[test]
    fn fewer_than_two_samples_draw_no_graph() {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let previews = Previews::default();
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 60 * 4) as usize];
        let rect = Rect {
            x: 0,
            y: 0,
            width: 88,
            height: 52,
        };
        for samples in [&[][..], &[500][..]] {
            painter_on(&mut canvas, &mut fonts, &mut swash, &previews).graph(
                rect,
                samples,
                Rgba(255, 255, 255, 255),
            );
        }
        assert!(canvas.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn decoration_goes_before_the_words_so_it_is_what_gives_way() {
        use manifold_vocab::{Gauges, Meter, Series, Status};
        let mut card = card("Memory");
        card.spec.markers = vec!["40%".into()];
        card.spec.gauges = Gauges {
            meter: Some(Meter {
                permille: 400,
                text: 0,
            }),
            series: Some(Series {
                samples: vec![1, 2],
                prominence: VisualProminence::Accessory,
                text: 0,
            }),
            status: Some(Status {
                level: StatusLevel::Warning,
                text: 0,
            }),
        };
        let level = Some(StatusLevel::Warning);
        assert_eq!(
            accessories(&card),
            [
                Accessory::Spark {
                    samples: vec![1, 2],
                    level
                },
                Accessory::Meter {
                    permille: 400,
                    level
                },
                Accessory::Badge("40%".into(), 0),
            ]
        );
    }

    #[test]
    fn with_little_room_the_bar_goes_and_the_words_stay() {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let previews = Previews::default();
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 60 * 4) as usize];
        let parts = [
            Accessory::Meter {
                permille: 500,
                level: None,
            },
            Accessory::Badge("40%".into(), 0),
        ];
        let mut painter = painter_on(&mut canvas, &mut fonts, &mut swash, &previews);
        let roomy = painter.accessories(&parts, 900, 8, 300, MUTED, 255, 255, &|_, base| base);
        let tight = painter.accessories(&parts, 900, 8, 45, MUTED, 255, 255, &|_, base| base);
        assert!(roomy > METER_WIDTH);
        // Only the badge fits, and it is the last, so it always stays.
        assert!(tight > 0 && tight < METER_WIDTH);
    }

    #[test]
    fn a_status_tints_the_glyph_and_the_marker_that_says_it() {
        use manifold_vocab::{Gauges, Status};
        let mut card = card("Temperature");
        card.spec.glyph = "T".into();
        card.spec.markers = vec!["91°C".into()];
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let previews = Previews::default();
        let mut redness = |level: Option<StatusLevel>| {
            card.spec.gauges = Gauges {
                status: level.map(|level| Status { level, text: 0 }),
                ..Gauges::default()
            };
            let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 60 * 4) as usize];
            painter_on(&mut canvas, &mut fonts, &mut swash, &previews).card(
                &card,
                CardLayout {
                    rect: Rect {
                        x: 0,
                        y: 4,
                        width: DEFAULT_WIDTH,
                        height: ROW_HEIGHT,
                    },
                    heading: None,
                },
                255,
            );
            // Glyph column only: red channel less blue (wl_shm order b,g,r).
            let (mut red, mut blue) = (0_i64, 0_i64);
            for y in 0..60 {
                for x in 10..40 {
                    let at = (y * DEFAULT_WIDTH as usize + x) * 4;
                    blue += i64::from(canvas[at]);
                    red += i64::from(canvas[at + 2]);
                }
            }
            red - blue
        };
        let plain = redness(None);
        let critical = redness(Some(StatusLevel::Critical));
        // A plain glyph carries its kind's hue; a status replaces that outright.
        assert!(critical > plain + 300, "critical is red: {critical}");
    }

    #[test]
    fn a_picture_loses_its_corners_and_keeps_its_middle() {
        let size = (24, 24);
        assert_eq!(corner_coverage((0, 0), size, 5.0), 0);
        assert_eq!(corner_coverage((23, 23), size, 5.0), 0);
        assert_eq!(corner_coverage((12, 12), size, 5.0), 255);
        // Along an edge, away from a corner, nothing is taken.
        assert_eq!(corner_coverage((12, 0), size, 5.0), 255);
        assert_eq!(corner_coverage((0, 12), size, 5.0), 255);
        // The corner's edge is partial, not a staircase.
        assert!((1..255).contains(&(corner_coverage((1, 1), size, 5.0) as u32)));
    }

    /// A colour's hue in degrees, 0 to 360.
    fn hue(color: Rgba) -> f32 {
        let [red, green, blue] = [color.0, color.1, color.2].map(|c| f32::from(c) / 255.0);
        let (high, low) = (red.max(green).max(blue), red.min(green).min(blue));
        let spread = high - low;
        let degrees = if spread == 0.0 {
            0.0
        } else if high == red {
            60.0 * (((green - blue) / spread) % 6.0)
        } else if high == green {
            60.0 * ((blue - red) / spread + 2.0)
        } else {
            60.0 * ((red - green) / spread + 4.0)
        };
        degrees.rem_euclid(360.0)
    }

    /// Hue, because it is what reads as a different kind of thing: a sum of
    /// channel differences rewards extremes and calls muted colours alike.
    #[test]
    fn every_kind_of_token_has_a_hue_clearly_apart_from_every_other() {
        use manifold_vocab::CommittedTokenKind::*;
        let kinds = [Container, Modifier, Scope, Action];
        let hues = kinds.map(|kind| hue(chip(kind).top));
        for one in 0..kinds.len() {
            for other in one + 1..kinds.len() {
                let gap = (hues[one] - hues[other]).abs();
                let gap = gap.min(360.0 - gap);
                assert!(
                    gap >= 40.0,
                    "{:?} against {:?}: {gap} degrees",
                    kinds[one],
                    kinds[other]
                );
            }
        }
    }

    fn token(
        kind: manifold_vocab::CommittedTokenKind,
        label: &str,
    ) -> manifold_vocab::CommittedToken {
        manifold_vocab::CommittedToken {
            key: CardKey::Action(manifold_vocab::ActionId::from_str(label)),
            label: label.to_string(),
            glyph: "@".to_string(),
            kind,
        }
    }

    /// The Entry painted for `frame`, and the alpha of each pixel in a row
    /// near the top of a chip, where there is body and no glyph.
    fn chip_row(frame: &Frame) -> Vec<u8> {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let previews = Previews::default();
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 60 * 4) as usize];
        let rect = Rect {
            x: 0,
            y: 4,
            width: DEFAULT_WIDTH,
            height: ENTRY_HEIGHT,
        };
        painter_on(&mut canvas, &mut fonts, &mut swash, &previews).entry(rect, frame);
        let y = 4 + (ENTRY_HEIGHT - CHIP_HEIGHT) as usize / 2 + 3;
        (0..DEFAULT_WIDTH as usize)
            .map(|x| canvas[(y * DEFAULT_WIDTH as usize + x) * 4 + 3])
            .collect()
    }

    /// The most alpha any pixel of the pending note reaches, painted in a
    /// bar whose typed text is short enough to leave room for it.
    fn note_peak(strength: u8) -> u8 {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let previews = Previews::default();
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 60 * 4) as usize];
        let rect = Rect {
            x: 0,
            y: 4,
            width: DEFAULT_WIDTH,
            height: ENTRY_HEIGHT,
        };
        let frame = Frame {
            busy: Some("searching YouTube…".to_string()),
            busy_strength: strength,
            ..Frame::default()
        };
        painter_on(&mut canvas, &mut fonts, &mut swash, &previews).entry(rect, &frame);
        // Only the right-hand end of the bar, where the note is and nothing
        // else is.
        let from = (DEFAULT_WIDTH as usize) * 2 / 3;
        (4..4 + ENTRY_HEIGHT as usize)
            .flat_map(|y| (from..DEFAULT_WIDTH as usize).map(move |x| (y, x)))
            .map(|(y, x)| canvas[(y * DEFAULT_WIDTH as usize + x) * 4 + 3])
            .max()
            .unwrap()
    }

    #[test]
    fn the_pending_note_is_drawn_dimmer_when_it_breathes_out() {
        let whole = note_peak(255);
        let dim = note_peak(60);
        assert!(whole > 100, "the note is there: {whole}");
        assert!(dim > 0, "and dimmed is still drawn: {dim}");
        assert!(dim < whole / 2, "dimmed: {dim} against {whole}");
    }

    /// Lengths of the unbroken runs of chip body along a row.
    fn runs(row: &[u8]) -> Vec<usize> {
        let mut found = Vec::new();
        let mut length = 0;
        for alpha in row {
            if *alpha > 40 {
                length += 1;
            } else if length > 0 {
                found.push(length);
                length = 0;
            }
        }
        found
    }

    #[test]
    fn only_the_newest_chip_keeps_its_label() {
        use manifold_vocab::CommittedTokenKind::*;
        let frame = Frame {
            tokens: vec![
                token(Container, "@a-long-container-name"),
                token(Modifier, "@a-long-modifier-name"),
            ],
            ..Frame::default()
        };
        // The caret is a run too, but a thin one.
        let widths: Vec<_> = runs(&chip_row(&frame))
            .into_iter()
            .filter(|run| *run > 8)
            .collect();
        assert_eq!(widths.len(), 2, "{widths:?}");
        // The first is its glyph and its padding; the last has the words.
        assert!(widths[0] < 40, "{widths:?}");
        assert!(widths[1] > 2 * widths[0], "{widths:?}");
    }

    #[test]
    fn a_lone_chip_is_the_newest_and_says_its_words() {
        use manifold_vocab::CommittedTokenKind::*;
        let frame = Frame {
            tokens: vec![token(Action, "@a-long-action-name")],
            ..Frame::default()
        };
        assert!(runs(&chip_row(&frame))[0] > 100);
    }

    #[test]
    fn a_chip_that_is_arriving_is_fainter_than_the_same_chip_arrived() {
        use manifold_vocab::CommittedTokenKind::*;
        let mut frame = Frame {
            tokens: vec![token(Action, "@x")],
            ..Frame::default()
        };
        // What the chip adds over the Entry's own background.
        let added = |frame: &Frame| -> u32 {
            chip_row(frame)
                .iter()
                .map(|a| u32::from(a.saturating_sub(16)))
                .sum()
        };
        let whole = added(&frame);
        frame.chip_fade = Some(30);
        let fading = added(&frame);
        assert!(fading < whole / 2, "{fading} against {whole}");
    }

    #[test]
    fn where_a_supporting_line_quotes_what_was_found_it_is_marked_like_a_name() {
        let ink = |matches: Vec<(usize, Range<usize>)>| -> u64 {
            let mut card = card("notes.txt");
            card.spec.supporting = vec!["12: call the foo".to_string()];
            card.spec.supporting_matches = matches;
            let mut fonts = Fonts::named().unwrap();
            let mut swash = SwashCache::new();
            let previews = Previews::default();
            let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 60 * 4) as usize];
            painter_on(&mut canvas, &mut fonts, &mut swash, &previews).card(
                &card,
                CardLayout {
                    rect: Rect {
                        x: 0,
                        y: 4,
                        width: DEFAULT_WIDTH,
                        height: TALL_ROW_HEIGHT,
                    },
                    heading: None,
                },
                255,
            );
            // Yellow-ish ink: red and green well above blue.
            canvas
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| {
                    let [blue, green, red, alpha] = p.map(i32::from);
                    alpha > 0 && red > blue + 40 && green > blue + 25
                })
                .count() as u64
        };
        assert_eq!(ink(Vec::new()), 0);
        assert!(ink(vec![(0, 4..7)]) > 20);
        // A range for another line marks nothing here.
        assert_eq!(ink(vec![(1, 4..7)]), 0);
    }

    #[test]
    fn a_pinned_token_has_no_colour_and_is_fainter_than_any_chip() {
        use manifold_vocab::CommittedTokenKind::*;
        let neutral = |c: Rgba| c.0 == c.1 && c.1 == c.2;
        assert!(neutral(PINNED.top) && neutral(PINNED.bottom));
        assert!(neutral(PINNED.glyph) && neutral(PINNED.text));
        // Dimmer text than the Entry's own, so it reads as the mode.
        const { assert!(PINNED.text.0 < TEXT.0) };
        for kind in [Container, Modifier, Action] {
            let bright = |c: Rgba| u32::from(c.0) + u32::from(c.1) + u32::from(c.2);
            assert!(bright(PINNED.text) < bright(chip(kind).text));
        }
        // Painted, its body is fainter than the same token unpinned.
        let faint = Frame {
            tokens: vec![token(Modifier, "@x")],
            pinned: 1,
            ..Frame::default()
        };
        let typed = Frame {
            pinned: 0,
            ..faint.clone()
        };
        let peak = |frame: &Frame| {
            // Skip the thin caret: the chip body is the widest run's alpha.
            let row = chip_row(frame);
            let run: Vec<u8> = row
                .iter()
                .copied()
                .filter(|a| *a > 16 && *a < 255)
                .collect();
            run.iter().map(|a| u32::from(*a)).max().unwrap_or(0)
        };
        assert!(
            peak(&faint) < peak(&typed),
            "{} against {}",
            peak(&faint),
            peak(&typed)
        );
    }

    #[test]
    fn a_heading_only_panel_is_not_boxed_but_one_with_fields_is() {
        use crate::fixtures::panel;
        let fill_at_the_right_edge = |panel: &PresentedPanel| -> u8 {
            let mut fonts = Fonts::named().unwrap();
            let mut swash = SwashCache::new();
            let previews = Previews::default();
            let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 60 * 4) as usize];
            let rect = Rect {
                x: 0,
                y: 4,
                width: DEFAULT_WIDTH,
                height: 50,
            };
            painter_on(&mut canvas, &mut fonts, &mut swash, &previews).panel(rect, panel);
            // Far from any text, inside the rect.
            canvas[(20 * DEFAULT_WIDTH as usize + DEFAULT_WIDTH as usize - 40) * 4 + 3]
        };
        assert_eq!(fill_at_the_right_edge(&panel(0)), 0, "a line has no fill");
        assert!(fill_at_the_right_edge(&panel(2)) > 0, "a box does");
    }

    #[test]
    fn a_heading_only_panel_is_said_quietly() {
        use crate::fixtures::panel;
        let ink = |panel: &PresentedPanel| -> u32 {
            let mut fonts = Fonts::named().unwrap();
            let mut swash = SwashCache::new();
            let previews = Previews::default();
            let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 60 * 4) as usize];
            let rect = Rect {
                x: 0,
                y: 4,
                width: DEFAULT_WIDTH,
                height: HEADING_HEIGHT,
            };
            painter_on(&mut canvas, &mut fonts, &mut swash, &previews).panel(rect, panel);
            // The brightest channel anywhere: the text colour at its peak.
            canvas
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| u32::from(p[2]))
                .max()
                .unwrap()
        };
        // Muted, so no brighter than the muted colour (it is not TEXT).
        assert!(ink(&panel(0)) <= u32::from(MUTED.0) + 4);
        assert!(ink(&panel(0)) > 60, "and it is drawn");
    }

    #[test]
    fn a_chip_is_a_little_lighter_at_the_top_than_at_the_foot() {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let previews = Previews::default();
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 60 * 4) as usize];
        let rect = Rect {
            x: 0,
            y: 4,
            width: 80,
            height: CHIP_HEIGHT,
        };
        let top = Rgba(200, 200, 200, 255);
        let bottom = Rgba(180, 180, 180, 255);
        painter_on(&mut canvas, &mut fonts, &mut swash, &previews).shaded(rect, 13.0, top, bottom);
        let at = |y: usize| canvas[(y * DEFAULT_WIDTH as usize + 40) * 4 + 1];
        let (high, low) = (at(5), at(4 + CHIP_HEIGHT as usize - 2));
        assert!(high > low, "{high} against {low}");
        // Slight: well under a visible step.
        assert!(high - low < 25);
    }

    #[test]
    fn control_characters_cannot_add_lines_to_a_row() {
        assert_eq!(one_line("two\nlines\there"), "two lines here");
    }

    #[test]
    fn a_label_carrying_its_own_sigil_is_not_prefixed_twice() {
        assert_eq!(chip_parts("@", "@files"), ("@".into(), "files".into()));
        assert_eq!(chip_parts("#", "lua"), ("#".into(), " lua".into()));
    }

    #[test]
    fn markers_become_badges_and_the_reason_a_note_after_them() {
        let mut card = card("a");
        card.spec.markers = vec!["M".to_string(), "↑".to_string()];
        card.unavailable = Some(manifold_vocab::Unavailable::Disabled);
        assert_eq!(
            accessories(&card),
            [
                Accessory::Badge("M".into(), 0),
                Accessory::Badge("↑".into(), 1),
                Accessory::Note("unavailable: disabled".into())
            ]
        );
    }

    #[test]
    fn a_live_slot_showing_its_fallback_is_named_in_words_once_per_reason() {
        let mut card = card("a");
        card.spec.bound_unavailable = [
            (CardSlot::Primary, manifold_vocab::Unavailable::NotRunning),
            (
                CardSlot::Supporting(0),
                manifold_vocab::Unavailable::NotRunning,
            ),
        ]
        .into();
        assert_eq!(
            accessories(&card),
            [Accessory::Note("unavailable: not running".into())]
        );
        // The card's own reason, when it is the same, is not said twice.
        card.unavailable = Some(manifold_vocab::Unavailable::NotRunning);
        assert_eq!(accessories(&card).len(), 1);
    }

    #[test]
    fn badges_that_do_not_fit_drop_from_the_left_and_the_last_always_stays() {
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let mut canvas = vec![0_u8; (DEFAULT_WIDTH * 40 * 4) as usize];
        let mut painter = Painter {
            canvas: &mut canvas,
            width: DEFAULT_WIDTH,
            height: 40,
            stale: 0,
            caret: 255,
            opacity: 255,
            arriving: &BTreeMap::new(),
            pulsing: &BTreeMap::new(),
            pose: Pose {
                height: 40,
                highlight: None,
            },
            hover: None,
            previews: &Previews::default(),
            fonts: &mut fonts,
            swash: &mut swash,
        };
        let badges: Vec<_> = ["first", "second", "third"]
            .map(|name| Accessory::Badge(name.to_string(), 0))
            .into();
        let wide = painter.accessories(&badges, 900, 8, 600, MUTED, 255, 255, &|_, base| base);
        let narrow = painter.accessories(&badges, 900, 8, 90, MUTED, 255, 255, &|_, base| base);
        assert!(wide <= 600 && narrow <= 90);
        assert!(narrow > 0 && narrow < wide);
    }

    /// The cards painted as rows on a canvas that starts as `ground`.
    fn paint_rows(cards: &[PresentedCard], previews: &Previews, ground: [u8; 4]) -> (Vec<u8>, u32) {
        let height = cards.len() as u32 * (ROW_HEIGHT + 4) + 8;
        let mut canvas: Vec<u8> = ground
            .iter()
            .copied()
            .cycle()
            .take((DEFAULT_WIDTH * height * 4) as usize)
            .collect();
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let mut painter = Painter {
            canvas: &mut canvas,
            width: DEFAULT_WIDTH,
            height,
            stale: 0,
            caret: 255,
            opacity: 255,
            arriving: &BTreeMap::new(),
            pulsing: &BTreeMap::new(),
            pose: Pose {
                height,
                highlight: None,
            },
            hover: None,
            previews,
            fonts: &mut fonts,
            swash: &mut swash,
        };
        for (index, card) in cards.iter().enumerate() {
            painter.card(
                card,
                CardLayout {
                    rect: Rect {
                        x: 0,
                        y: 4 + index as i32 * (ROW_HEIGHT as i32 + 4),
                        width: DEFAULT_WIDTH,
                        height: ROW_HEIGHT,
                    },
                    heading: None,
                },
                255,
            );
        }
        (canvas, height)
    }

    fn glyph_card(name: &str, glyph: &str) -> PresentedCard {
        let mut card = card(name);
        card.spec.glyph = glyph.to_string();
        card
    }

    fn picture_card(name: &str, image: &str) -> PresentedCard {
        let mut card = glyph_card(name, "\u{f2d0}");
        card.spec.visual = Some(manifold_vocab::CardVisual {
            image: image.into(),
            prominence: manifold_vocab::VisualProminence::Accessory,
        });
        card
    }

    #[test]
    fn a_glyph_takes_one_hue_everywhere_and_the_hues_are_few() {
        let glyphs: Vec<String> = (0xf000_u32..0xf040)
            .filter_map(char::from_u32)
            .map(String::from)
            .collect();
        let hues: std::collections::BTreeSet<[u8; 3]> = glyphs
            .iter()
            .map(|glyph| kind_accent(glyph).unwrap().wash)
            .collect();
        assert!((3..=5).contains(&hues.len()), "{} hues", hues.len());
        assert_eq!(
            kind_accent("\u{f07b}").unwrap().wash,
            kind_accent(" \u{f07b} ").unwrap().wash
        );
        assert!(kind_accent("  ").is_none());
        // Never a chip's hue: a colour keeps one meaning.
        for hue in hues {
            for chip in [[54, 150, 170], [148, 92, 196], [204, 124, 40]] {
                assert_ne!(hue, chip);
            }
        }
    }

    #[test]
    fn a_picture_is_calmed_toward_its_own_grey() {
        let spread =
            |c: [u8; 3]| u16::from(*c.iter().max().unwrap()) - u16::from(*c.iter().min().unwrap());
        for vivid in [[220_u8, 30, 30], [30, 200, 60], [40, 60, 230]] {
            let calm = calmed(vivid);
            assert!(
                spread(calm) < spread(vivid) * 3 / 4,
                "{vivid:?} -> {calm:?}"
            );
            assert!(spread(calm) > 0, "not drained of colour");
        }
        assert_eq!(calmed([90, 90, 90]), [90, 90, 90]);
    }

    #[test]
    fn a_glyph_row_is_washed_more_faintly_than_a_picture_row_and_a_pending_one_not_at_all() {
        let mut previews = Previews::default();
        previews.insert((
            "cover.png".into(),
            Some(Thumbnail::new(24, 24, [0, 0, 220, 255].repeat(24 * 24))),
        ));
        let cards = [
            glyph_card("plain", "\u{f07b}"),
            picture_card("pictured", "cover.png"),
            picture_card("pending", "not-yet.png"),
        ];
        let (canvas, _) = paint_rows(&cards, &previews, [0; 4]);
        let alpha_at = |row: usize| {
            let y = 4 + row * (ROW_HEIGHT as usize + 4) + ROW_HEIGHT as usize / 2;
            canvas[(y * DEFAULT_WIDTH as usize + 2) * 4 + 3]
        };
        let (plain, pictured, pending) = (alpha_at(0), alpha_at(1), alpha_at(2));
        assert!(plain > 0, "a glyph row is not blank");
        assert!(plain < pictured, "{plain} against {pictured}");
        assert_eq!(pending, 0, "a row awaiting its picture stays plain");
    }

    /// Renders mixed made-up rows to a PNG, to be looked at while tuning.
    /// `MANIFOLD_FIXTURE_PNG=/path/out.png cargo test -p manifold-frontend-wayland
    /// tuning_fixture -- --ignored`
    #[test]
    #[ignore = "writes a picture for a person to look at"]
    fn tuning_fixture() {
        let Some(path) = std::env::var_os("MANIFOLD_FIXTURE_PNG") else {
            return;
        };
        let mut previews = Previews::default();
        for (name, [b, g, r]) in [
            ("orange.png", [30_u8, 110, 240]),
            ("blue.png", [220, 120, 40]),
            ("green.png", [60, 190, 70]),
            ("grey.png", [120, 120, 120]),
        ] {
            previews.insert((
                name.into(),
                Some(Thumbnail::new(24, 24, [b, g, r, 255].repeat(24 * 24))),
            ));
        }
        let mut cards = vec![
            picture_card("Terminal", "orange.png"),
            picture_card("Browser", "blue.png"),
            glyph_card("notes.txt", "\u{f15c}"),
            glyph_card("projects", "\u{f07b}"),
            picture_card("Editor", "green.png"),
            glyph_card("Rust", "\u{f121}"),
            glyph_card("web/example/ann", "\u{f084}"),
            glyph_card("Open URL", "\u{f08e}"),
            picture_card("Files", "grey.png"),
            glyph_card("Copy", "\u{f0c5}"),
            glyph_card("Play", "\u{f04b}"),
            glyph_card("smile", "\u{f118}"),
        ];
        cards[2].cursor = true;
        let (mut canvas, height) = paint_rows(&cards, &previews, [16, 16, 18, 255]);
        // wl_shm order is blue, green, red; a PNG wants red, green, blue.
        for pixel in canvas.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        image::save_buffer(
            path,
            &canvas,
            DEFAULT_WIDTH,
            height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }

    /// Entries with each kind of chip, to a PNG, to be looked at while tuning.
    #[test]
    #[ignore = "writes a picture for a person to look at"]
    fn chip_fixture() {
        use manifold_vocab::CommittedTokenKind::*;
        let Some(path) = std::env::var_os("MANIFOLD_FIXTURE_PNG") else {
            return;
        };
        let glyph = |kind, label: &str, glyph: &str| {
            let mut token = token(kind, label);
            token.glyph = glyph.to_string();
            token
        };
        let files = glyph(Scope, "Files", "\u{f07b}");
        let lua = glyph(Modifier, "type:lua", "\u{f02b}");
        let frames = [
            vec![files.clone()],
            vec![files.clone(), lua.clone()],
            vec![glyph(Container, "projects", "\u{f07b}")],
            vec![glyph(Action, "Open", "\u{f08e}")],
            vec![
                glyph(Scope, "Music", "\u{f001}"),
                glyph(Modifier, "albums", "\u{f0025}"),
            ],
        ];
        let height = frames.len() as u32 * (ENTRY_HEIGHT + 6) + 6;
        let mut canvas: Vec<u8> = [16_u8, 16, 18, 255]
            .iter()
            .copied()
            .cycle()
            .take((DEFAULT_WIDTH * height * 4) as usize)
            .collect();
        let mut fonts = Fonts::named().unwrap();
        let mut swash = SwashCache::new();
        let previews = Previews::default();
        for (index, tokens) in frames.into_iter().enumerate() {
            let frame = Frame {
                tokens,
                ..Frame::default()
            };
            let rect = Rect {
                x: 0,
                y: 6 + index as i32 * (ENTRY_HEIGHT as i32 + 6),
                width: DEFAULT_WIDTH,
                height: ENTRY_HEIGHT,
            };
            let mut painter = painter_on(&mut canvas, &mut fonts, &mut swash, &previews);
            painter.height = height;
            painter.pose.height = height;
            painter.entry(rect, &frame);
        }
        for pixel in canvas.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        image::save_buffer(
            path,
            &canvas,
            DEFAULT_WIDTH,
            height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}
