//! OptiScaler end to end on a fake game: download (from a fake network), unpack, look at the
//! game, prepare, install, the launch check, and turning it off.

use super::extract::tests::{make_7z, release_files};
use super::*;
use crate::art::net::{Download, HttpResponse, Net};
use sha2::{Digest, Sha256};
use std::sync::atomic::AtomicBool;

/// A network that answers from a list of (url, status, location, body).
struct FakeNet(Vec<(String, u16, Option<String>, Vec<u8>)>);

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
        out: &mut dyn std::io::Write,
        _: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Download, String> {
        let Some((_, status, location, body)) = self.0.iter().find(|(u, ..)| u == url) else {
            return Err("unreachable".into());
        };
        if *status == 200 {
            out.write_all(body).map_err(|e| e.to_string())?;
            progress(body.len() as u64);
        }
        Ok(Download { status: *status, location: location.clone() })
    }
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
}

/// A pin for `bytes` (leaked: pins are `'static`).
fn pin_for(bytes: &[u8]) -> fetch::Pinned {
    fetch::Pinned {
        version: "0.9.5",
        name: "Optiscaler_test.7z",
        url: "https://github.com/optiscaler/OptiScaler/releases/download/v0.9.5/Optiscaler_test.7z",
        size: bytes.len() as u64,
        sha256: Box::leak(sha(bytes).into_boxed_str()),
    }
}

const ASSET_HOST: &str = "https://release-assets.githubusercontent.com/github-production-release-asset/x?sig=1";

fn release_bytes(dir: &Path) -> Vec<u8> {
    let a = dir.join("release.7z");
    make_7z(&a, &release_files());
    std::fs::read(a).unwrap()
}

#[test]
fn the_pinned_release_is_downloaded_through_githubs_hosts_and_checked() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = release_bytes(dir.path());
    let pin = pin_for(&bytes);
    let net = FakeNet(vec![
        (pin.url.into(), 302, Some(ASSET_HOST.into()), vec![]),
        (ASSET_HOST.into(), 200, None, bytes.clone()),
    ]);
    let cache = dir.path().join("cache");
    let mut seen = 0;
    let p = fetch::ensure_archive(&net, &cache, &pin, &AtomicBool::new(false), &mut |n, _| seen = n).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), bytes);
    assert_eq!(seen, bytes.len() as u64);
    // Cached: no network needed the second time.
    assert_eq!(
        fetch::ensure_archive(&FakeNet(vec![]), &cache, &pin, &AtomicBool::new(false), &mut |_, _| {}).unwrap(),
        p
    );
}

#[test]
fn a_download_that_isnt_the_pinned_file_is_thrown_away() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = release_bytes(dir.path());
    let pin = pin_for(&bytes);
    let cache = dir.path().join("cache");
    let mut evil = bytes.clone();
    let last = evil.len() - 1;
    evil[last] ^= 1;
    for net in [
        // Same size, other bytes.
        FakeNet(vec![(pin.url.into(), 200, None, evil)]),
        // Cut short.
        FakeNet(vec![(pin.url.into(), 200, None, bytes[..100].to_vec())]),
        // Sent to a host Lodestar doesn't trust.
        FakeNet(vec![
            (pin.url.into(), 302, Some("https://evil.example/o.7z".into()), vec![]),
            ("https://evil.example/o.7z".into(), 200, None, bytes.clone()),
        ]),
        FakeNet(vec![(pin.url.into(), 404, None, vec![])]),
    ] {
        assert!(fetch::ensure_archive(&net, &cache, &pin, &AtomicBool::new(false), &mut |_, _| {}).is_err());
        let left: Vec<_> = std::fs::read_dir(fetch::cache_dir(&cache)).unwrap().flatten().collect();
        assert!(left.is_empty(), "nothing is kept: {left:?}");
    }
}

#[test]
fn the_pin_is_the_0_9_5_release() {
    assert_eq!(fetch::PINNED.version, "0.9.5");
    assert_eq!(fetch::PINNED.sha256.len(), 64);
    assert!(fetch::PINNED.url.starts_with("https://github.com/optiscaler/OptiScaler/releases/download/v0.9.5/"));
    assert!(fetch::PINNED.url.ends_with(fetch::PINNED.name));
}

/// A fake Unreal Engine game with anti-cheat-free files, a game-shipped `libxess.dll`, and the
/// program importing DirectX 12.
fn fake_game(dir: &Path) -> (PathBuf, PathBuf) {
    let root = dir.join("steamapps/common/Fake Game");
    let bin = root.join("FakeGame/Binaries/Win64");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("FakeGame-Win64-Shipping.exe"), detect::tests::fake_exe(true, &["d3d12.dll", "dxgi.dll"]))
        .unwrap();
    std::fs::write(bin.join("libxess.dll"), b"the game's xess").unwrap();
    std::fs::create_dir_all(root.join("Engine/Binaries/Win64")).unwrap();
    std::fs::write(root.join("FakeGame.exe"), detect::tests::fake_exe(true, &["kernel32.dll"])).unwrap();
    (root, bin)
}

fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.push((p.strip_prefix(dir).unwrap().to_path_buf(), b"dir".to_vec()));
                stack.push(p);
            } else {
                out.push((p.strip_prefix(dir).unwrap().to_path_buf(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn on_and_off_on_a_fake_game_leaves_its_folder_byte_identical() {
    let dir = tempfile::tempdir().unwrap();
    let (root, bin) = fake_game(dir.path());
    let data = dir.path().join("data");
    let before = snapshot(&root);
    let id: GameId = 7;

    // Look at the game: the Unreal program, DirectX 12, a free dxgi.dll, no anti-cheat.
    let s = survey(Some(&root), None, None, &[]);
    assert!(s.blockers.is_empty(), "{:?}", s.blockers);
    assert_eq!(s.exe.as_deref(), Some(bin.join("FakeGame-Win64-Shipping.exe").as_path()));
    assert_eq!(s.info.as_ref().unwrap().api, detect::Api::Dx12);
    assert_eq!(s.dll, Some("dxgi.dll"));
    assert!(s.anti_cheat.is_empty());

    // Unpack the (fake) release and lay out the install.
    let bytes = release_bytes(dir.path());
    let archive = dir.path().join("o.7z");
    std::fs::write(&archive, &bytes).unwrap();
    let payload = extract::stage(&archive, &sha(&bytes), &dir.path().join("cache/staged")).unwrap();
    let choices = Choices { upscaler: Upscaler::Fsr, fsr4: true, frame_gen: true, keep_overlays: true };
    let work = dir.path().join("cache/work");
    let p = prepare(&payload, &s, &choices, None, &work).unwrap();
    assert_eq!(p.preview.replaced, [PathBuf::from("libxess.dll")]);
    assert!(p.preview.added.contains(&PathBuf::from("dxgi.dll")));
    assert!(p.preview.added.contains(&PathBuf::from("OptiScaler.ini")));
    // The fake release's settings file lacks some keys: reported, not added.
    assert!(p.ini_missing.contains(&"Fsr4Update") && p.ini_missing.contains(&"DisableOverlays"));

    // On.
    install(&data, id, &p, "0.9.5", &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read(bin.join("dxgi.dll")).unwrap(), b"opti dll");
    let ini_text = std::fs::read_to_string(bin.join("OptiScaler.ini")).unwrap();
    assert_eq!(ini::get(&ini_text, "Dx12Upscaler"), Some("fsr31"));
    assert_eq!(ini::get(&ini_text, "FGType"), Some("optifg"));
    assert!(!bin.join("OptiScaler Setup.bat").exists(), "scripts are never copied");
    assert_eq!(launch_info(id), Some(OptiLaunch { dll: "dxgi.dll".into(), fsr4: true }));
    assert_eq!(launch_check(&data, id), None);

    // The player changes a setting in OptiScaler's own menu; that is no reason to stop a launch.
    std::fs::write(bin.join("OptiScaler.ini"), ini_text.replace("fsr31", "xess")).unwrap();
    assert_eq!(launch_check(&data, id), None);

    // Off: the folder is exactly as before, and the player's settings are kept for next time.
    let r = turn_off(&data, id).unwrap();
    assert!(r.clean(), "{}", r.summary());
    assert_eq!(snapshot(&root), before);
    assert_eq!(launch_info(id), None);
    let kept = std::fs::read_to_string(saved_ini(&data, id)).unwrap();
    assert_eq!(ini::get(&kept, "Dx12Upscaler"), Some("xess"));

    // On again: the kept settings are the base, with the choices applied over them.
    let p = prepare(&payload, &s, &choices, Some(&saved_ini(&data, id)), &work).unwrap();
    install(&data, id, &p, "0.9.5", &AtomicBool::new(false)).unwrap();
    let ini_text = std::fs::read_to_string(bin.join("OptiScaler.ini")).unwrap();
    assert_eq!(ini::get(&ini_text, "Dx12Upscaler"), Some("fsr31"));
    turn_off(&data, id).unwrap();
    assert_eq!(snapshot(&root), before);
}

#[test]
fn a_game_update_that_undid_it_stops_the_launch_with_a_plain_message() {
    let dir = tempfile::tempdir().unwrap();
    let (root, bin) = fake_game(dir.path());
    let data = dir.path().join("data");
    let bytes = release_bytes(dir.path());
    let archive = dir.path().join("o.7z");
    std::fs::write(&archive, &bytes).unwrap();
    let payload = extract::stage(&archive, &sha(&bytes), &dir.path().join("cache/staged")).unwrap();
    let s = survey(Some(&root), None, None, &[]);
    let p = prepare(&payload, &s, &Choices::default(), None, &dir.path().join("w")).unwrap();
    install(&data, 8, &p, "0.9.5", &AtomicBool::new(false)).unwrap();
    // Steam's "Verify" puts the game's own libxess.dll back and removes dxgi.dll.
    std::fs::write(bin.join("libxess.dll"), b"the game's xess").unwrap();
    std::fs::remove_file(bin.join("dxgi.dll")).unwrap();
    let why = launch_check(&data, 8).expect("the launch is stopped");
    assert!(why.contains("Reinstall OptiScaler, or play without it"), "{why}");
    // Playing without it puts the folder back; the game's own file stays as Steam left it.
    let r = turn_off(&data, 8).unwrap();
    assert!(r.clean(), "{}", r.summary());
    assert_eq!(std::fs::read(bin.join("libxess.dll")).unwrap(), b"the game's xess");
    assert_eq!(launch_check(&data, 8), None);
}

#[test]
fn blockers_say_why_in_plain_words() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!survey(None, None, None, &[]).blockers.is_empty());
    let root = dir.path().join("g");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("game.x86_64"), b"\x7fELF").unwrap();
    assert!(survey(Some(&root), None, None, &[]).blockers[0].contains("No Windows program"));
    std::fs::write(root.join("Game.exe"), detect::tests::fake_exe(false, &["d3d11.dll"])).unwrap();
    assert!(survey(Some(&root), None, None, &[]).blockers[0].contains("32-bit"));
    std::fs::write(root.join("Game.exe"), detect::tests::fake_exe(true, &["vulkan-1.dll"])).unwrap();
    assert!(survey(Some(&root), None, None, &[]).blockers[0].contains("Vulkan"));
    std::fs::write(root.join("Game.exe"), detect::tests::fake_exe(true, &["d3d11.dll"])).unwrap();
    std::fs::create_dir_all(root.join("EasyAntiCheat")).unwrap();
    let s = survey(Some(&root), None, None, &[]);
    assert!(s.blockers.is_empty());
    assert_eq!(s.anti_cheat, ["Easy Anti-Cheat"]);
}

#[test]
fn start_undoes_an_install_a_crash_cut_off() {
    let dir = tempfile::tempdir().unwrap();
    let (root, _) = fake_game(dir.path());
    let data = dir.path().join("data");
    let before = snapshot(&root);
    let bytes = release_bytes(dir.path());
    let archive = dir.path().join("o.7z");
    std::fs::write(&archive, &bytes).unwrap();
    let payload = extract::stage(&archive, &sha(&bytes), &dir.path().join("cache/staged")).unwrap();
    let s = survey(Some(&root), None, None, &[]);
    let p = prepare(&payload, &s, &Choices::default(), None, &dir.path().join("w")).unwrap();
    let req = game_files::Request {
        target: &p.target,
        game_root: &p.game_root,
        changes: &p.changes,
        meta: BTreeMap::new(),
        expect: None,
    };
    let faults = game_files::Faults { crash_after_files: Some(2), ..Default::default() };
    assert!(game_files::install(&store(&data, 9), &req, &AtomicBool::new(false), &faults).is_err());
    let settled = start(&data);
    assert_eq!(settled.len(), 1);
    assert!(settled[0].1.clean());
    assert_eq!(snapshot(&root), before);
    assert_eq!(launch_info(9), None);
}

/// OptiScaler on for game `id` in a fake game under `dir`; returns (root, bin, data).
pub(crate) fn turned_on(dir: &Path, id: GameId) -> (PathBuf, PathBuf, PathBuf) {
    let (root, bin) = fake_game(dir);
    let data = dir.join("data");
    let bytes = release_bytes(dir);
    let archive = dir.join("o.7z");
    std::fs::write(&archive, &bytes).unwrap();
    let payload = extract::stage(&archive, &sha(&bytes), &dir.join("cache/staged")).unwrap();
    let s = survey(Some(&root), None, None, &[]);
    let p = prepare(&payload, &s, &Choices::default(), None, &dir.join("w")).unwrap();
    install(&data, id, &p, "0.9.5", &AtomicBool::new(false)).unwrap();
    (root, bin, data)
}

#[test]
fn a_launch_outside_the_library_window_checks_the_files_and_loads_the_override() {
    // `lodestar --play` runs in a fresh process: nothing filled the launch table yet.
    let dir = tempfile::tempdir().unwrap();
    let (_, bin, data) = turned_on(dir.path(), 21);
    table().write().unwrap().remove(&21);
    assert_eq!(launch_info(21), None);
    assert_eq!(before_launch(&data, 21, None), None);
    assert_eq!(launch_info(21), Some(OptiLaunch { dll: "dxgi.dll".into(), fsr4: true }));
    // A game update replaced one of its files: that launch is stopped too.
    std::fs::write(bin.join("libxess.dll"), b"xess from an update").unwrap();
    assert_eq!(before_launch(&data, 21, None).map(|p| p.kind), Some(Trouble::Changed));
}

#[test]
fn a_game_moved_to_another_library_is_followed() {
    let dir = tempfile::tempdir().unwrap();
    let (root, _, data) = turned_on(dir.path(), 22);
    let moved = dir.path().join("Other Library/steamapps/common/Fake Game");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&root, &moved).unwrap();
    // Where the library still had the old place: nothing changed, the player decides.
    let p = before_launch(&data, 22, Some(&root)).unwrap();
    assert_eq!(p.kind, Trouble::FolderGone);
    assert!(!p.kind.can_fix() && p.why.contains("nothing was changed"), "{}", p.why);
    assert!(has_record(&data, 22));
    // The library knows the new place: the record follows, and Off works there.
    assert_eq!(before_launch(&data, 22, Some(&moved)), None);
    let r = turn_off(&data, 22).unwrap();
    assert!(r.clean(), "{}", r.summary());
    assert!(!moved.join("FakeGame/Binaries/Win64/dxgi.dll").exists());
}

