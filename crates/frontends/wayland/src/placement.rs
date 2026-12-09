//! Where the surface goes and how large it is: centred on the output, or laid
//! over the window the session is attached to (§8.3).

use manifold_vocab::Attachment;

use crate::theme::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    /// From the output's left edge; none centres the surface.
    pub left: Option<i32>,
    /// From the output's top edge to the surface's.
    pub top: i32,
    pub width: u32,
    /// The surface's, and so the most the window can grow to.
    pub height: u32,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            left: None,
            top: SURFACE_MARGIN,
            width: WIDTH,
            height: SURFACE_HEIGHT,
        }
    }
}

impl Placement {
    /// Hung from the top of the window and as wide as it, within limits that
    /// keep a row readable. A window smaller than those limits is overlapped
    /// rather than obeyed, and the surface never leaves the output.
    pub(crate) fn over(attachment: &Attachment) -> Self {
        let area = attachment.area;
        let (output_width, output_height) = attachment.output;
        let inset = ATTACH_INSET;
        let width = (area.width - 2 * inset)
            .clamp(ATTACH_MIN_WIDTH, ATTACH_MAX_WIDTH)
            .min(output_width);
        let height = (area.height - 2 * inset)
            .clamp(ATTACH_MIN_HEIGHT, SURFACE_HEIGHT as i32)
            .min(output_height);
        let left = area.x + (area.width - width) / 2;
        Self {
            left: Some(left.clamp(0, output_width - width)),
            top: (area.y + inset).clamp(0, output_height - height),
            width: width as u32,
            height: height as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manifold_vocab::Area;

    fn over(x: i32, y: i32, width: i32, height: i32) -> Placement {
        Placement::over(&Attachment {
            window: String::new(),
            application: String::new(),
            area: Area {
                x,
                y,
                width,
                height,
            },
            output: (2560, 1440),
        })
    }

    #[test]
    fn it_takes_the_windows_width_and_hangs_from_its_top() {
        let placed = over(22, 22, 1251, 1396);
        assert_eq!(placed.width, 1251 - 2 * ATTACH_INSET as u32);
        assert_eq!(placed.left, Some(22 + ATTACH_INSET));
        assert_eq!(placed.top, 22 + ATTACH_INSET);
        assert_eq!(placed.height, SURFACE_HEIGHT);
    }

    #[test]
    fn a_very_wide_window_is_centred_on_rather_than_filled() {
        let placed = over(0, 0, 2560, 1440);
        assert_eq!(placed.width, ATTACH_MAX_WIDTH as u32);
        assert_eq!(placed.left, Some((2560 - ATTACH_MAX_WIDTH) / 2));
    }

    #[test]
    fn a_small_window_at_the_corner_leaves_the_surface_on_the_output() {
        let placed = over(2360, 1340, 200, 100);
        assert_eq!(placed.width, ATTACH_MIN_WIDTH as u32);
        assert_eq!(placed.left, Some(2560 - ATTACH_MIN_WIDTH));
        assert_eq!(placed.top, 1440 - ATTACH_MIN_HEIGHT);
    }
}
