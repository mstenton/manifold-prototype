//! Local copies of Brave-proxied result art (§5.1, §10.5, §15).
use std::{
    collections::hash_map::DefaultHasher,
    fs::{self, DirBuilder, OpenOptions},
    hash::{Hash, Hasher},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use curl::easy::Easy;

pub const IMAGE_HOST: &str = "imgs.search.brave.com";
const MAX_BYTES: usize = 512 * 1024;
const MAX_FILES: usize = 160;

pub fn directory() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!(
            "manifold-brave-{}",
            rustix::process::getuid().as_raw()
        ))
}

pub fn prepare(path: &Path) -> io::Result<()> {
    DirBuilder::new()
        .mode(0o700)
        .create(path)
        .or_else(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                Ok(())
            } else {
                Err(error)
            }
        })?;
    use std::os::unix::fs::MetadataExt;
    let metadata = path.symlink_metadata()?;
    if !metadata.is_dir()
        || metadata.uid() != rustix::process::getuid().as_raw()
        || metadata.permissions().mode() & 0o077 != 0
    {
        return Err(io::Error::other(
            "Brave image cache is not a private directory",
        ));
    }
    Ok(())
}

pub struct Asset {
    url: String,
    path: PathBuf,
}

impl Asset {
    pub fn for_url(url: &str, directory: &Path) -> Option<Self> {
        // Only accept Brave's own proxied raster images; no remote URLs reach
        // the Frontend, and the API credential never goes to the image host.
        if !url
            .strip_prefix("https://imgs.search.brave.com/")
            .is_some_and(|path| !path.is_empty() && !path.contains(['\\', '\r', '\n']))
        {
            return None;
        }
        let mut hash = DefaultHasher::new();
        url.hash(&mut hash);
        let path = directory.join(format!("{:016x}.img", hash.finish()));
        Some(Self {
            url: url.into(),
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub fn start(proxy: u16, arrived: impl Fn() + Send + Sync + 'static) -> mpsc::SyncSender<Asset> {
    let (send, receive) = mpsc::sync_channel(48);
    let receive = Arc::new(Mutex::new(receive));
    let arrived = Arc::new(arrived);
    for slot in 0..3 {
        let receive = Arc::clone(&receive);
        let arrived = Arc::clone(&arrived);
        std::thread::spawn(move || {
            let mut curl = Easy::new();
            if curl.proxy(&format!("http://127.0.0.1:{proxy}")).is_err()
                || curl.noproxy("").is_err()
                || curl.timeout(Duration::from_secs(2)).is_err()
            {
                return;
            }
            loop {
                let asset = { receive.lock().ok().and_then(|receive| receive.recv().ok()) };
                let Some(asset) = asset else { break };
                if download(&mut curl, &asset, slot).is_ok_and(|wrote| wrote) {
                    arrived();
                }
            }
        });
    }
    send
}

fn download(curl: &mut Easy, asset: &Asset, slot: usize) -> io::Result<bool> {
    if asset.path.is_file() {
        return Ok(false);
    }
    let curl_error = io::Error::other;
    curl.url(&asset.url).map_err(curl_error)?;
    let mut body = Vec::new();
    {
        let mut request = curl.transfer();
        request
            .write_function(|chunk| {
                if body.len() + chunk.len() > MAX_BYTES {
                    return Ok(0);
                }
                body.extend_from_slice(chunk);
                Ok(chunk.len())
            })
            .map_err(curl_error)?;
        request.perform().map_err(curl_error)?;
    }
    if curl.response_code().map_err(curl_error)? != 200 || !raster(&body) {
        return Ok(false);
    }
    let temporary = asset.path.with_extension(format!("{slot}.partial"));
    let stored = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| {
            let stored = file
                .write_all(&body)
                .and_then(|()| fs::rename(&temporary, &asset.path));
            if stored.is_err() {
                let _ = fs::remove_file(&temporary);
            }
            stored
        });
    stored?;
    if let Some(directory) = asset.path.parent() {
        trim(directory);
    }
    Ok(true)
}

fn raster(body: &[u8]) -> bool {
    body.starts_with(b"\x89PNG\r\n\x1a\n")
        || body.starts_with(b"\xff\xd8\xff")
        || body.starts_with(b"GIF87a")
        || body.starts_with(b"GIF89a")
        || body.starts_with(b"\0\0\x01\0")
        || (body.starts_with(b"RIFF") && body.get(8..12) == Some(b"WEBP"))
}

fn trim(directory: &Path) {
    let Ok(entries) = directory.read_dir() else {
        return;
    };
    let mut files: Vec<_> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            (path.extension()?.to_str()? == "img").then_some(())?;
            Some((entry.metadata().ok()?.modified().ok()?, path))
        })
        .collect();
    if files.len() > MAX_FILES {
        files.sort_unstable();
        let excess = files.len() - MAX_FILES;
        for (_, path) in files.into_iter().take(excess) {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_braves_image_proxy_and_local_rasters_are_used() {
        let cache = Path::new("/run/manifold");
        let art = Asset::for_url("https://imgs.search.brave.com/opaque", cache).unwrap();
        assert_eq!(art.path().parent(), Some(cache));
        for url in [
            "https://example.org/og.png",
            "https://imgs.search.brave.com.example.org/thumb",
            "https://imgs.search.brave.com@other.example/thumbnail",
        ] {
            assert!(Asset::for_url(url, cache).is_none(), "{url}");
        }
        assert!(raster(b"\x89PNG\r\n\x1a\n"));
        assert!(!raster(b"<svg/>"));
    }
}