#[test]
fn an_uninstalled_game_can_be_forgotten_keeping_its_originals() {
    let dir = tempfile::tempdir().unwrap();
    let (root, _, data) = turned_on(dir.path(), 23);
    std::fs::remove_dir_all(&root).unwrap();
    // Turning it off changes nothing and forgets nothing.
    let r = turn_off(&data, 23).unwrap();
    assert!(r.folder_gone && !r.settled());
    assert!(has_record(&data, 23));
    let kept = forget(&data, 23).unwrap().expect("the game's original libxess.dll is kept");
    assert!(kept.join("originals").is_dir());
    assert!(!has_record(&data, 23) && problem(&data, 23).is_none());
}

#[test]
fn optiscaler_already_in_the_folder_blocks_another() {
    let dir = tempfile::tempdir().unwrap();
    let (root, bin) = fake_game(dir.path());
    // Put there by hand earlier.
    std::fs::write(bin.join("OptiScaler.ini"), b"[Upscalers]\n").unwrap();
    let s = survey(Some(&root), None, None, &[]);
    assert!(s.blockers.iter().any(|b| b.contains("already in this game's folder")), "{:?}", s.blockers);
    std::fs::remove_file(bin.join("OptiScaler.ini")).unwrap();
    // Another library entry has it in the same folder.
    let real = std::fs::canonicalize(&bin).unwrap();
    let s = survey(Some(&root), None, None, &[real]);
    assert!(s.blockers.iter().any(|b| b.contains("Another game")), "{:?}", s.blockers);
    assert!(survey(Some(&root), None, None, &[]).blockers.is_empty());
}

