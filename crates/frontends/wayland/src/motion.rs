//! How a change on screen gets from the old frame to the new one. Only what is
//! painted moves: layout, input and the Entry's anchor (§9.3) take their new
//! values at once, so no key ever waits on an animation (§1.2).

use std::time::Instant;

use crate::{layout::Layout, theme::GLIDE};

/// Where the animated parts of a frame stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pose {
    /// The window's painted height.
    pub height: u32,
    /// The top of the Cursor's highlight; none without a Cursor on screen.
    pub highlight: Option<i32>,
}

impl Pose {
    pub(crate) fn of(layout: &Layout) -> Self {
        Self {
            height: layout.height,
            highlight: layout.cursor.map(|index| layout.cards[index].rect.y),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Glide {
    from: Pose,
    since: Instant,
}

impl Glide {
    pub(crate) fn new(from: Pose, since: Instant) -> Self {
        Self { from, since }
    }

    /// The pose on the way to `to`, and whether there is further to go.
    pub(crate) fn at(self, to: Pose, now: Instant) -> (Pose, bool) {
        let t = now.duration_since(self.since).as_secs_f32() / GLIDE.as_secs_f32();
        if t >= 1.0 {
            return (to, false);
        }
        // Ease out: most of the distance is covered in the first frames.
        let eased = 1.0 - (1.0 - t).powi(3);
        let between = |from: i32, to: i32| from + ((to - from) as f32 * eased).round() as i32;
        let pose = Pose {
            height: between(self.from.height as i32, to.height as i32) as u32,
            highlight: to
                .highlight
                .map(|to| between(self.from.highlight.unwrap_or(to), to)),
        };
        (pose, pose != to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_starts_where_it_was_and_ends_where_it_is_going() {
        let from = Pose {
            height: 100,
            highlight: Some(50),
        };
        let to = Pose {
            height: 300,
            highlight: Some(90),
        };
        let start = Instant::now();
        let glide = Glide::new(from, start);

        assert_eq!(glide.at(to, start), (from, true));
        let (middle, moving) = glide.at(to, start + GLIDE / 2);
        assert!(moving && middle.height > 200 && middle.height < 300);
        assert_eq!(glide.at(to, start + GLIDE), (to, false));
    }
}
