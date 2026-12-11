//! How a change on screen gets from the old frame to the new one. Only what is
//! painted moves: layout, input and the Entry's anchor (§9.3) take their new
//! values at once, so no key ever waits on an animation (§1.2).

use std::time::{Duration, Instant};

use crate::{
    layout::Layout,
    theme::{BLINK, BREATH, BREATH_FLOOR, BREATH_STEP, CARET_FADE, GLIDE},
};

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

/// How far a fade that starts at `from` and ends at full strength has got,
/// `elapsed` into `over`, and whether it has further to go. Eased out, like
/// the glide: most of the change comes first.
pub(crate) fn rise(from: u8, over: Duration, elapsed: Duration) -> (u8, bool) {
    let t = elapsed.as_secs_f32() / over.as_secs_f32();
    if t >= 1.0 {
        return (255, false);
    }
    let eased = 1.0 - (1.0 - t.max(0.0)).powi(3);
    let from = f32::from(from);
    ((from + (255.0 - from) * eased).round() as u8, true)
}

/// Which half-period of the blink `now` is in: even ones are shown.
pub(crate) fn blink_phase(since: Instant, now: Instant) -> u128 {
    now.duration_since(since).as_millis() / BLINK.as_millis()
}

pub(crate) fn next_blink(since: Instant, now: Instant) -> Instant {
    since + BLINK * (blink_phase(since, now) as u32 + 1)
}

/// Which step of its breathing the pending note is in. It changes only every
/// `BREATH_STEP`, which is the only time it needs drawing again.
pub(crate) fn breath_step(since: Instant, now: Instant) -> u128 {
    now.duration_since(since).as_millis() / BREATH_STEP.as_millis()
}

pub(crate) fn next_breath(since: Instant, now: Instant) -> Instant {
    since + BREATH_STEP * (breath_step(since, now) as u32 + 1)
}

/// How strongly the pending note shows: whole when it appears, dimming to
/// `BREATH_FLOOR` and back, smoothly. It never goes out, so the words stay
/// readable at every step (§10.4); the dimming only says that it is alive.
pub(crate) fn breath(since: Instant, now: Instant) -> u8 {
    let step = breath_step(since, now) * BREATH_STEP.as_millis();
    let phase = (step % BREATH.as_millis()) as f32 / BREATH.as_millis() as f32;
    // 1 at the start, 0 at the middle, 1 again at the end.
    let distance = (2.0 * phase - 1.0).abs();
    let smooth = distance * distance * (3.0 - 2.0 * distance);
    let floor = f32::from(BREATH_FLOOR);
    (floor + (255.0 - floor) * smooth).round() as u8
}

/// The text cursor's strength, and whether it is still changing. It is solid
/// from a key press until its first hidden phase, and each change after that
/// is a short fade rather than a cut.
pub(crate) fn caret(since: Instant, now: Instant) -> (u8, bool) {
    let phase = blink_phase(since, now);
    if phase == 0 {
        return (255, false);
    }
    let into = now.duration_since(since) - BLINK * phase as u32;
    let (rising, moving) = rise(0, CARET_FADE, into);
    if phase.is_multiple_of(2) {
        (rising, moving)
    } else {
        (255 - rising, moving)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_fade_runs_from_where_it_starts_to_everything_and_then_stops() {
        assert_eq!(rise(0, MS(100), MS(0)), (0, true));
        assert_eq!(rise(100, MS(100), MS(0)), (100, true));
        let (halfway, moving) = rise(0, MS(100), MS(50));
        assert!(moving && halfway > 128, "eased out: {halfway}");
        assert_eq!(rise(0, MS(100), MS(100)), (255, false));
        assert_eq!(rise(0, MS(100), MS(5000)), (255, false));
    }

    #[test]
    fn the_caret_is_solid_after_a_key_then_fades_out_and_back() {
        let key = Instant::now();
        let at = |ms: u64| caret(key, key + MS(ms));
        assert_eq!(at(0), (255, false));
        assert_eq!(at(BLINK.as_millis() as u64 - 1), (255, false));
        // Just into the hidden phase it is on its way out...
        let (leaving, moving) = at(BLINK.as_millis() as u64 + 20);
        assert!(moving && leaving < 255 && leaving > 0);
        // ...and then gone, until the next phase fades it back.
        assert_eq!(at(BLINK.as_millis() as u64 + 400), (0, false));
        let (returning, moving) = at(2 * BLINK.as_millis() as u64 + 20);
        assert!(moving && returning > 0 && returning < 255);
        assert_eq!(at(2 * BLINK.as_millis() as u64 + 400), (255, false));
    }

    #[test]
    fn the_next_blink_is_the_end_of_the_current_phase() {
        let key = Instant::now();
        assert_eq!(next_blink(key, key + MS(10)), key + BLINK);
        assert_eq!(next_blink(key, key + BLINK + MS(10)), key + BLINK * 2);
    }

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

    #[test]
    fn the_pending_note_starts_whole_dims_to_its_floor_and_comes_back() {
        let start = Instant::now();
        let at = |ms| breath(start, start + MS(ms));
        assert_eq!(at(0), 255, "readable the moment it appears");
        assert_eq!(at(800), BREATH_FLOOR, "darkest halfway through");
        assert_eq!(at(1600), 255, "and whole again after one breath");
        assert_eq!(at(1600 + 800), BREATH_FLOOR, "and it goes on");
        // Never out: the words stay readable at every step (§10.4).
        assert!((0..4000).step_by(100).all(|ms| at(ms) >= BREATH_FLOOR));
        // Smooth: no step is a jump.
        let steps: Vec<_> = (0..=1600).step_by(100).map(at).collect();
        assert!(
            steps.windows(2).all(|pair| pair[0].abs_diff(pair[1]) < 80),
            "{steps:?}"
        );
    }

    #[test]
    fn the_pending_note_is_drawn_again_only_when_it_has_moved_a_step() {
        let start = Instant::now();
        assert_eq!(breath_step(start, start + MS(99)), 0);
        assert_eq!(breath_step(start, start + MS(100)), 1);
        assert_eq!(next_breath(start, start + MS(150)), start + MS(200));
    }
}
