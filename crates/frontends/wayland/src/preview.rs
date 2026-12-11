//! Thumbnails for cards that declare a Visual (§10.2). Decoding a photograph
//! takes many frames' worth of time, so it happens on its own thread and the
//! card shows an empty well until the picture arrives. The well's size comes
//! from the declaration, so arrival moves nothing (§10.5). A picture may be
//! declared before its file exists, as one still being fetched is: the well is
//! kept and the file is looked for again each time the card is painted.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
};

use calloop::channel::Sender;
use image::{ImageReader, Limits};

/// Larger files keep their glyph rather than being read for a thumbnail.
const MAX_BYTES: u64 = 40_000_000;
const MAX_PIXELS_PER_SIDE: u32 = 12_000;

/// Pixels in `wl_shm` order, premultiplied, no larger than the well.
pub(crate) struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    /// The picture's characteristic colour as red, green, blue; none for one
    /// without any. Worked out here, on the decoding thread, so painting only
    /// reads it.
    pub tint: Option<[u8; 3]>,
}

impl Thumbnail {
    pub(crate) fn new(width: u32, height: u32, bgra: Vec<u8>) -> Self {
        let tint = characteristic_colour(&bgra);
        Self {
            width,
            height,
            bgra,
            tint,
        }
    }
}

/// The colour a picture is remembered by: the average of its opaque pixels,
/// weighted toward the vivid ones, so a cover with a grey border and a red
/// figure is red. Brightened to a fixed strength, so a dark picture still
/// gives a visible wash. None where the picture is grey throughout.
fn characteristic_colour(bgra: &[u8]) -> Option<[u8; 3]> {
    let (mut sum, mut weights, mut vividness) = ([0_u64; 3], 0_u64, 0_u64);
    let (mut counted, mut light) = (0_u64, 0_u64);
    for pixel in bgra.as_chunks::<4>().0 {
        let alpha = u64::from(pixel[3]);
        if alpha < 128 {
            continue;
        }
        // Premultiplied back to plain colour.
        let [blue, green, red] = [0, 1, 2].map(|i| (u64::from(pixel[i]) * 255 / alpha).min(255));
        let spread = red.max(green).max(blue) - red.min(green).min(blue);
        // The small constant keeps a grey picture from weighing nothing.
        let weight = spread + 4;
        sum[0] += red * weight;
        sum[1] += green * weight;
        sum[2] += blue * weight;
        weights += weight;
        vividness += spread;
        light += (red + green + blue) / 3;
        counted += 1;
    }
    if counted == 0 {
        return None;
    }
    // On average barely off grey: no colour to wash with, but a grey picture
    // is still a picture, and a row with no wash would read as a plain one.
    // A neutral wash instead, lighter for a lighter picture and never so dim
    // that it vanishes.
    if vividness / counted < TINT_MIN_VIVIDNESS {
        let level = (GREY_FLOOR + (light / counted) as f32 * GREY_RANGE).round() as u8;
        return Some([level; 3]);
    }
    let mean = sum.map(|channel| (channel / weights) as f32);
    let strongest = mean[0].max(mean[1]).max(mean[2]).max(1.0);
    Some(mean.map(|channel| (channel * TINT_STRENGTH / strongest).round() as u8))
}

/// The least average spread between a picture's channels to have a tint.
const TINT_MIN_VIVIDNESS: u64 = 24;
/// A grey picture's neutral wash runs from this level up, by this much of
/// the picture's own lightness.
const GREY_FLOOR: f32 = 110.0;
const GREY_RANGE: f32 = 0.5;
/// The brightest channel of a tint.
const TINT_STRENGTH: f32 = 210.0;

/// The most a thumbnail may measure.
type Size = (u32, u32);

pub(crate) type Decoded = (PathBuf, Option<Thumbnail>);

#[derive(Default)]
pub(crate) struct Previews {
    /// `None` while decoding, and for good if it cannot be decoded.
    known: HashMap<PathBuf, Option<Thumbnail>>,
    requests: Option<mpsc::Sender<(PathBuf, Size)>>,
}

impl Previews {
    /// Starts the decoder, which answers on `decoded`.
    pub(crate) fn new(decoded: Sender<Decoded>) -> Self {
        let (requests, wanted) = mpsc::channel::<(PathBuf, Size)>();
        std::thread::spawn(move || {
            for (path, size) in wanted {
                let thumbnail = decode(&path, size);
                if decoded.send((path, thumbnail)).is_err() {
                    break;
                }
            }
        });
        Self {
            known: HashMap::new(),
            requests: Some(requests),
        }
    }

    /// Asks for a thumbnail once; only what is about to be painted asks. A
    /// file that is not there yet is not asked for and not remembered: it is
    /// still to come, and a card painted again finds it when it has landed. One
    /// that is there and cannot be read is remembered, so it is read once.
    pub(crate) fn request(&mut self, path: &Path, size: Size) {
        if let Some(requests) = &self.requests
            && !self.known.contains_key(path)
            && path.exists()
        {
            self.known.insert(path.to_path_buf(), None);
            let _ = requests.send((path.to_path_buf(), size));
        }
    }

    pub(crate) fn insert(&mut self, (path, thumbnail): Decoded) {
        self.known.insert(path, thumbnail);
    }

    pub(crate) fn get(&self, path: &Path) -> Option<&Thumbnail> {
        self.known.get(path)?.as_ref()
    }
}

