//! Geometry only. Every height is a theme constant chosen by what a card
//! declares, so layout needs no fonts and no value can move anything (§10.5).

use manifold_frontend::{PresentedCard, PresentedPanel};
use manifold_vocab::VisualProminence;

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
    /// One slot per hint, along the bottom.
    pub hints: Vec<Rect>,
}

impl Layout {
    /// Where the Entry sits on screen, given the surface's margin from the
    /// top (§9.3).
    pub(crate) fn anchor(&self, margin: i32) -> i32 {
        margin + self.entry.y
    }
}

/// A full-width row of the content column.
fn row(y: i32, height: u32, width: u32) -> Rect {
    Rect {
        x: PADDING as i32,
        y,
        width: width - 2 * PADDING,
        height,
    }
}

/// `follow` keeps the Cursor in view; without it the view stays where it was
/// scrolled to. `width` is the window's, which the output's size sets.
pub(crate) fn layout(frame: &Frame, current_start: usize, follow: bool, width: u32) -> Layout {
    layout_for(frame, current_start, follow, width, is_toasts())
}

/// [`layout`] for a surface that is or is not the toasts, which is a parameter
/// here so that both can be tried in one process.
pub(crate) fn layout_for(
    frame: &Frame,
    current_start: usize,
    follow: bool,
    width: u32,
    toasts: bool,
) -> Layout {
    let cursor = frame.cards.iter().position(|card| card.cursor).unwrap_or(0);
    let costs = costs(frame);
    let first_card = if follow {
        viewport_start(current_start, &costs, cursor)
    } else {
        current_start.min(last_start(&costs))
    };
    // Toasts have no Entry: nothing is typed into them.
    let entry = row(PADDING as i32, if toasts { 0 } else { ENTRY_HEIGHT }, width);
    let mut y = entry.bottom();

    let has_body = frame.panel.is_some() || !frame.notices.is_empty() || !frame.cards.is_empty();
    // A panel that is only its heading is a line of text, not a box.
    let quiet = frame.panel.as_ref().is_some_and(is_heading_only);
    // A heading's or notice's row already has air above its text, so it needs
    // less space before it for the gap to look like the one before a box.
    let starts_with_text = !frame.notices.is_empty()
        || quiet
        || frame
            .cards
            .get(first_card)
            .is_some_and(|card| frame.section_headings.contains_key(&card.key));
    let before_list = if starts_with_text { ROW_GAP } else { BLOCK_GAP } as i32;
    if has_body && !toasts {
        y += if frame.panel.is_some() && !quiet {
            BLOCK_GAP as i32
        } else {
            before_list
        };
    }

    // Sized from what is declared, never from the values (§10.5).
    let panel = frame.panel.as_ref().map(|panel| {
        let lines = 1 + field_grid(panel).1 as u32;
        let text = lines * LINE_HEIGHT as u32;
        let visual = if has_visual_well(panel) {
            PANEL_VISUAL
        } else {
            0
        };
        let rect = if is_heading_only(panel) {
            row(y, HEADING_HEIGHT, width)
        } else {
            row(y, text.max(visual) + 2 * PANEL_PADDING, width)
        };
        y = rect.bottom() + before_list;
        rect
    });

    let notices = frame
        .notices
        .iter()
        .map(|_| {
            let rect = row(y, HEADING_HEIGHT, width);
            y = rect.bottom() + ROW_GAP as i32;
            rect
        })
        .collect();

    let after_panel = y;
    let cards: Vec<_> = frame
        .cards
        .iter()
        .skip(first_card)
        .take(fitting(&costs[first_card..]))
        .map(|card| {
            let heading = frame.section_headings.contains_key(&card.key).then(|| {
                let rect = row(y, HEADING_HEIGHT, width);
                y = rect.bottom() + ROW_GAP as i32;
                rect
            });
            let rect = row(y, height(card), width);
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
    if !frame.hints.is_empty() && !toasts {
        y += BLOCK_GAP as i32;
        hints = (0..frame.hints.len() as u32)
            .map(|index| Rect {
                x: (PADDING + index * HINT_WIDTH) as i32,
                y,
                width: HINT_WIDTH,
                height: HINT_HEIGHT,
            })
            .collect();
        y += HINT_HEIGHT as i32;
    }

    let scrollbar = scrollbar(&cards, first_card, frame.cards.len(), width);
    let cursor = frame
        .cards
        .iter()
        .skip(first_card)
        .take(cards.len())
        .position(|card| card.cursor);
    Layout {
        // Nothing to show is no window at all, not an empty one.
        height: if toasts && cards.is_empty() {
            0
        } else {
            ((y + PADDING as i32) as u32).min(SURFACE_HEIGHT)
        },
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
fn scrollbar(visible: &[CardLayout], first: usize, total: usize, width: u32) -> Option<Rect> {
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

/// The most rows a panel's fields take. A panel is a glance, not a document
/// (§13: that is what Inspection is for), so past this they flow into a second
/// column, and past two full columns the rest are not shown.
pub(crate) const PANEL_MAX_ROWS: usize = 8;

/// How a panel's fields are set out: `(columns, rows)`. One column up to the
/// cap; beyond it two, balanced, so a long panel is wide and not tall. Sized
/// from the declaration alone, never from the values (§10.5).
pub(crate) fn field_grid(panel: &PresentedPanel) -> (usize, usize) {
    let shown = panel.spec.fields.len().min(2 * PANEL_MAX_ROWS);
    if shown <= PANEL_MAX_ROWS {
        (1, shown)
    } else {
        (2, shown.div_ceil(2))
    }
}

/// A panel that is its heading and nothing else: no fields and no picture
/// to set aside. It is drawn as a quiet line of text, since a filled box
/// round one line reads as a row that can be selected.
pub(crate) fn is_heading_only(panel: &PresentedPanel) -> bool {
    panel.spec.fields.is_empty() && !has_visual_well(panel)
}

/// Whether the panel sets a square aside for a picture.
pub(crate) fn has_visual_well(panel: &PresentedPanel) -> bool {
    panel
        .spec
        .visual
        .as_ref()
        .is_some_and(|visual| visual.prominence != VisualProminence::Accessory)
}

/// What a card's declaration makes of its row. Painting reads this too, so
/// the room reserved and the room used cannot disagree (§10.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub height: u32,
    /// How many supporting lines the row has room for.
    pub supporting: usize,
    /// The picture's well, where the card has a prominent or dominant visual.
    pub well: Option<(u32, u32)>,
}

pub(crate) fn card_shape(card: &PresentedCard) -> Shape {
    let declared = card.spec.supporting.len();
    // A picture leads a card; a graph does where there is no picture.
    let prominence = card
        .spec
        .visual
        .as_ref()
        .map(|visual| visual.prominence)
        .or_else(|| {
            card.spec
                .gauges
                .series
                .as_ref()
                .map(|series| series.prominence)
        });
    match prominence {
        Some(VisualProminence::Prominent) => Shape {
            height: VISUAL_ROW_HEIGHT,
            supporting: declared.min(1),
            well: Some((THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT)),
        },
        Some(VisualProminence::Dominant) => Shape {
            height: DOMINANT_ROW_HEIGHT,
            supporting: declared.min(3),
            well: Some((DOMINANT_WIDTH, DOMINANT_HEIGHT)),
        },
        Some(VisualProminence::Accessory) | None => {
            let lines = declared.min(SUPPORTING_LINES);
            Shape {
                height: match lines {
                    0 => ROW_HEIGHT,
                    // Each line past the first adds one line's height.
                    more => TALL_ROW_HEIGHT + (more as u32 - 1) * LINE_HEIGHT as u32,
                },
                supporting: lines,
                well: None,
            }
        }
    }
}

fn height(card: &PresentedCard) -> u32 {
    card_shape(card).height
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

/// Whether this surface is the toasts: cards and nothing else. Set once before
/// the first frame and only read after, like `LINES`.
static TOASTS: std::sync::OnceLock<()> = std::sync::OnceLock::new();

pub(crate) fn toasts_only() {
    let _ = TOASTS.set(());
}

pub(crate) fn is_toasts() -> bool {
    TOASTS.get().is_some()
}

/// How many cards the list shows at most, when the invocation asked for fewer
/// than the window holds (`Composition::lines`). Set once before the first
/// frame and only read after, so the pure functions that size the list need
/// not each carry it.
static LINES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

pub(crate) fn limit_lines(lines: usize) {
    let _ = LINES.set(clamped(lines));
}

/// At least one card, and never more than the window holds.
fn clamped(lines: usize) -> usize {
    lines.clamp(1, MAX_VISIBLE_CARDS)
}

fn visible_cards() -> usize {
    LINES.get().copied().unwrap_or(MAX_VISIBLE_CARDS)
}

/// How many cards from the start of `costs` the list holds.
fn fitting(costs: &[u32]) -> usize {
    fitting_within(costs, visible_cards())
}

fn fitting_within(costs: &[u32], most: usize) -> usize {
    let mut used = 0;
    costs
        .iter()
        .take(most)
        .take_while(|cost| {
            used += **cost;
            used <= LIST_HEIGHT + ROW_GAP
        })
        .count()
}

/// The furthest down the view can start.
pub(crate) fn last_start(costs: &[u32]) -> usize {
    (0..costs.len())
        .find(|start| start + fitting(&costs[*start..]) == costs.len())
        .unwrap_or(0)
}

/// `last_start` for the cards of `frame`.
pub(crate) fn scroll_limit(frame: &Frame) -> usize {
    last_start(&costs(frame))
}

/// Scrolls only when the Cursor would otherwise leave the viewport.
fn viewport_start(current: usize, costs: &[u32], cursor: usize) -> usize {
    let mut start = current.min(last_start(costs)).min(cursor);
    while start < cursor && cursor >= start + fitting(&costs[start..]) {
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
            let layout = layout(&frame, 0, true, DEFAULT_WIDTH);
            assert_eq!(
                layout.entry,
                row(PADDING as i32, ENTRY_HEIGHT, DEFAULT_WIDTH)
            );
            assert_eq!(layout.anchor(Metrics::DEFAULT.margin()), DEFAULT_ENTRY_Y);
        }
    }

    #[test]
    fn rows_and_the_scrollbar_follow_the_width_they_are_given() {
        let frame = frame(12);
        for width in [640, DEFAULT_WIDTH, 1100] {
            let layout = layout(&frame, 0, true, width);
            assert_eq!(layout.entry.width, width - 2 * PADDING);
            assert!(
                layout
                    .cards
                    .iter()
                    .all(|card| card.rect.width == width - 2 * PADDING)
            );
            let bar = layout.scrollbar.expect("twelve cards overflow ten");
            assert!(bar.x + bar.width as i32 <= width as i32);
        }
    }

    #[test]
    fn toasts_are_cards_alone_and_nothing_is_no_window() {
        let none = layout_for(&frame(0), 0, true, TOAST_WIDTH, true);
        assert_eq!(none.height, 0, "no toasts, no window");

        let mut three = frame(3);
        three.hints = vec![manifold_vocab::PresentedHint {
            key: manifold_vocab::Key::char('a'),
            label: "x".into(),
            glyph: String::new(),
            unavailable: None,
        }];
        let shown = layout_for(&three, 0, true, TOAST_WIDTH, true);
        assert_eq!(shown.entry.height, 0, "no Entry");
        assert!(shown.hints.is_empty(), "no hints");
        assert_eq!(shown.cards.len(), 3);
        assert_eq!(
            shown.cards[0].rect.y, PADDING as i32,
            "the first card is at the top"
        );

        // The launcher's own layout of the same frame is unchanged.
        let launcher = layout_for(&three, 0, true, DEFAULT_WIDTH, false);
        assert_eq!(launcher.entry.height, ENTRY_HEIGHT);
        assert!(shown.height < launcher.height);
    }

    #[test]
    fn an_empty_view_is_the_entry_and_its_padding_alone() {
        let layout = layout(&frame(0), 0, true, DEFAULT_WIDTH);
        assert_eq!(layout.height, ENTRY_HEIGHT + 2 * PADDING);
    }

    #[test]
    fn context_panel_pushes_cards_away_from_the_entry() {
        let absent = frame(1);
        let mut present = frame(1);
        present.panel = Some(panel(3));
        let (absent, present) = (
            layout(&absent, 0, true, DEFAULT_WIDTH),
            layout(&present, 0, true, DEFAULT_WIDTH),
        );
        assert_eq!(absent.entry, present.entry);
        assert!(present.cards[0].rect.y > absent.cards[0].rect.y);
    }

    #[test]
    fn at_most_ten_cards_are_painted_and_the_rest_show_as_a_scrollbar() {
        assert_eq!(layout(&frame(10), 0, true, DEFAULT_WIDTH).scrollbar, None);
        let layout = layout(&frame(12), 0, true, DEFAULT_WIDTH);
        assert_eq!(layout.cards.len(), MAX_VISIBLE_CARDS);
        assert!(layout.scrollbar.is_some());
    }

    #[test]
    fn asking_for_fewer_lines_shows_fewer_and_never_more_than_the_window_holds() {
        let costs = [20; 12];
        assert_eq!(fitting_within(&costs, clamped(3)), 3);
        assert_eq!(fitting_within(&costs, clamped(0)), 1);
        assert_eq!(fitting_within(&costs, clamped(500)), MAX_VISIBLE_CARDS);
    }

    #[test]
    fn scrollbar_reaches_the_end_of_its_track_with_the_last_card() {
        let mut frame = frame(50);
        frame.cards[0].cursor = false;
        frame.cards[49].cursor = true;
        let layout = layout(&frame, 0, true, DEFAULT_WIDTH);
        let thumb = layout.scrollbar.expect("more cards than rows");
        assert_eq!(thumb.bottom(), layout.cards[9].rect.bottom());
    }

    #[test]
    fn a_scrolled_view_may_leave_the_cursor_behind() {
        let scrolled = layout(&frame(30), 5, false, DEFAULT_WIDTH);
        assert_eq!((scrolled.first_card, scrolled.cursor), (5, None));
        assert_eq!(layout(&frame(30), 99, false, DEFAULT_WIDTH).first_card, 20);
    }

    #[test]
    fn viewport_scrolls_only_when_cursor_crosses_an_edge() {
        let costs = [ROW_HEIGHT + ROW_GAP; 20];
        let down_past_tenth = viewport_start(0, &costs, 10);
        assert_eq!(down_past_tenth, 1);
        assert_eq!(viewport_start(down_past_tenth, &costs, 9), 1);
        assert_eq!(viewport_start(down_past_tenth, &costs, 1), 1);
        assert_eq!(viewport_start(down_past_tenth, &costs, 0), 0);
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
        let layout = layout(&frame, 0, true, DEFAULT_WIDTH);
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
        assert_eq!(
            layout(&plain, 0, true, DEFAULT_WIDTH),
            layout(&rich, 0, true, DEFAULT_WIDTH)
        );
    }

    #[test]
    fn declared_shape_sets_height_and_tall_cards_still_fit_the_surface() {
        let mut frame = frame(30);
        frame.cards[1].spec.supporting = vec!["where".to_string()];
        let mixed = layout(&frame, 0, true, DEFAULT_WIDTH);
        assert_eq!(
            [mixed.cards[0].rect.height, mixed.cards[1].rect.height],
            [ROW_HEIGHT, TALL_ROW_HEIGHT]
        );
        frame.cards[2].spec.supporting = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let two = layout(&frame, 0, true, DEFAULT_WIDTH);
        // A third line is not shown, and does not make the row taller.
        assert_eq!(
            two.cards[2].rect.height,
            TALL_ROW_HEIGHT + LINE_HEIGHT as u32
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
        let tall = layout(&frame, 0, true, DEFAULT_WIDTH);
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
        let waiting = layout(&waiting, 0, true, DEFAULT_WIDTH);
        assert_eq!(
            waiting.panel.unwrap().height,
            PANEL_VISUAL + 2 * PANEL_PADDING
        );
        assert_eq!(waiting, layout(&arrived, 0, true, DEFAULT_WIDTH));
    }

    #[test]
    fn the_panel_is_as_far_from_the_list_as_from_the_entry() {
        let mut with_panel = frame(2);
        with_panel.panel = Some(panel(2));
        let laid = layout(&with_panel, 0, true, DEFAULT_WIDTH);
        let panel = laid.panel.unwrap();
        assert_eq!(panel.y - laid.entry.bottom(), BLOCK_GAP as i32);
        assert_eq!(laid.cards[0].rect.y - panel.bottom(), BLOCK_GAP as i32);

        let mut headed = with_panel.clone();
        headed
            .section_headings
            .insert(card("0").key, "Queue".to_string());
        let headed = layout(&headed, 0, true, DEFAULT_WIDTH);
        let heading = headed.cards[0].heading.unwrap();
        assert_eq!(heading.y - headed.panel.unwrap().bottom(), ROW_GAP as i32);

        with_panel.cards.clear();
        let alone = layout(&with_panel, 0, true, DEFAULT_WIDTH);
        assert_eq!(
            alone.height as i32,
            alone.panel.unwrap().bottom() + PADDING as i32
        );
    }

    #[test]
    fn heading_reserves_a_row_before_its_first_card() {
        let mut frame = frame(1);
        frame
            .section_headings
            .insert(card("0").key, "Queue".to_string());
        let layout = layout(&frame, 0, true, DEFAULT_WIDTH);
        let heading = layout.cards[0].heading.expect("heading row is laid out");
        assert!(heading.bottom() <= layout.cards[0].rect.y);
    }

    #[test]
    fn a_dominant_visual_takes_a_taller_row_with_room_for_more_lines() {
        let mut card = card("a");
        card.spec.supporting = vec!["1".into(), "2".into(), "3".into(), "4".into()];
        card.spec.visual = Some(CardVisual {
            image: "a.png".into(),
            prominence: VisualProminence::Dominant,
        });
        let shape = card_shape(&card);
        assert_eq!(shape.height, DOMINANT_ROW_HEIGHT);
        assert_eq!(shape.supporting, 3);
        assert_eq!(shape.well, Some((DOMINANT_WIDTH, DOMINANT_HEIGHT)));
        // Every line it shows fits inside the row.
        assert!((1 + shape.supporting) as u32 * LINE_HEIGHT as u32 <= shape.height);
    }

    #[test]
    fn a_graph_gets_a_well_where_there_is_no_picture_and_a_picture_wins_where_there_is() {
        use manifold_vocab::{Gauges, Series};
        let series = |prominence| Series {
            samples: vec![1, 2, 3],
            prominence,
            text: 0,
        };
        let mut card = card("cpu");
        card.spec.markers = vec!["1%".into()];
        card.spec.gauges = Gauges {
            series: Some(series(VisualProminence::Prominent)),
            ..Gauges::default()
        };
        let shape = card_shape(&card);
        assert_eq!(shape.height, VISUAL_ROW_HEIGHT);
        assert_eq!(shape.well, Some((THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT)));
        // Its samples never set the shape (§10.5).
        card.spec.gauges.series.as_mut().unwrap().samples.clear();
        assert_eq!(card_shape(&card), shape);
        // A small graph is trailing decoration, not a well.
        card.spec.gauges.series = Some(series(VisualProminence::Accessory));
        assert_eq!(card_shape(&card).well, None);
        assert_eq!(card_shape(&card).height, ROW_HEIGHT);
        // A dominant picture leads over a prominent graph.
        card.spec.gauges.series = Some(series(VisualProminence::Prominent));
        card.spec.visual = Some(CardVisual {
            image: "a.png".into(),
            prominence: VisualProminence::Dominant,
        });
        assert_eq!(card_shape(&card).height, DOMINANT_ROW_HEIGHT);
    }

    #[test]
    fn a_panel_that_is_only_its_heading_is_a_line_not_a_box() {
        let mut heading = frame(2);
        heading.panel = Some(panel(0));
        let laid = layout(&heading, 0, true, DEFAULT_WIDTH);
        let line = laid.panel.unwrap();
        // The height and gaps of any other line of text.
        assert_eq!(line.height, HEADING_HEIGHT);
        assert_eq!(line.y - laid.entry.bottom(), ROW_GAP as i32);
        assert_eq!(laid.cards[0].rect.y - line.bottom(), ROW_GAP as i32);

        // One field makes it a box again, with a box's room.
        let mut boxed = frame(2);
        boxed.panel = Some(panel(1));
        let laid = layout(&boxed, 0, true, DEFAULT_WIDTH);
        let rect = laid.panel.unwrap();
        assert!(rect.height > HEADING_HEIGHT);
        assert_eq!(rect.y - laid.entry.bottom(), BLOCK_GAP as i32);
    }

    #[test]
    fn a_heading_only_panel_still_fits_the_surface() {
        let mut heading = frame(40);
        heading.panel = Some(panel(0));
        let laid = layout(&heading, 0, true, DEFAULT_WIDTH);
        assert!(laid.height <= SURFACE_HEIGHT);
    }

    #[test]
    fn fields_flow_into_two_columns_past_the_cap_and_are_cut_after_two() {
        assert_eq!(field_grid(&panel(0)), (1, 0));
        assert_eq!(field_grid(&panel(PANEL_MAX_ROWS)), (1, PANEL_MAX_ROWS));
        assert_eq!(field_grid(&panel(PANEL_MAX_ROWS + 1)), (2, 5));
        assert_eq!(field_grid(&panel(100)), (2, PANEL_MAX_ROWS));
    }

    #[test]
    fn a_long_panel_is_no_taller_than_the_cap() {
        let height = |fields| {
            let mut frame = frame(0);
            frame.panel = Some(panel(fields));
            layout(&frame, 0, true, DEFAULT_WIDTH).panel.unwrap().height
        };
        assert_eq!(height(100), height(2 * PANEL_MAX_ROWS));
        assert!(height(PANEL_MAX_ROWS + 1) < height(PANEL_MAX_ROWS));
    }
}
