//! Installers made up here, from a made-up network.

use super::*;
use crate::art::net::{Download, HttpResponse};
use crate::authenticode::tests::{NOW, signed_program};

/// Answers from a list of (url, status, location, body).
pub(in crate::stores) struct FakeNet(pub Vec<(&'static str, u16, Option<&'static str>, Vec<u8>)>);

impl Net for FakeNet {
    fn get(&self, _: &str, _: Option<&str>, _: u64) -> Result<HttpResponse, String> {
        Err("not used".into())
    }
    fn head(&self, _: &str) -> Result<u16, String> {
        Err("not used".into())
    }
    fn download(
        &self,
        url: &str,
        out: &mut dyn Write,
        _: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Download, String> {
        let (_, status, location, body) = self.0.iter().find(|(u, ..)| *u == url).ok_or("unreachable")?;
        if *status == 200 {
            for part in body.chunks(500) {
                out.write_all(part).map_err(|e| e.to_string())?;
                progress(part.len() as u64);
            }
        }
        Ok(Download { status: *status, location: location.map(str::to_string) })
    }
}

pub(in crate::stores) fn online(net: FakeNet) -> Arc<dyn Net> {
    Arc::new(net)
}

/// A server that answers and then says nothing more, for this long.
struct Stalled(Duration);

impl Net for Stalled {
    fn get(&self, _: &str, _: Option<&str>, _: u64) -> Result<HttpResponse, String> {
        Err("not used".into())
    }
    fn head(&self, _: &str) -> Result<u16, String> {
        Err("not used".into())
    }
    fn download(&self, _: &str, out: &mut dyn Write, _: u64, _: &mut dyn FnMut(u64)) -> Result<Download, String> {
        out.write_all(b"MZ").map_err(|e| e.to_string())?;
        std::thread::sleep(self.0);
        Err("timed out".into())
    }
}

pub(in crate::stores) const URL: &str = "https://setup.example.com/get?app=made-up";
const FILE: &str = "https://setup.example.com/1.2/Setup.exe";

/// A made-up store's program, and where it is offered.
pub(in crate::stores) fn made_up() -> (Vec<u8>, Installer) {
    let (program, signed_by) = signed_program();
    (program, Installer { store: Source::BattleNet, url: URL, signed_by, about: 1000, proven: false })
}

/// What comes of it, and what is in the folder then.
fn fetched(i: &Installer, net: FakeNet) -> (Result<Vec<u8>, Trouble>, usize) {
    let dir = tempfile::tempdir().unwrap();
    let r = i.fetch(&online(net), dir.path(), NOW, &AtomicBool::new(false), &mut |_| {});
    let r = r.map(|p| std::fs::read(p).unwrap());
    (r, std::fs::read_dir(dir.path()).unwrap().count())
}

#[test]
fn the_stores_own_installer_is_kept() {
    let (program, i) = made_up();
    let direct = FakeNet(vec![(URL, 200, None, program.clone())]);
    assert_eq!(fetched(&i, direct), (Ok(program.clone()), 1));
    // Battle.net's address points to the file, on the same server.
    for to in [FILE, "/1.2/Setup.exe"] {
        let net = FakeNet(vec![(URL, 302, Some(to), vec![]), (FILE, 200, None, program.clone())]);
        assert_eq!(fetched(&i, net), (Ok(program.clone()), 1), "{to}");
    }
}

#[test]
fn another_server_is_never_asked() {
    let (program, i) = made_up();
    for to in [
        "https://example.org/Setup.exe",
        "http://setup.example.com/1.2/Setup.exe",
        "https://setup.example.com.example.org/Setup.exe",
        "https://setup.example.com@example.org/Setup.exe",
        "https://setup.example.com:8443/Setup.exe",
        "//example.org/Setup.exe",
        "file:///usr/bin/true",
        "",
    ] {
        let net = FakeNet(vec![(URL, 302, Some(to), vec![]), (to, 200, None, program.clone())]);
        assert_eq!(fetched(&i, net), (Err(Trouble::Elsewhere), 0), "{to}");
    }
    // Round in circles.
    let net = FakeNet(vec![(URL, 302, Some(FILE), vec![]), (FILE, 302, Some(URL), vec![])]);
    assert_eq!(fetched(&i, net), (Err(Trouble::Download), 0));
}

#[test]
fn what_isnt_the_stores_is_deleted() {
    let (program, i) = made_up();
    let (theirs, _) = signed_program();
    let mut changed = program.clone();
    changed[0x300] ^= 1;
    let half = program[..program.len() / 2].to_vec();
    for body in [theirs, changed, half, b"<html>Not today</html>".to_vec(), vec![]] {
        let net = FakeNet(vec![(URL, 200, None, body)]);
        assert_eq!(fetched(&i, net), (Err(Trouble::NotTheirs), 0));
    }
}

#[test]
fn a_download_that_fails_or_is_stopped_leaves_nothing() {
    let (program, i) = made_up();
    assert_eq!(fetched(&i, FakeNet(vec![])), (Err(Trouble::Download), 0));
    assert_eq!(fetched(&i, FakeNet(vec![(URL, 503, None, vec![])])), (Err(Trouble::Download), 0));

    let dir = tempfile::tempdir().unwrap();
    let cancel = AtomicBool::new(false);
    let net = online(FakeNet(vec![(URL, 200, None, program.clone())]));
    let r = i.fetch(&net, dir.path(), NOW, &cancel, &mut |_| cancel.store(true, Ordering::Relaxed));
    assert_eq!(r, Err(Trouble::Cancelled));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    // No folder to write in.
    let gone = dir.path().join("gone");
    assert_eq!(i.fetch(&net, &gone, NOW, &AtomicBool::new(false), &mut |_| {}), Err(Trouble::Disk));
}

#[test]
fn a_cancel_doesnt_wait_for_a_silent_server() {
    let (_, i) = made_up();
    let dir = tempfile::tempdir().unwrap();
    let (cancel, t0) = (AtomicBool::new(false), std::time::Instant::now());
    let net: Arc<dyn Net> = Arc::new(Stalled(Duration::from_secs(30)));
    let r = i.fetch(&net, dir.path(), NOW, &cancel, &mut |_| cancel.store(true, Ordering::Relaxed));
    assert_eq!(r, Err(Trouble::Cancelled));
    assert!(t0.elapsed() < Duration::from_secs(15));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn what_a_stopped_download_left_isnt_written_through() {
    let (program, i) = made_up();
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("mine.txt");
    std::fs::write(&other, "mine").unwrap();
    std::os::unix::fs::symlink(&other, dir.path().join("setup.part")).unwrap();
    let net = online(FakeNet(vec![(URL, 200, None, program.clone())]));
    let got = i.fetch(&net, dir.path(), NOW, &AtomicBool::new(false), &mut |_| {}).unwrap();
    assert_eq!(std::fs::read(got).unwrap(), program);
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "mine");
}

#[test]
fn the_table_names_each_store_once_over_https() {
    for i in &INSTALLERS {
        assert!(server(i.url).is_some() && i.theirs(i.url), "{}", i.url);
        assert_eq!(INSTALLERS.iter().filter(|x| x.store == i.store).count(), 1);
        assert_eq!(of(i.store).unwrap().url, i.url);
        assert!(i.about < MOST);
        assert_eq!(i.proven, i.store == Source::BattleNet, "only what somebody has signed in to");
        // Microsoft's authority is trusted for Ubisoft only.
        let microsoft = i.signed_by.roots.contains(&Root::Microsoft);
        assert_eq!(microsoft, i.store == Source::Ubisoft);
    }
    assert!(of(Source::Riot).is_none() && of(Source::Epic).is_none());
}

#[test]
fn every_trouble_says_what_happened() {
    use Trouble::*;
    let texts: Vec<String> =
        [Cancelled, Download, Disk, Elsewhere, NotTheirs].iter().map(|t| t.text("Battle.net")).collect();
    assert!(texts.iter().all(|t| t.ends_with(['.', '?'])));
    assert!(texts[3].contains("Battle.net") && texts[4].contains("deleted it without starting it"), "{texts:?}");
}
