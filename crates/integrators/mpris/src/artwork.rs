//! Materialize only bounded local covers. Never hand a bus-provided path or
//! URL to a frontend. Remote URLs cause no network requests.
use super::*;
use image::{ImageFormat, ImageReader, Limits};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

#[derive(Default)]
struct Cache {
    pending: BTreeSet<u64>,
    ready: std::collections::VecDeque<(u64, Option<PathBuf>)>,
}
static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();

type Rasters = std::collections::VecDeque<(PathBuf, Vec<u8>)>;
static RASTERS: OnceLock<Mutex<Rasters>> = OnceLock::new();

/// Only a thumbnail already decoded by the local artwork worker is eligible.
pub fn surface_raster(path: &Path) -> Option<Vec<u8>> {
    RASTERS
        .get()?
        .lock()
        .ok()?
        .iter()
        .rev()
        .find(|(p, _)| p == path)
        .map(|(_, bytes)| bytes.clone())
}

fn local(url: &str) -> Option<PathBuf> {
    let raw = url.strip_prefix("file://")?;
    if !raw.starts_with('/') || raw.contains(['?', '#']) {
        return None;
    }
    let path = percent_encoding::percent_decode_str(raw)
        .decode_utf8()
        .ok()?;
    Some(PathBuf::from(path.as_ref()))
}
fn thumbnail(path: &Path, dir: &Path, id: u64) -> Option<PathBuf> {
    use rustix::fs::{Mode, OFlags, open};
    const MAX: u64 = 4 * 1024 * 1024;
    let file = fs::File::from(
        open(
            path,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .ok()?,
    );
    let info = file.metadata().ok()?;
    if !info.is_file() || info.len() > MAX {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX {
        return None;
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let cover = reader.decode().ok()?.thumbnail(256, 256).to_rgba8();
    fs::create_dir_all(dir).ok()?;
    let dest = dir.join(format!("{id:016x}.png"));
    let partial = dir.join(format!("{id:016x}.{}.tmp", std::process::id()));
    let mut f = fs::File::create_new(&partial).ok()?;
    let saved =
        cover.write_to(&mut f, ImageFormat::Png).is_ok() && fs::rename(&partial, &dest).is_ok();
    if !saved {
        let _ = fs::remove_file(partial);
    }
    if saved {
        let pixels = image::DynamicImage::from(cover)
            .resize_to_fill(64, 64, image::imageops::FilterType::Triangle)
            .into_rgba8()
            .into_raw();
        let mut rasters = RASTERS.get_or_init(Default::default).lock().unwrap();
        if rasters.len() >= 64 {
            rasters.pop_front();
        }
        rasters.push_back((dest.clone(), pixels));
    }
    saved.then_some(dest)
}
pub(super) fn lookup(p: &Player, subscriber: &Arc<Subscriber>) -> Option<PathBuf> {
    let path = local(&p.art_url)?;
    let mut hash = DefaultHasher::new();
    (&p.owner, &p.title, &p.album, &p.artist, &path).hash(&mut hash);
    let key = hash.finish();
    let cache = CACHE.get_or_init(Default::default);
    let mut state = cache.lock().unwrap();
    if let Some((_, result)) = state.ready.iter().find(|(id, _)| *id == key) {
        return result.clone();
    }
    if subscriber.leases.lock().unwrap().is_empty()
        || state.pending.len() >= 8
        || !state.pending.insert(key)
    {
        return None;
    }
    drop(state);
    std::thread::spawn(move || {
        let result = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .and_then(|r| thumbnail(&path, &r.join("manifold/player-covers"), key));
        let mut state = cache.lock().unwrap();
        state.pending.remove(&key);
        state.ready.push_back((key, result));
        let old = if state.ready.len() > 64 {
            state.ready.pop_front()
        } else {
            None
        };
        drop(state);
        if let Some((_, Some(path))) = old {
            let _ = fs::remove_file(path);
        }
        let subscribers = SUBSCRIBERS
            .lock()
            .unwrap()
            .iter()
            .filter_map(|s| s.upgrade())
            .collect::<Vec<_>>();
        for s in subscribers {
            s.notify();
        }
    });
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_local_raster_images_become_covers() {
        assert!(local("https://example.invalid/cover").is_none());
        assert!(local("file://host/cover").is_none());
        assert_eq!(local("file:///tmp/a%20b"), Some("/tmp/a b".into()));
        let root = std::env::temp_dir().join(format!("mf-cover-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let src = root.join("art.png");
        fs::write(&src, b"<svg/>").unwrap();
        assert!(thumbnail(&src, &root, 1).is_none());
        image::RgbaImage::new(512, 128).save(&src).unwrap();
        let result = thumbnail(&src, &root, 1).unwrap();
        assert_eq!(surface_raster(&result).unwrap().len(), 16384);
        assert!(surface_raster(&src).is_none());
        assert_eq!(image::image_dimensions(result).unwrap(), (256, 64));
        fs::remove_dir_all(root).unwrap();
    }
}
