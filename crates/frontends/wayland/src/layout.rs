//! Geometry only. Every height is a theme constant multiplied by a count, so
//! layout needs no fonts and no value can move anything (§10.5).

use crate::{Frame, theme::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub(crate) fn bottom(self) -> i32 {
        self.y + self.height as i32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CardLayout {
    pub rect: Rect,
    /// A non-selectable row above the first card of a section (§9.2).
    pub heading: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub height: u32,
    pub entry: Rect,
    pub panel: Option<Rect>,
    pub notices: Vec<Rect>,
    pub first_card: usize,
    pub cards: Vec<CardLayout>,
    /// Which of `cards` the Cursor is on.
    pub cursor: Option<usize>,
    pub scrollbar: Option<Rect>,
}

impl Layout {
    pub(crate) fn anchor(&self) -> i32 {
        SURFACE_MARGIN + self.entry.y
    }
}

/// A full-width row of the content column.
fn row(y: i32, height: u32) -> Rect {
    Rect {
        x: PADDING as i32,
        y,
        width: WIDTH - 2 * PADDING,
        height,
    }
}

/// `follow` keeps the Cursor in view; without it the view stays where it was
/// scrolled to.
pub(crate) fn layout(frame: &Frame, current_start: usize, follow: bool) -> Layout {
    let cursor = frame.cards.iter().position(|card| card.cursor).unwrap_or(0);
    let first_card = if follow {
        viewport_start(current_start, frame.cards.len(), cursor)
    } else {
        current_start.min(last_start(frame.cards.len()))
    };
    let entry = row(PADDING as i32, ENTRY_HEIGHT);
    let mut y = entry.bottom();

    let has_body = frame.panel.is_some() || !frame.notices.is_empty() || !frame.cards.is_empty();
    if has_body {
        y += ENTRY_GAP as i32;
    }

    // Sized from the declared field count, never from their values (§10.5).
    let panel = frame.panel.as_ref().map(|panel| {
        let lines = 1 + panel.spec.fields.len() as u32;
        let rect = row(y, lines * LINE_HEIGHT as u32 + 2 * PANEL_PADDING);
        y = rect.bottom() + ROW_GAP as i32;
        rect
    });

    let notices = frame
        .notices
        .iter()
        .map(|_| {
            let rect = row(y, HEADING_HEIGHT);
            y = rect.bottom() + ROW_GAP as i32;
            rect
        })
        .collect();

    let cards: Vec<_> = frame
        .cards
        .iter()
        .skip(first_card)
        .take(MAX_VISIBLE_CARDS)
        .map(|card| {
            let heading = frame.section_headings.contains_key(&card.key).then(|| {
                let rect = row(y, HEADING_HEIGHT);
                y = rect.bottom() + ROW_GAP as i32;
                rect
            });
            let rect = row(y, ROW_HEIGHT);
            y = rect.bottom() + ROW_GAP as i32;
            CardLayout { rect, heading }
        })
        .collect();

    // Every block below the Entry leaves a gap behind it; the last one is not
    // wanted.
    if has_body {
        y -= ROW_GAP as i32;
    }

    let scrollbar = scrollbar(&cards, first_card, frame.cards.len());
    let cursor = frame
        .cards
        .iter()
        .skip(first_card)
        .take(cards.len())
        .position(|card| card.cursor);
    Layout {
        height: ((y + PADDING as i32) as u32).min(SURFACE_HEIGHT),
        entry,
        panel,
        notices,
        first_card,
        cards,
        cursor,
        scrollbar,
    }
}

/// Lives in the right padding, so it takes no width from the cards.
fn scrollbar(visible: &[CardLayout], first: usize, total: usize) -> Option<Rect> {
    if total <= visible.len() {
        return None;
    }
    let top = visible.first()?.rect.y;
    let track = (visible.last()?.rect.bottom() - top) as u32;
    let thumb = (track * visible.len() as u32 / total as u32).max(16);
    let travel = (track - thumb) as usize;
    Some(Rect {
        x: (WIDTH - PADDING / 2 - 2) as i32,
        y: top + (travel * first / (total - visible.len())) as i32,
        width: 3,
        height: thumb,
    })
}

/// The furthest down the view can start.
pub(crate) fn last_start(card_count: usize) -> usize {
    card_count.saturating_sub(MAX_VISIBLE_CARDS)
}

/// Scrolls only when the Cursor would otherwise leave the viewport.
fn viewport_start(current: usize, card_count: usize, cursor: usize) -> usize {
    let current = current.min(last_start(card_count));
    if cursor < current {
        cursor
    } else if cursor >= current + MAX_VISIBLE_CARDS {
        cursor + 1 - MAX_VISIBLE_CARDS
    } else {
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{card, frame, panel};

    #[test]
    fn entry_anchor_is_invariant_whatever_follows_it() {
        let mut with_panel = frame(3);
        with_panel.panel = Some(panel(4));
        for frame in [frame(0), frame(1), frame(20), with_panel] {
            let layout = layout(&frame, 0, true);
            assert_eq!(layout.entry, row(PADDING as i32, ENTRY_HEIGHT));
            assert_eq!(layout.anchor(), ENTRY_SCREEN_Y);
        }
    }

    #[test]
    fn an_empty_view_is_the_entry_and_its_padding_alone() {
        let layout = layout(&frame(0), 0, true);
        assert_eq!(layout.height, ENTRY_HEIGHT + 2 * PADDING);
    }

    #[test]
    fn context_panel_pushes_cards_away_from_the_entry() {
        let absent = frame(1);
        let mut present = frame(1);
        present.panel = Some(panel(3));
        let (absent, present) = (layout(&absent, 0, true), layout(&present, 0, true));
        assert_eq!(absent.entry, present.entry);
        assert!(present.cards[0].rect.y > absent.cards[0].rect.y);
    }

    #[test]
    fn at_most_ten_cards_are_painted_and_the_rest_show_as_a_scrollbar() {
        assert_eq!(layout(&frame(10), 0, true).scrollbar, None);
        let layout = layout(&frame(12), 0, true);
        assert_eq!(layout.cards.len(), MAX_VISIBLE_CARDS);
        assert!(layout.scrollbar.is_some());
    }

    #[test]
    fn scrollbar_reaches_the_end_of_its_track_with_the_last_card() {
        let mut frame = frame(50);
        frame.cards[0].cursor = false;
        frame.cards[49].cursor = true;
        let layout = layout(&frame, 0, true);
        let thumb = layout.scrollbar.expect("more cards than rows");
        assert_eq!(thumb.bottom(), layout.cards[9].rect.bottom());
    }

    #[test]
    fn a_scrolled_view_may_leave_the_cursor_behind() {
        let scrolled = layout(&frame(30), 5, false);
        assert_eq!((scrolled.first_card, scrolled.cursor), (5, None));
        assert_eq!(layout(&frame(30), 99, false).first_card, 20);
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
    fn a_full_view_with_a_panel_and_headings_fits_the_surface() {
        let mut frame = frame(50);
        frame.panel = Some(panel(6));
        frame.notices = vec!["unavailable: timed out".to_string(); 2];
        for index in 0..4 {
            frame
                .section_headings
                .insert(card(&index.to_string()).key, "Section".to_string());
        }
        let layout = layout(&frame, 0, true);
        let last = layout.cards.last().expect("cards are laid out");
        assert!(last.rect.bottom() + PADDING as i32 <= SURFACE_HEIGHT as i32);
    }

    #[test]
    fn card_content_never_changes_geometry() {
        let plain = frame(3);
        let mut rich = frame(3);
        rich.cards[0].spec.primary = "10\nand a very long tail ".repeat(40);
        rich.cards[1].spec.supporting = vec!["Size: 14 bytes".to_string()];
        rich.cards[2].spec.markers = vec!["*".to_string()];
        assert_eq!(layout(&plain, 0, true), layout(&rich, 0, true));
    }

    #[test]
    fn heading_reserves_a_row_before_its_first_card() {
        let mut frame = frame(1);
        frame
            .section_headings
            .insert(card("0").key, "Queue".to_string());
        let layout = layout(&frame, 0, true);
        let heading = layout.cards[0].heading.expect("heading row is laid out");
        assert!(heading.bottom() <= layout.cards[0].rect.y);
    }
}
