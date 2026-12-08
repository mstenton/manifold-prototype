//! Thumbnails for cards that declare a Visual (§10.2). Decoding a photograph
//! takes many frames' worth of time, so it happens on its own thread and the
//! card shows an empty well until the picture arrives. The well's size comes
//! from the declaration, so arrival moves nothing (§10.5).

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
};

use calloop::channel::Sender;
use image::{ImageReader, Limits};

use crate::theme::{THUMBNAIL_HEIGHT, THUMBNAIL_WIDTH};

/// Larger files keep their glyph rather than being read for a thumbnail.
const MAX_BYTES: u64 = 40_000_000;
const MAX_PIXELS_PER_SIDE: u32 = 12_000;

/// Pixels in `wl_shm` order, premultiplied, no larger than the well.
pub(crate) struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub(crate) type Decoded = (PathBuf, Option<Thumbnail>);

#[derive(Default)]
pub(crate) struct Previews {
    /// `None` while decoding, and for good if it cannot be decoded.
    known: HashMap<PathBuf, Option<Thumbnail>>,
    requests: Option<mpsc::Sender<PathBuf>>,
}

impl Previews {
    /// Starts the decoder, which answers on `decoded`.
    pub(crate) fn new(decoded: Sender<Decoded>) -> Self {
        let (requests, wanted) = mpsc::channel::<PathBuf>();
        std::thread::spawn(move || {
            for path in wanted {
                let thumbnail = decode(&path);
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

    /// Asks for a thumbnail once; only cards about to be painted ask.
    pub(crate) fn request(&mut self, path: &Path) {
        if let Some(requests) = &self.requests
            && !self.known.contains_key(path)
        {
            self.known.insert(path.to_path_buf(), None);
            let _ = requests.send(path.to_path_buf());
        }
    }

    pub(crate) fn insert(&mut self, (path, thumbnail): Decoded) {
        self.known.insert(path, thumbnail);
    }

    pub(crate) fn get(&self, path: &Path) -> Option<&Thumbnail> {
        self.known.get(path)?.as_ref()
    }
}

fn decode(path: &Path) -> Option<Thumbnail> {
    // A pipe or device with an image's name would block or never end.
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return None;
    }
    let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_PIXELS_PER_SIDE);
    limits.max_image_height = Some(MAX_PIXELS_PER_SIDE);
    reader.limits(limits);
    let small = reader
        .decode()
        .ok()?
        .thumbnail(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT)
        .into_rgba8();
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
    Some(Thumbnail {
        width,
        height,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let thumbnail = decode(&picture).expect("a png decodes");
        assert!(thumbnail.width <= THUMBNAIL_WIDTH && thumbnail.height <= THUMBNAIL_HEIGHT);
        assert_eq!(thumbnail.bgra[..4], [0, 0, 255, 255]);
        assert!(decode(&fake).is_none());
        assert!(decode(&dir).is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
