//! The installers of the stores' own Windows apps: where each store offers its own, and getting
//! it. An installer is kept only when it came from the store's own server and is signed by the
//! store ([`crate::authenticode`]); everything else is deleted, and never started.

use crate::art::net::Net;
use crate::authenticode::{self, Expected, Refused, Root};
use crate::model::Source;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::time::Duration;

/// A store whose app Lodestar can set up.
#[derive(Clone, Copy, Debug)]
pub struct Installer {
    pub store: Source,
    /// Where the store itself offers it.
    pub url: &'static str,
    /// Who must have signed it.
    pub signed_by: Expected,
    /// How big it was when this was written, in bytes: for "about 260 MB" and the progress.
    pub about: u64,
    /// Somebody has set this app up with Lodestar for real, signed in, and it stayed signed in. Until
    /// then the question says that nobody has.
    pub proven: bool,
}

/// 1 Jan 2026. The installers seen when this was written are from autumn 2026.
const Y2026: i64 = 1_767_225_600;

/// The table: the only addresses an installer is ever loaded from. (Epic's comes later: it is an
/// .msi, signed in another way.)
pub const INSTALLERS: [Installer; 4] = [
    Installer {
        store: Source::BattleNet,
        url: "https://downloader.battle.net/download/getInstaller?os=win&installer=Battle.net-Setup.exe",
        signed_by: Expected {
            firm: "Blizzard Entertainment, Inc.",
            country: "US",
            roots: &[Root::DigiCert],
            since: Y2026,
        },
        about: 4_700_880,
        proven: true,
    },
    Installer {
        store: Source::Ea,
        // (A rented server; ea.com's own download page points to it.)
        url: "https://origin-a.akamaihd.net/EA-Desktop-Client-Download/installer-releases/EAappInstaller.exe",
        signed_by: Expected { firm: "Electronic Arts, Inc.", country: "US", roots: &[Root::DigiCert], since: Y2026 },
        about: 2_141_216,
        proven: false,
    },
    Installer {
        store: Source::Ubisoft,
        url: "https://static3.cdn.ubi.com/orbit/launcher_installer/UbisoftConnectInstaller.exe",
        signed_by: Expected {
            firm: "UBISOFT ENTERTAINMENT INC.",
            country: "US",
            roots: &[Root::Microsoft],
            since: Y2026,
        },
        about: 263_106_208,
        proven: false,
    },
    Installer {
        store: Source::Rockstar,
        url: "https://gamedownloads.rockstargames.com/public/installer/Rockstar-Games-Launcher.exe",
        signed_by: Expected { firm: "Rockstar Games, Inc.", country: "US", roots: &[Root::DigiCert], since: Y2026 },
        about: 110_667_384,
        proven: false,
    },
];

/// The one for this store, if Lodestar can set it up.
pub fn of(store: Source) -> Option<&'static Installer> {
    INSTALLERS.iter().find(|i| i.store == store)
}

/// Why there is no installer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Cancelled,
    /// The connection, or the store's server.
    Download,
    /// It couldn't be written here.
    Disk,
    /// The store's server sent it somewhere else.
    Elsewhere,
    /// It isn't the store's own, or can't be told to be.
    NotTheirs,
}

impl Trouble {
    /// For the player.
    pub fn text(self, store: &str) -> String {
        match self {
            Trouble::Cancelled => "Cancelled.".into(),
            Trouble::Download => "The download stopped. Check the connection and try again.".into(),
            Trouble::Disk => "The download couldn't be saved. Is the disk full?".into(),
            Trouble::Elsewhere => {
                format!("{store}'s server sent the download somewhere Lodestar doesn't know, so it stopped.")
            }
            // (An old one of theirs, too: today's is what was asked for.)
            Trouble::NotTheirs => format!(
                "Lodestar couldn't confirm that the download really is {store}'s own installer, so it deleted it \
                 without starting it."
            ),
        }
    }
}

/// No installer is bigger than this.
const MOST: u64 = 1 << 30;
const MAX_HOPS: usize = 5;

/// The server in an https address, if it is written plainly: no name or port with it.
fn server(url: &str) -> Option<&str> {
    let host = url.strip_prefix("https://")?.split(['/', '?', '#']).next()?;
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-';
    (!host.is_empty() && host.chars().all(plain)).then_some(host)
}

/// What the thread that loads hands over.
enum Got {
    Part(Vec<u8>),
    End(Result<crate::art::net::Download, String>),
}