fn decode(path: &Path, (width, height): Size) -> Option<Thumbnail> {
    // A pipe or device with an image's name would block or never end.
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return None;
    }
    if path.extension().is_some_and(|kind| kind == "svg") {
        return decode_svg(&fs::read(path).ok()?, (width, height));
    }
    let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_PIXELS_PER_SIDE);
    limits.max_image_height = Some(MAX_PIXELS_PER_SIDE);
    reader.limits(limits);
    let small = reader.decode().ok()?.thumbnail(width, height).into_rgba8();
    let (width, height) = small.dimensions();
    let bgra = small
        .pixels()
        .flat_map(|pixel| {
            let [red, green, blue, alpha] = pixel.0;
            let premultiply = |c: u8| (u16::from(c) * u16::from(alpha) / 255) as u8;
            [
                premultiply(blue),
                premultiply(green),
                premultiply(red),
                alpha,
            ]
        })
        .collect();
    Some(Thumbnail::new(width, height, bgra))
}

/// A drawing scaled to fit. A reference to another file is refused: the
/// default resolver would read whatever path the drawing named.
fn decode_svg(data: &[u8], (width, height): Size) -> Option<Thumbnail> {
    use resvg::{tiny_skia, usvg};

    let mut resolvers = usvg::Resolvers::default();
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
    let tree = usvg::Tree::from_data(data, &usvg::Options::default(), &resolvers).ok()?;
    let size = tree.size();
    let scale = (width as f32 / size.width()).min(height as f32 / size.height());
    let width = ((size.width() * scale).round() as u32).clamp(1, width);
    let height = ((size.height() * scale).round() as u32).clamp(1, height);
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut bgra = pixmap.take();
    // Already premultiplied; only the channel order differs.
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Thumbnail::new(width, height, bgra))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_that_is_not_there_yet_is_asked_for_when_it_is() {
        let dir =
            std::env::temp_dir().join(format!("manifold-preview-late-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (decoded, _arrivals) = calloop::channel::channel();
        let mut previews = Previews::new(decoded);
        let late = dir.join("late.png");

        // Painted before the file exists, over and over: nothing is
        // remembered, so nothing is lost.
        for _ in 0..3 {
            previews.request(&late, (64, 64));
        }
        assert!(!previews.known.contains_key(&late));

        image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]))
            .save(&late)
            .unwrap();
        previews.request(&late, (64, 64));
        assert!(
            previews.known.contains_key(&late),
            "asked for once it landed"
        );

        // A file that is there and cannot be read is remembered, so that it is
        // read once and not at every paint.
        let broken = dir.join("broken.png");
        fs::write(&broken, b"not a picture").unwrap();
        previews.request(&broken, (64, 64));
        assert!(previews.known.contains_key(&broken));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_picture_is_shrunk_into_the_well_and_anything_else_is_declined() {
        let dir = std::env::temp_dir().join(format!("manifold-preview-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let picture = dir.join("wide.png");
        image::RgbaImage::from_pixel(400, 100, image::Rgba([255, 0, 0, 255]))
            .save(&picture)
            .unwrap();
        let fake = dir.join("fake.png");
        fs::write(&fake, b"not a picture").unwrap();

        let size = (88, 56);
        let thumbnail = decode(&picture, size).expect("a png decodes");
        assert!(thumbnail.width <= size.0 && thumbnail.height <= size.1);
        assert_eq!(thumbnail.bgra[..4], [0, 0, 255, 255]);
        assert!(decode(&fake, size).is_none());
        assert!(decode(&dir, size).is_none());
        let drawing = dir.join("square.svg");
        fs::write(
            &drawing,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="#f00"/></svg>"##,
        )
        .unwrap();
        let drawn = decode(&drawing, (24, 24)).expect("an svg renders");
        assert_eq!((drawn.width, drawn.height), (24, 24));
        assert_eq!(drawn.bgra[..4], [0, 0, 255, 255]);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn solid(blue: u8, green: u8, red: u8, count: usize) -> Vec<u8> {
        [blue, green, red, 255].repeat(count)
    }

    #[test]
    fn a_picture_is_remembered_by_its_vivid_colour_and_grey_by_its_lightness() {
        let tint = characteristic_colour(&solid(0, 0, 200, 64)).expect("red has a tint");
        assert!(tint[0] > 150 && tint[1] < 30 && tint[2] < 30, "{tint:?}");
        // Grey is washed grey, neutral and lighter for a lighter picture, so
        // its row is still told from one with no picture.
        let dim = characteristic_colour(&solid(40, 40, 40, 64)).expect("grey has a wash");
        let bright = characteristic_colour(&solid(220, 220, 220, 64)).unwrap();
        assert!(dim[0] == dim[1] && dim[1] == dim[2], "{dim:?}");
        assert!(dim[0] >= GREY_FLOOR as u8, "{dim:?}");
        assert!(bright[0] > dim[0] + 40, "{bright:?} against {dim:?}");
        // A dark picture is brightened to the same strength.
        let dark = characteristic_colour(&solid(0, 0, 40, 64)).unwrap();
        assert_eq!(dark[0], TINT_STRENGTH as u8);
        // Mostly grey with a little blue is still blue, not grey.
        let mut mixed = solid(128, 128, 128, 56);
        mixed.extend(solid(255, 20, 20, 8));
        let tint = characteristic_colour(&mixed);
        assert!(tint.is_some_and(|tint| tint[2] > tint[0]));
        // Nothing opaque, nothing to go on.
        assert_eq!(characteristic_colour(&[0; 16]), None);
    }
}
