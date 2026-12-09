//! What the mouse means. Pointing and clicking become the same Intents keys
//! send; scrolling stays here, since it changes what is visible and not where
//! the Cursor is (§1.1).

use manifold_core::{Intent, Key};
use manifold_vocab::CardKey;
use smithay_client_toolkit::seat::pointer::{AxisScroll, BTN_BACK, BTN_LEFT, BTN_RIGHT, BTN_SIDE};

use crate::{
    layout::Layout,
    theme::{ROW_GAP, ROW_HEIGHT},
};

/// Two presses on one card within this many milliseconds activate it.
const DOUBLE_CLICK_MS: u32 = 400;
/// Cards passed by one notch of a wheel.
const CARDS_PER_NOTCH: f64 = 2.0;

/// A press, as Intents: point at `card` if there is one, then do `then`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Click {
    pub card: Option<CardKey>,
    pub then: Option<Intent>,
}

#[derive(Default)]
pub(crate) struct Mouse {
    /// Where the pointer is over the window, once it has moved there. A window
    /// opening under a resting pointer shows no hover.
    pub position: Option<(f64, f64)>,
    last_press: Option<(CardKey, u32)>,
    /// Scrolling not yet amounting to a whole card.
    scrolled: f64,
}

impl Mouse {
    /// Left points, twice activates, and with Control marks. Right shows the
    /// card's actions, or off any card goes back, as the side button does.
    pub(crate) fn press(
        &mut self,
        button: u32,
        card: Option<CardKey>,
        control: bool,
        time: u32,
    ) -> Option<Click> {
        let previous = self.last_press.take();
        let back = Click {
            card: None,
            then: Some(Intent::Back),
        };
        let then = match (button, &card) {
            (BTN_SIDE | BTN_BACK, _) | (BTN_RIGHT, None) => return Some(back),
            (BTN_RIGHT, Some(_)) => Some(Intent::ShowActions),
            (BTN_LEFT, Some(_)) if control => Some(Intent::ToggleSelection),
            (BTN_LEFT, Some(key)) => {
                let twice = previous.is_some_and(|(last, at)| {
                    last == *key && time.wrapping_sub(at) <= DOUBLE_CLICK_MS
                });
                if !twice {
                    self.last_press = Some((key.clone(), time));
                }
                twice.then_some(Intent::Activate)
            }
            _ => return None,
        };
        Some(Click { card, then })
    }

    /// Whole cards to move the view by, downwards positive. A wheel reports
    /// notches; a touchpad or button-drag reports distance.
    pub(crate) fn scroll(&mut self, axis: AxisScroll) -> isize {
        let notches = if axis.value120 != 0 {
            f64::from(axis.value120) / 120.0
        } else {
            f64::from(axis.discrete)
        };
        self.scrolled += if notches != 0.0 {
            notches * CARDS_PER_NOTCH
        } else {
            axis.absolute / f64::from(ROW_HEIGHT + ROW_GAP)
        };
        let whole = self.scrolled.trunc();
        self.scrolled -= whole;
        whole as isize
    }
}

/// Which of the layout's hints is at `position`.
pub(crate) fn hint_at(layout: &Layout, (x, y): (f64, f64)) -> Option<usize> {
    let (x, y) = (x.floor() as i32, y.floor() as i32);
    layout.hints.iter().position(|rect| {
        x >= rect.x && x < rect.x + rect.width as i32 && y >= rect.y && y < rect.bottom()
    })
}

/// A hint is a button for its key.
pub(crate) fn press_hint(button: u32, key: Key) -> Option<Click> {
    (button == BTN_LEFT).then_some(Click {
        card: None,
        then: Some(Intent::Shortcut(key)),
    })
}

/// Which of the layout's cards is at `position`.
pub(crate) fn card_at(layout: &Layout, (x, y): (f64, f64)) -> Option<usize> {
    let (x, y) = (x.floor() as i32, y.floor() as i32);
    layout.cards.iter().position(|card| {
        let rect = card.rect;
        x >= rect.x && x < rect.x + rect.width as i32 && y >= rect.y && y < rect.bottom()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fixtures::frame, layout::layout, theme::DEFAULT_WIDTH};
    use manifold_vocab::ItemId;

    fn key(name: &str) -> Option<CardKey> {
        Some(CardKey::Item(ItemId::from_str(name)))
    }

    #[test]
    fn a_second_prompt_press_on_the_same_card_activates() {
        let mut mouse = Mouse::default();
        let mut left = |card, time| {
            mouse
                .press(BTN_LEFT, key(card), false, time)
                .expect("a left press on a card means something")
                .then
        };
        assert_eq!(left("a", 0), None);
        assert_eq!(left("b", 100), None);
        assert_eq!(left("b", 200), Some(Intent::Activate));
        // A third press starts over rather than activating again.
        assert_eq!(left("b", 300), None);
        assert_eq!(left("b", 900), None);
    }

    #[test]
    fn right_shows_actions_on_a_card_and_goes_back_elsewhere() {
        let mut mouse = Mouse::default();
        let on = mouse.press(BTN_RIGHT, key("a"), false, 0);
        assert_eq!(on.and_then(|click| click.then), Some(Intent::ShowActions));
        let off = mouse.press(BTN_RIGHT, None, false, 0);
        assert_eq!(off.and_then(|click| click.then), Some(Intent::Back));
        assert_eq!(mouse.press(BTN_LEFT, None, false, 0), None);
    }

    #[test]
    fn small_scrolls_add_up_to_a_card() {
        let mut mouse = Mouse::default();
        let third = AxisScroll {
            absolute: f64::from(ROW_HEIGHT + ROW_GAP) / 3.0 + 0.1,
            ..AxisScroll::default()
        };
        assert_eq!([third; 3].map(|axis| mouse.scroll(axis)), [0, 0, 1]);
        let notch_up = AxisScroll {
            value120: -120,
            absolute: -15.0,
            ..AxisScroll::default()
        };
        assert_eq!(Mouse::default().scroll(notch_up), -2);
    }

    #[test]
    fn a_position_finds_the_card_under_it_and_nothing_between() {
        let layout = layout(&frame(3), 0, true, DEFAULT_WIDTH);
        let second = layout.cards[1].rect;
        let middle = (f64::from(second.x + 5), f64::from(second.y + 5));
        assert_eq!(card_at(&layout, middle), Some(1));
        let entry = (f64::from(layout.entry.x + 5), f64::from(layout.entry.y + 5));
        assert_eq!(card_at(&layout, entry), None);
    }
}
