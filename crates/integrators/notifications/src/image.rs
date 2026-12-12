//! The picture a notification may carry (§10.5).
//!
//! A sender names a file; the Frontend must never be pointed at a path a
//! stranger chose, because decoding is a parser run on whatever is there. So the
//! Integrator reads it first, here, and only a file that is a PNG or JPEG of
//! sane size and dimensions is copied into a directory of ours (mode 0700, in
//! the runtime directory so it goes with the login). The card names the copy.
//! Anything else is no picture: the notification still arrives, without one.

use std::io::Read;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Bytes accepted. A notification picture is an avatar or a cover, not a photo.
const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Pixels on a side. A small file can declare a huge canvas (a decompression
/// bomb); the declared size is read from the header and refused if it is large.
const MAX_SIDE: u32 = 4096;
/// A copy no record names is removed once it is this old (not sooner: it is
/// written just before the record that will name it).
const GRACE: Duration = Duration::from_secs(60);

/// The path a sender named, from an `image-path` hint or an `app_icon`: absolute,
/// or a `file://` URI. A theme icon name is not a file and is not handled.
pub fn named(text: &str) -> Option<PathBuf> {
    let path = text.strip_prefix("file://").unwrap_or(text);
    (path.starts_with('/') && !path.contains('\0')).then(|| PathBuf::from(path))
}

/// Copies `source` into `dir` if it is an acceptable picture. The copy's path.
pub fn intake(source: &Path, dir: &Path) -> Option<PathBuf> {
    // Not through a symbolic link at the last step, and not a pipe or device,
    // whose opening or reading could block.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(
            rustix::fs::OFlags::NOFOLLOW.bits() as i32 | rustix::fs::OFlags::NONBLOCK.bits() as i32,
        )
        .open(source)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let extension = match dimensions(&bytes)? {
        (kind, w, h) if w > 0 && h > 0 && w <= MAX_SIDE && h <= MAX_SIDE => kind,
        _ => return None,
    };
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .ok()?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).ok()?;
    let copy = dir.join(format!("{:016x}.{extension}", fnv(&bytes)));
    {
        use std::io::Write;
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&copy)
            .ok()?;
        out.write_all(&bytes).ok()?;
    }
    Some(copy)
}

/// Removes the copies that no record names and that are not new.
pub fn sweep(dir: &Path, keep: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > GRACE);
        if old && !keep.contains(&path) {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    })
}

/// What the header says the picture is: its extension and declared size. `None`
/// for anything that is not a PNG or a JPEG.
fn dimensions(bytes: &[u8]) -> Option<(&'static str, u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR") {
        let w = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        let h = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
        return Some(("png", w, h));
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        // Walk the segments to the start-of-frame, which carries the size.
        let mut at = 2;
        while at + 4 <= bytes.len() {
            if bytes[at] != 0xff {
                return None;
            }
            let marker = bytes[at + 1];
            if marker == 0xff {
                at += 1;
                continue;
            }
            let length = u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]) as usize;
            if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
                let h = u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]);
                let w = u16::from_be_bytes([*bytes.get(at + 7)?, *bytes.get(at + 8)?]);
                return Some(("jpg", u32::from(w), u32::from(h)));
            }
            at += 2 + length;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([8, 6, 0, 0, 0]);
        b
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("manifold-image-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_small_png_is_copied_and_the_copy_is_private() {
        let dir = scratch("ok");
        let source = dir.join("a.png");
        std::fs::write(&source, png(64, 64)).unwrap();
        let copy = intake(&source, &dir.join("copies")).expect("accepted");
        assert!(copy.starts_with(dir.join("copies")));
        let mode = std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        let dir = scratch("refuse");
        let copies = dir.join("copies");
        // Text that is not an image, whatever its name.
        std::fs::write(dir.join("secret.png"), b"hunter2 is the password").unwrap();
        assert!(intake(&dir.join("secret.png"), &copies).is_none());
        // A tiny file declaring a huge canvas.
        std::fs::write(dir.join("bomb.png"), png(60000, 60000)).unwrap();
        assert!(intake(&dir.join("bomb.png"), &copies).is_none());
        // A symbolic link, even to a real picture.
        std::fs::write(dir.join("real.png"), png(8, 8)).unwrap();
        std::os::unix::fs::symlink(dir.join("real.png"), dir.join("link.png")).unwrap();
        assert!(intake(&dir.join("link.png"), &copies).is_none());
        // A directory, and a name with nothing there.
        assert!(intake(&dir, &copies).is_none());
        assert!(intake(&dir.join("missing.png"), &copies).is_none());
        // Nothing was written for any of them.
        assert!(!copies.exists() || std::fs::read_dir(&copies).unwrap().count() == 0);
    }

    #[test]
    fn named_takes_paths_and_file_uris_and_not_icon_names() {
        assert_eq!(named("/a/b.png"), Some(PathBuf::from("/a/b.png")));
        assert_eq!(named("file:///a/b.png"), Some(PathBuf::from("/a/b.png")));
        assert_eq!(named("dialog-information"), None);
        assert_eq!(named("../b.png"), None);
    }

    #[test]
    fn sweep_keeps_what_is_named_and_what_is_new() {
        let dir = scratch("sweep");
        let kept = dir.join("kept.png");
        let new = dir.join("new.png");
        std::fs::write(&kept, b"x").unwrap();
        std::fs::write(&new, b"x").unwrap();
        // Nothing here is older than the grace, so nothing goes.
        sweep(&dir, std::slice::from_ref(&kept));
        assert!(kept.exists() && new.exists());
    }
}
