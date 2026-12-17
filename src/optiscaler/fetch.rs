//! Getting OptiScaler: the one release Lodestar pins (name, size and SHA-256 are part of
//! Lodestar's own release), downloaded from GitHub into Lodestar's cache and checked before
//! anything uses it. Nothing newer is ever fetched on its own.

use crate::art::net::Net;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The OptiScaler release this Lodestar uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pinned {
    pub version: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

pub const PINNED: Pinned = Pinned {
    version: "0.9.5",
    name: "Optiscaler_0.9.5-final.20261116.7z",
    url: "https://github.com/optiscaler/OptiScaler/releases/download/v0.9.5/Optiscaler_0.9.5-final.20261116.7z",
    size: 70_418_897,
    sha256: "77e3ed76bed04e1fb32bacb5a72799ff172f3da22ed5231c0cf3e84fe6761662",
};

/// OptiScaler's source and licence, for the credits.
pub const SOURCE_URL: &str = "https://github.com/optiscaler/OptiScaler";
pub const LICENCE: &str = "GPL-3.0";

const MAX_HOPS: usize = 5;

/// `<cache>/optiscaler`.
pub fn cache_dir(cache: &Path) -> PathBuf {
    cache.join("optiscaler")
}

/// The pinned archive looks downloaded (its size only: cheap enough for a dialog's every
/// frame). The download step checks its hash before it is used.
pub fn looks_cached(cache: &Path, pin: &Pinned) -> bool {
    std::fs::symlink_metadata(cache_dir(cache).join(pin.name)).is_ok_and(|m| m.is_file() && m.len() == pin.size)
}

/// The pinned archive in the cache, when it is there and whole (checked by hash).
pub fn cached(cache: &Path, pin: &Pinned) -> Option<PathBuf> {
    let p = cache_dir(cache).join(pin.name);
    let m = std::fs::symlink_metadata(&p).ok()?;
    (m.is_file() && m.len() == pin.size && sha_file(&p).as_deref() == Some(pin.sha256)).then_some(p)
}

/// The pinned archive, from the cache or downloaded now. `progress(bytes, total)` is told along
/// the way. A download that isn't exactly the pinned file is thrown away. Errors are plain
/// sentences for the player.
pub fn ensure_archive(
    net: &dyn Net,
    cache: &Path,
    pin: &Pinned,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, String> {
    if let Some(p) = cached(cache, pin) {
        return Ok(p);
    }
    let dir = cache_dir(cache);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't make a folder in Lodestar's cache: {e}"))?;
    let dest = dir.join(pin.name);
    let part = dir.join(format!("{}.part", pin.name));
    let r = download(net, pin, &part, cancel, progress)
        .and_then(|()| std::fs::rename(&part, &dest).map_err(|e| format!("Couldn't keep the download: {e}")));
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r.map(|()| dest)
}

struct Sink<'a> {
    file: std::io::BufWriter<std::fs::File>,
    hash: Sha256,
    written: u64,
    limit: u64,
    cancel: &'a AtomicBool,
}

impl Write for Sink<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("cancelled"));
        }
        if self.written + buf.len() as u64 > self.limit {
            return Err(std::io::Error::other("bigger than expected"));
        }
        self.file.write_all(buf)?;
        self.hash.update(buf);
        self.written += buf.len() as u64;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// Only the pinned URL, then GitHub's own file hosts.
fn trusted(url: &str, pin: &Pinned) -> bool {
    url == pin.url || crate::update::valid_redirect(url)
}

fn download(
    net: &dyn Net,
    pin: &Pinned,
    part: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(part)
        .map_err(|e| format!("Couldn't save the download in Lodestar's cache: {e}"))?;
    let mut sink = Sink {
        file: std::io::BufWriter::with_capacity(256 * 1024, file),
        hash: Sha256::new(),
        written: 0,
        limit: pin.size,
        cancel,
    };
    let mut url = pin.url.to_string();
    let mut hops = 0;
    loop {
        let got = net.download(&url, &mut sink, pin.size, &mut |n| progress(n, pin.size));
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled.".into());
        }
        let d = got.map_err(|e| {
            log::warn!("optiscaler: downloading {url}: {e}");
            "The download stopped. Check the connection and try again.".to_string()
        })?;
        match d.status {
            200 => break,
            301 | 302 | 303 | 307 | 308 => {
                hops += 1;
                let next = d.location.unwrap_or_default();
                if hops > MAX_HOPS || sink.written > 0 || !trusted(&next, pin) {
                    log::warn!("optiscaler: refusing the redirect to {next:?}");
                    return Err("GitHub sent the download somewhere Lodestar doesn't trust, so it stopped.".into());
                }
                url = next;
            }
            s => {
                log::warn!("optiscaler: {url} answered HTTP {s}");
                return Err(format!("GitHub didn't hand out OptiScaler (HTTP {s}). Try again later."));
            }
        }
    }
    sink.flush().map_err(|e| format!("Couldn't save the download: {e}"))?;
    if sink.written != pin.size {
        return Err("The download was incomplete. Try again.".into());
    }
    let got: String = sink.hash.finalize_reset().iter().map(|b| format!("{b:02x}")).collect();
    if got != pin.sha256 {
        log::warn!("optiscaler: SHA-256 {got}, pinned {}", pin.sha256);
        return Err("The download isn't the OptiScaler release Lodestar expects, so it wasn't used.".into());
    }
    let file = sink.file.into_inner().map_err(|e| format!("Couldn't save the download: {}", e.error()))?;
    file.sync_all().map_err(|e| format!("Couldn't save the download: {e}"))
}

pub(crate) fn sha_file(p: &Path) -> Option<String> {
    crate::saves::archive::sha_file(p)
}
