//! Geometry only. Every height is a theme constant chosen by what a card
//! declares, so layout needs no fonts and no value can move anything (§10.5).

use manifold_frontend::{PresentedCard, PresentedPanel};
use manifold_vocab::VisualProminence;

use crate::{Frame, placement::Placement, theme::*};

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
    pub width: u32,
    pub height: u32,
    pub entry: Rect,
    pub panel: Option<Rect>,
    pub notices: Vec<Rect>,
    pub first_card: usize,
    pub cards: Vec<CardLayout>,
    /// Which of `cards` the Cursor is on.
    pub cursor: Option<usize>,
    pub scrollbar: Option<Rect>,
    /// One slot per hint, along the bottom.
    pub hints: Vec<Rect>,
}

/// A full-width row of the content column.
fn row(width: u32, y: i32, height: u32) -> Rect {
    Rect {
        x: PADDING as i32,
        y,
        width: width - 2 * PADDING,
        height,
    }
}

/// `follow` keeps the Cursor in view; without it the view stays where it was
/// scrolled to.
pub(crate) fn layout(frame: &Frame, current_start: usize, follow: bool) -> Layout {
    let cursor = frame.cards.iter().position(|card| card.cursor).unwrap_or(0);
    let costs = costs(frame);
    let Placement {
        width,
        height: tallest,
        ..
    } = frame.placement;
    let list = list_height(frame);
    let first_card = if follow {
        viewport_start(current_start, &costs, cursor, list)
    } else {
        current_start.min(last_start(&costs, list))
    };
    let row = |y, height| row(width, y, height);
    let entry = row(PADDING as i32, ENTRY_HEIGHT);
    let mut y = entry.bottom();

    let has_body = frame.panel.is_some() || !frame.notices.is_empty() || !frame.cards.is_empty();
    // A heading's or notice's row already has air above its text, so it needs
    // less space before it for the gap to look like the one before a box.
    let starts_with_text = !frame.notices.is_empty()
        || frame
            .cards
            .get(first_card)
            .is_some_and(|card| frame.section_headings.contains_key(&card.key));
    let before_list = if starts_with_text { ROW_GAP } else { BLOCK_GAP } as i32;
    if has_body {
        y += if frame.panel.is_some() {
            BLOCK_GAP as i32
        } else {
            before_list
        };
    }

    // Sized from what is declared, never from the values (§10.5).
    let panel = frame.panel.as_ref().map(|panel| {
        let rect = row(y, panel_height(panel));
        y = rect.bottom() + before_list;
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

    let after_panel = y;
    let cards: Vec<_> = frame
        .cards
        .iter()
        .skip(first_card)
        .take(fitting(&costs[first_card..], list))
        .map(|card| {
            let heading = frame.section_headings.contains_key(&card.key).then(|| {
                let rect = row(y, HEADING_HEIGHT);
                y = rect.bottom() + ROW_GAP as i32;
                rect
            });
            let rect = row(y, height(card));
            y = rect.bottom() + ROW_GAP as i32;
            CardLayout { rect, heading }
        })
        .collect();

    // Whatever came last left a gap behind it, which is not wanted: a row's
    // after a notice or card, a block's after a panel with nothing beneath.
    if y != after_panel || !frame.notices.is_empty() {
        y -= ROW_GAP as i32;
    } else if panel.is_some() {
        y -= before_list;
    }

    let mut hints = Vec::new();
    if !frame.hints.is_empty() {
        y += BLOCK_GAP as i32;
        // A narrow window shares the line out rather than losing the last.
        let slot = HINT_WIDTH.min((width - 2 * PADDING) / frame.hints.len() as u32);
        hints = (0..frame.hints.len() as u32)
            .map(|index| Rect {
                x: (PADDING + index * slot) as i32,
                y,
                width: slot,
                height: HINT_HEIGHT,
            })
            .collect();
        y += HINT_HEIGHT as i32;
    }

    let scrollbar = scrollbar(width, &cards, first_card, frame.cards.len());
    let cursor = frame
        .cards
        .iter()
        .skip(first_card)
        .take(cards.len())
        .position(|card| card.cursor);
    Layout {
        width,
        height: ((y + PADDING as i32) as u32).min(tallest),
        entry,
        panel,
        notices,
        first_card,
        cards,
        cursor,
        scrollbar,
        hints,
    }
}

/// Lives in the right padding, so it takes no width from the cards.
fn scrollbar(width: u32, visible: &[CardLayout], first: usize, total: usize) -> Option<Rect> {
    if total <= visible.len() {
        return None;
    }
    let top = visible.first()?.rect.y;
    let track = (visible.last()?.rect.bottom() - top) as u32;
    let thumb = (track * visible.len() as u32 / total as u32).max(16);
    let travel = (track - thumb) as usize;
    Some(Rect {
        x: (width - PADDING / 2 - 2) as i32,
        y: top + (travel * first / (total - visible.len())) as i32,
        width: 3,
        height: thumb,
    })
}

/// Whether the panel sets a square aside for a picture.
pub(crate) fn has_visual_well(panel: &PresentedPanel) -> bool {
    panel
        .spec
        .visual
        .as_ref()
        .is_some_and(|visual| visual.prominence != VisualProminence::Accessory)
}

fn height(card: &PresentedCard) -> u32 {
    let prominent = card
        .spec
        .visual
        .as_ref()
        .is_some_and(|visual| visual.prominence != VisualProminence::Accessory);
    if prominent {
        VISUAL_ROW_HEIGHT
    } else if card.spec.supporting.is_empty() {
        ROW_HEIGHT
    } else {
        TALL_ROW_HEIGHT
    }
}

/// Sized from what is declared, never from the values (§10.5).
fn panel_height(panel: &PresentedPanel) -> u32 {
    let lines = 1 + panel.spec.fields.len() as u32;
    let text = lines * LINE_HEIGHT as u32;
    let visual = if has_visual_well(panel) {
        PANEL_VISUAL
    } else {
        0
    };
    text.max(visual) + 2 * PANEL_PADDING
}

/// What a short surface leaves the list once everything else has its room.
fn list_height(frame: &Frame) -> u32 {
    let panel = frame
        .panel
        .as_ref()
        .map_or(0, |panel| panel_height(panel) + BLOCK_GAP);
    let notices = frame.notices.len() as u32 * (HEADING_HEIGHT + ROW_GAP);
    let hints = if frame.hints.is_empty() {
        0
    } else {
        BLOCK_GAP + HINT_HEIGHT
    };
    let around = 2 * PADDING + ENTRY_HEIGHT + BLOCK_GAP + panel + notices + hints;
    LIST_HEIGHT.min(frame.placement.height.saturating_sub(around))
}

/// How far down the list each card takes the next, its heading included.
fn costs(frame: &Frame) -> Vec<u32> {
    frame
        .cards
        .iter()
        .map(|card| {
            let heading = if frame.section_headings.contains_key(&card.key) {
                HEADING_HEIGHT + ROW_GAP
            } else {
                0
            };
            heading + height(card) + ROW_GAP
        })
        .collect()
}

/// How many cards from the start of `costs` the list holds.
fn fitting(costs: &[u32], list: u32) -> usize {
    let mut used = 0;
    costs
        .iter()
        .take(MAX_VISIBLE_CARDS)
        .take_while(|cost| {
            used += **cost;
            used <= list + ROW_GAP
        })
        .count()
}

/// The furthest down the view can start.
fn last_start(costs: &[u32], list: u32) -> usize {
    (0..costs.len())
        .find(|start| start + fitting(&costs[*start..], list) == costs.len())
        .unwrap_or(0)
}

/// `last_start` for the cards of `frame`.
pub(crate) fn scroll_limit(frame: &Frame) -> usize {
    last_start(&costs(frame), list_height(frame))
}

/// Scrolls only when the Cursor would otherwise leave the viewport.
fn viewport_start(current: usize, costs: &[u32], cursor: usize, list: u32) -> usize {
    let mut start = current.min(last_start(costs, list)).min(cursor);
    while start < cursor && cursor >= start + fitting(&costs[start..], list) {
        start += 1;
    }
    start
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{card, frame, panel};
    use manifold_vocab::{CardVisual, PanelValue, PanelVisual};

    #[test]
    fn entry_anchor_is_invariant_whatever_follows_it() {
        let mut with_panel = frame(3);
        with_panel.panel = Some(panel(4));
        for frame in [frame(0), frame(1), frame(20), with_panel] {
            let layout = layout(&frame, 0, true);
            assert_eq!(layout.entry, row(WIDTH, PADDING as i32, ENTRY_HEIGHT));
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
        let costs = [ROW_HEIGHT + ROW_GAP; 20];
        let down_past_tenth = viewport_start(0, &costs, 10, LIST_HEIGHT);
        assert_eq!(down_past_tenth, 1);
        assert_eq!(viewport_start(down_past_tenth, &costs, 9, LIST_HEIGHT), 1);
        assert_eq!(viewport_start(down_past_tenth, &costs, 1, LIST_HEIGHT), 1);
        assert_eq!(viewport_start(down_past_tenth, &costs, 0, LIST_HEIGHT), 0);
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
    fn card_values_never_change_geometry() {
        let mut plain = frame(3);
        plain.cards[1].spec.supporting = vec!["x".to_string()];
        let mut rich = plain.clone();
        rich.cards[0].spec.primary = "10\nand a very long tail ".repeat(40);
        rich.cards[1].spec.supporting = vec!["a much longer line ".repeat(40)];
        rich.cards[2].spec.markers = vec!["*".to_string()];
        assert_eq!(layout(&plain, 0, true), layout(&rich, 0, true));
    }

    #[test]
    fn declared_shape_sets_height_and_tall_cards_still_fit_the_surface() {
        let mut frame = frame(30);
        frame.cards[1].spec.supporting = vec!["where".to_string()];
        let mixed = layout(&frame, 0, true);
        assert_eq!(
            [mixed.cards[0].rect.height, mixed.cards[1].rect.height],
            [ROW_HEIGHT, TALL_ROW_HEIGHT]
        );

        for card in &mut frame.cards {
            card.spec.visual = Some(CardVisual {
                image: "a.png".into(),
                prominence: VisualProminence::Prominent,
            });
        }
        frame.panel = Some(panel(6));
        frame.cards[0].cursor = false;
        frame.cards[29].cursor = true;
        let tall = layout(&frame, 0, true);
        assert!(tall.cards.len() < MAX_VISIBLE_CARDS);
        assert_eq!(tall.first_card + tall.cards.len(), 30);
        let last = tall.cards.last().unwrap().rect;
        assert!(last.bottom() + PADDING as i32 <= SURFACE_HEIGHT as i32);
    }

    #[test]
    fn a_panel_picture_takes_its_room_before_it_arrives() {
        let mut waiting = frame(1);
        let mut with_visual = panel(2);
        with_visual.spec.visual = Some(PanelVisual {
            glyph: "m".to_string(),
            prominence: VisualProminence::Prominent,
            image: PanelValue {
                value: String::new(),
                binding: None,
            },
        });
        waiting.panel = Some(with_visual);
        let mut arrived = waiting.clone();
        if let Some(visual) = &mut arrived.panel.as_mut().unwrap().spec.visual {
            visual.image.value = "/cover".to_string();
        }
        let waiting = layout(&waiting, 0, true);
        assert_eq!(
            waiting.panel.unwrap().height,
            PANEL_VISUAL + 2 * PANEL_PADDING
        );
        assert_eq!(waiting, layout(&arrived, 0, true));
    }

    #[test]
    fn the_panel_is_as_far_from_the_list_as_from_the_entry() {
        let mut with_panel = frame(2);
        with_panel.panel = Some(panel(2));
        let laid = layout(&with_panel, 0, true);
        let panel = laid.panel.unwrap();
        assert_eq!(panel.y - laid.entry.bottom(), BLOCK_GAP as i32);
        assert_eq!(laid.cards[0].rect.y - panel.bottom(), BLOCK_GAP as i32);

        let mut headed = with_panel.clone();
        headed
            .section_headings
            .insert(card("0").key, "Queue".to_string());
        let headed = layout(&headed, 0, true);
        let heading = headed.cards[0].heading.unwrap();
        assert_eq!(heading.y - headed.panel.unwrap().bottom(), ROW_GAP as i32);

        with_panel.cards.clear();
        let alone = layout(&with_panel, 0, true);
        assert_eq!(
            alone.height as i32,
            alone.panel.unwrap().bottom() + PADDING as i32
        );
    }

    #[test]
    fn a_short_narrow_surface_still_holds_everything_it_shows() {
        let mut frame = frame(30);
        frame.placement.width = ATTACH_MIN_WIDTH as u32;
        frame.placement.height = ATTACH_MIN_HEIGHT as u32;
        frame.panel = Some(panel(3));
        frame.cards[0].cursor = false;
        frame.cards[29].cursor = true;
        let layout = layout(&frame, 0, true);
        assert!(!layout.cards.is_empty());
        assert_eq!(layout.first_card + layout.cards.len(), 30);
        let last = layout.cards.last().unwrap().rect;
        assert!(last.bottom() + PADDING as i32 <= ATTACH_MIN_HEIGHT);
        assert!(last.x + last.width as i32 <= ATTACH_MIN_WIDTH);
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