#[test]
fn other_games_folders_in_use_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let (_, bin, data) = turned_on(dir.path(), 24);
    assert_eq!(targets_in_use(&data, 25), [std::fs::canonicalize(&bin).unwrap()]);
    assert!(targets_in_use(&data, 24).is_empty());
}

#[test]
fn nothing_changes_while_a_program_uses_the_games_folder() {
    // The game started from Steam or a desktop shortcut: Lodestar didn't launch it, but its
    // files are open.
    let dir = tempfile::tempdir().unwrap();
    let (_, bin, data) = turned_on(dir.path(), 26);
    let mut game = std::process::Command::new("sleep")
        .arg("30")
        .stdin(std::fs::File::open(bin.join("FakeGame-Win64-Shipping.exe")).unwrap())
        .spawn()
        .unwrap();
    assert_eq!(folder_in_use(Path::new("/proc"), &bin).map(|(pid, _)| pid), Some(game.id() as i32));
    let e = turn_off(&data, 26).unwrap_err();
    assert!(e.contains("is using the game's folder"), "{e}");
    assert!(bin.join("dxgi.dll").exists() && store(&data, 26).journal_path().exists(), "nothing changed");
    game.kill().unwrap();
    game.wait().unwrap();
    assert_eq!(folder_in_use(Path::new("/proc"), &bin), None);
    assert!(turn_off(&data, 26).unwrap().settled());
    assert!(!bin.join("dxgi.dll").exists());
}