/// Its end of it: nobody listens any more once the player cancelled.
struct Hand(SyncSender<Got>);

impl Write for Hand {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.send(Got::Part(b.to_vec())).map_err(|_| std::io::ErrorKind::BrokenPipe)?;
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Load `url` into `out`. A connection that says nothing holds a cancel up for its own thread only,
/// which has nothing to do with the disk.
fn download(
    net: &Arc<dyn Net>,
    url: &str,
    out: &mut Out,
    progress: &mut dyn FnMut(u64),
) -> Result<crate::art::net::Download, String> {
    let (tx, rx) = sync_channel(16);
    let (net, from) = (net.clone(), url.to_string());
    let load = move || {
        let end = net.download(&from, &mut Hand(tx.clone()), MOST, &mut |_| {});
        let _ = tx.send(Got::End(end));
    };
    std::thread::Builder::new().name("store-installer".into()).spawn(load).map_err(|e| e.to_string())?;
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Got::Part(b)) => {
                out.write_all(&b).map_err(|e| e.to_string())?;
                progress(out.written);
            }
            Ok(Got::End(end)) => return end,
            Err(RecvTimeoutError::Timeout) if !out.cancel.load(Ordering::Relaxed) => {}
            Err(RecvTimeoutError::Timeout) => return Err("cancelled".into()),
            Err(RecvTimeoutError::Disconnected) => return Err("the download broke off".into()),
        }
    }
}

impl Installer {
    /// The store's own server: the one in the table.
    fn theirs(&self, url: &str) -> bool {
        server(url).is_some() && server(url) == server(self.url)
    }

    /// Load it into `dir` (a folder of its own, which only the player may write), check it, and
    /// say where it is. `now`: unix seconds. `progress`: bytes so far. After any trouble nothing is left in `dir`.
    pub fn fetch(
        &self,
        net: &Arc<dyn Net>,
        dir: &Path,
        now: i64,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<PathBuf, Trouble> {
        let (part, file) = (dir.join("setup.part"), dir.join("setup.exe"));
        let _ = std::fs::remove_file(&file);
        let r = self.load(net, &part, cancel, progress).and_then(|()| {
            authenticode::check(&part, &self.signed_by, now).map_err(|e| {
                log::warn!("store installer: {:?} from {}: {e:?}", self.store, self.url);
                if e == Refused::Unreadable { Trouble::Disk } else { Trouble::NotTheirs }
            })?;
            std::fs::rename(&part, &file).map_err(|_| Trouble::Disk)
        });
        if r.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        r.map(|()| file)
    }

    fn load(
        &self,
        net: &Arc<dyn Net>,
        part: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), Trouble> {
        use std::os::unix::fs::OpenOptionsExt;
        // (What a stopped one left; never through a link to somewhere else.)
        let _ = std::fs::remove_file(part);
        let file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(part);
        let mut out = Out { file: file.map_err(|_| Trouble::Disk)?, cancel, written: 0, full: false };
        let mut url = self.url.to_string();
        for _ in 0..=MAX_HOPS {
            let got = download(net, &url, &mut out, progress);
            if cancel.load(Ordering::Relaxed) {
                return Err(Trouble::Cancelled);
            }
            let got = got.map_err(|e| {
                log::warn!("store installer: {url}: {e}");
                if out.full { Trouble::Disk } else { Trouble::Download }
            })?;
            match got.status {
                200 => return out.file.sync_all().map_err(|_| Trouble::Disk),
                301 | 302 | 303 | 307 | 308 => {
                    let to = got.location.unwrap_or_default();
                    // Some servers name only the place on themselves.
                    let to = match (to.starts_with('/') && !to.starts_with("//"), server(&url)) {
                        (true, Some(here)) => format!("https://{here}{to}"),
                        _ => to,
                    };
                    if out.written > 0 || !self.theirs(&to) {
                        log::warn!("store installer: {url} points to {to:?}");
                        return Err(Trouble::Elsewhere);
                    }
                    url = to;
                }
                s => {
                    log::warn!("store installer: {url} answered HTTP {s}");
                    return Err(Trouble::Download);
                }
            }
        }
        Err(Trouble::Download)
    }
}

/// The file being written; stops when the player cancels.
struct Out<'a> {
    file: std::fs::File,
    cancel: &'a AtomicBool,
    written: u64,
    /// Writing failed.
    full: bool,
}

impl Write for Out<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::other("cancelled"));
        }
        let n = self.file.write(buf).inspect_err(|_| self.full = true)?;
        self.written += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
pub(super) mod tests;
