use super::*;
use crate::art::net::{Download, HttpResponse};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;

const FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/update/release-latest.json");
const DL: &str = "https://github.com/Dormant-Hero/lodestar/releases/download/v0.17.1/Lodestar-0.17.1-x86_64.AppImage";
const CDN: &str = "https://release-assets.githubusercontent.com/github-production-release-asset/1/abc?sig=x";

/// GitHub as the tests want it: the API answer, and per URL a download answer.
#[derive(Default)]
struct FakeNet {
    api: Option<Result<HttpResponse, String>>,
    files: HashMap<String, (u16, Option<String>, Vec<u8>)>,
    asked: Mutex<Vec<String>>,
}

impl FakeNet {
    fn file(mut self, url: &str, status: u16, location: Option<&str>, body: &[u8]) -> FakeNet {
        self.files.insert(url.into(), (status, location.map(str::to_string), body.to_vec()));
        self
    }
    fn asked(&self) -> Vec<String> {
        self.asked.lock().clone()
    }
}

impl Net for FakeNet {
    fn get(&self, url: &str, _: Option<&str>, _: u64) -> Result<HttpResponse, String> {
        Err(format!("unexpected GET {url}"))
    }
    fn head(&self, url: &str) -> Result<u16, String> {
        Err(format!("unexpected HEAD {url}"))
    }
    fn get_with(&self, url: &str, _: &[(&str, String)], _: u64) -> Result<HttpResponse, String> {
        self.asked.lock().push(url.into());
        self.api.clone().unwrap_or_else(|| Err("offline".into()))
    }
    fn download(
        &self,
        url: &str,
        out: &mut dyn std::io::Write,
        _: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Download, String> {
        self.asked.lock().push(url.into());
        let Some((status, location, body)) = self.files.get(url) else { return Err("offline".into()) };
        if *status == 200 {
            let mut n = 0;
            for c in body.chunks(1000) {
                out.write_all(c).map_err(|e| e.to_string())?;
                n += c.len() as u64;
                progress(n);
            }
        }
        Ok(Download { status: *status, location: location.clone() })
    }
}

fn ok(body: &[u8]) -> Result<HttpResponse, String> {
    Ok(HttpResponse { status: 200, body: body.to_vec(), headers: vec![] })
}

fn status(s: u16) -> Result<HttpResponse, String> {
    Ok(HttpResponse { status: s, body: vec![], headers: vec![] })
}

/// A made-up AppImage: the ELF and AppImage type 2 magic, then `fill`.
fn appimage(fill: u8, len: usize) -> Vec<u8> {
    let mut v = vec![fill; len];
    v[..4].copy_from_slice(b"\x7fELF");
    v[8..11].copy_from_slice(b"AI\x02");
    v
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn asset_for(body: &[u8], with_digest: bool) -> Asset {
    Asset {
        name: "Lodestar-0.17.1-x86_64.AppImage".into(),
        url: DL.into(),
        size: body.len() as u64,
        sha256: with_digest.then(|| sha(body)),
    }
}

/// A folder with the running AppImage (`Lodestar.AppImage`, old contents, mode 755).
fn installed() -> (tempfile::TempDir, PathBuf, Vec<u8>) {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("Lodestar.AppImage");
    let old = appimage(1, 5000);
    std::fs::write(&target, &old).unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
    (dir, target, old)
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

fn v(s: &str) -> Version {
    Version::parse(s).unwrap_or_else(|| panic!("{s}"))
}

#[test]
fn versions_compare_by_number_and_a_prerelease_comes_before_its_release() {
    assert!(v("0.17.10") > v("0.17.9"));
    assert!(v("v0.18.0") > v("0.17.1"));
    assert!(v("1.0.0") > v("0.99.99"));
    assert_eq!(v("0.17"), v("0.17.0"));
    assert_eq!(v("V0.17.0+build.5"), v("0.17.0"));
    assert!(v("0.18.0-rc.1") < v("0.18.0"));
    assert!(v("0.18.0-rc.1") > v("0.17.9"));
    assert!(v("0.18.0-rc.10") > v("0.18.0-rc.2"));
    assert!(v("0.18.0-rc.1") > v("0.18.0-1"), "words after numbers");
    assert_eq!(v("0.18.0-rc.1").to_string(), "0.18.0-rc.1");
    for bad in ["", "v", "x.y.z", "1.2.3.4", "1..2", "1.2.3-", "-1.2.3", "1.2.3 beta"] {
        assert!(Version::parse(bad).is_none(), "{bad:?}");
    }
    assert!(current() >= v("0.17.0"), "the running version parses");
}

#[test]
fn release_json_gives_the_version_page_notes_and_the_appimage() {
    let r = parse_release(FIXTURE).unwrap();
    assert_eq!(r.version, "0.17.1");
    assert_eq!(r.tag, "v0.17.1");
    assert_eq!(r.page, "https://github.com/Dormant-Hero/lodestar/releases/tag/v0.17.1");
    assert!(r.notes.starts_with("### Library\n- **Faster start-up**"), "{:?}", r.notes);
    assert!(!r.notes.contains('\r'));
    assert!(r.is_newer_than(&v("0.17.0")));
    assert!(!r.is_newer_than(&v("0.17.1")));
    assert!(!r.is_newer_than(&v("0.18.0")));
    if std::env::consts::ARCH == "x86_64" {
        let a = r.asset.expect("the AppImage, not the .zsync");
        assert_eq!(a.name, "Lodestar-0.17.1-x86_64.AppImage");
        assert_eq!(a.url, DL);
        assert_eq!(a.size, 21734912);
        assert_eq!(a.sha256.as_deref(), Some("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"));
    } else {
        assert!(r.asset.is_none(), "no AppImage for this machine");
    }
}

#[test]
fn drafts_prereleases_and_odd_answers_are_not_releases() {
    let mut j: serde_json::Value = serde_json::from_slice(FIXTURE).unwrap();
    j["prerelease"] = true.into();
    assert!(parse_release(j.to_string().as_bytes()).is_err());
    j["prerelease"] = false.into();
    j["draft"] = true.into();
    assert!(parse_release(j.to_string().as_bytes()).is_err());
    j["draft"] = false.into();
    j["tag_name"] = "nightly".into();
    assert!(parse_release(j.to_string().as_bytes()).is_err());
    assert!(parse_release(b"<html>").is_err());
    // A page link elsewhere is replaced by the releases page; no body is no notes.
    let j = serde_json::json!({"tag_name": "0.18.0", "html_url": "https://evil.example/", "assets": []});
    let r = parse_release(j.to_string().as_bytes()).unwrap();
    assert_eq!(r.page, RELEASES_PAGE);
    assert_eq!(r.notes, "");
    assert!(r.asset.is_none());
}

#[test]
fn the_asset_is_the_exact_appimage_name_fully_uploaded_from_this_repository() {
    let good = || GhAsset {
        name: asset_name("0.17.1"),
        size: 1000,
        browser_download_url: format!(
            "https://github.com/Dormant-Hero/lodestar/releases/download/v0.17.1/{}",
            asset_name("0.17.1")
        ),
        digest: None,
        state: Some("uploaded".into()),
    };
    assert!(pick_asset(&[good()], "0.17.1").is_some());
    assert!(pick_asset(&[good()], "0.17.2").is_none(), "another version's file");
    let zsync = GhAsset { name: format!("{}.zsync", asset_name("0.17.1")), ..good() };
    assert!(pick_asset(&[zsync], "0.17.1").is_none());
    assert!(pick_asset(&[GhAsset { state: Some("new".into()), ..good() }], "0.17.1").is_none(), "still uploading");
    assert!(pick_asset(&[GhAsset { size: 0, ..good() }], "0.17.1").is_none());
    assert!(pick_asset(&[GhAsset { size: 4 << 30, ..good() }], "0.17.1").is_none(), "unbelievable size");
    let elsewhere = GhAsset {
        browser_download_url: format!(
            "https://github.com/someone/lodestar/releases/download/v0.17.1/{}",
            asset_name("0.17.1")
        ),
        ..good()
    };
    assert!(pick_asset(&[elsewhere], "0.17.1").is_none(), "another repository");
}

#[test]
fn downloads_only_come_from_this_repositorys_releases_and_githubs_file_hosts() {
    let n = "Lodestar-0.17.1-x86_64.AppImage";
    assert!(valid_asset_url(DL, n));
    assert!(valid_asset_url(&DL.replace("Dormant-Hero/lodestar", "dormant-hero/Lodestar"), n), "case of the names");
    for bad in [
        DL.replace("https://", "http://"),
        DL.replace("github.com", "github.com:443"),
        DL.replace("github.com", "user@github.com"),
        DL.replace("github.com", "github.com.evil.example"),
        DL.replace("github.com", "evilgithub.com"),
        DL.replace("Dormant-Hero", "Someone-Else"),
        DL.replace("/lodestar/", "/lodestar-fork/"),
        DL.replace("/download/", "/download/x/"),
        DL.replace("v0.17.1", ".."),
        format!("{DL}?x=1"),
        format!("{DL}#x"),
        DL.replace("Lodestar-0.17.1", "Other-0.17.1"),
        "https://github.com/Dormant-Hero/lodestar/archive/refs/tags/v0.17.1.tar.gz".into(),
        String::new(),
    ] {
        assert!(!valid_asset_url(&bad, n), "{bad}");
    }
    assert!(!valid_asset_url(&DL.replace(n, "x/../y"), "x/../y"), "a name that climbs");
    assert!(valid_redirect(CDN));
    assert!(valid_redirect("https://objects.githubusercontent.com/github-production-release-asset-2e65be/1/2?x=y"));
    for bad in [
        CDN.replace("https://", "http://"),
        CDN.replace("release-assets.githubusercontent.com", "release-assets.githubusercontent.com.evil.example"),
        CDN.replace("release-assets.githubusercontent.com", "evil@release-assets.githubusercontent.com"),
        CDN.replace("release-assets.githubusercontent.com", "raw.githubusercontent.com"),
        "https://evil.example/Lodestar-0.17.1-x86_64.AppImage".into(),
        "/relative/path".into(),
    ] {
        assert!(!valid_redirect(&bad), "{bad}");
    }
}

#[test]
fn githubs_digest_is_read_only_as_a_sha256() {
    let hex = "9F86D081884C7D659A2FEAA0C55AD015A3BF4F1B2B0B822CD15D6C15B0F00A08";
    assert_eq!(parse_digest(Some(&format!("sha256:{hex}"))), Some(hex.to_ascii_lowercase()));
    assert_eq!(parse_digest(Some(&format!("sha512:{hex}"))), None);
    assert_eq!(parse_digest(Some("sha256:abc")), None);
    assert_eq!(parse_digest(Some(&format!("sha256:{}", "z".repeat(64)))), None);
    assert_eq!(parse_digest(None), None);
}

#[test]
fn a_check_asks_the_releases_api_once_and_stays_quiet_about_failures() {
    let net = FakeNet { api: Some(ok(FIXTURE)), ..Default::default() };
    assert_eq!(fetch_latest(&net).unwrap().version, "0.17.1");
    assert_eq!(net.asked(), [LATEST_API]);
    for (answer, want) in [
        (status(404), CheckErr::NoRelease),
        (status(403), CheckErr::RateLimited),
        (status(429), CheckErr::RateLimited),
        (status(503), CheckErr::Offline("HTTP 503".into())),
        (Err("dns".to_string()), CheckErr::Offline("dns".into())),
    ] {
        let net = FakeNet { api: Some(answer), ..Default::default() };
        assert_eq!(fetch_latest(&net).unwrap_err(), want);
    }
    let net = FakeNet { api: Some(ok(b"{}")), ..Default::default() };
    assert!(matches!(fetch_latest(&net), Err(CheckErr::Bad(_))));
}

#[test]
fn automatic_checks_run_at_most_once_a_day() {
    let now = 1_800_000_000;
    assert!(check_due(None, now), "never checked");
    assert!(!check_due(Some(now - 60), now));
    assert!(!check_due(Some(now - CHECK_EVERY_SECS + 1), now));
    assert!(check_due(Some(now - CHECK_EVERY_SECS), now));
    assert!(check_due(Some(now + 2 * 3600), now), "the clock went back");
}

#[test]
fn no_automatic_check_when_the_setting_is_off_or_the_run_stays_offline() {
    let now = 1_800_000_000;
    assert!(auto_check_wanted(true, false, None, now));
    assert!(!auto_check_wanted(false, false, None, now), "Check for updates is off");
    assert!(!auto_check_wanted(true, true, None, now), "screenshot runs never go online");
    assert!(!auto_check_wanted(true, false, Some(now - 3600), now), "checked an hour ago");
}

#[test]
fn the_last_check_is_remembered_in_the_cache_folder() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("update-check.json");
    assert_eq!(CheckRecord::load(&p), CheckRecord::default());
    let rec = CheckRecord { checked_at: Some(5), latest: Some(parse_release(FIXTURE).unwrap()) };
    rec.save(&p);
    assert_eq!(CheckRecord::load(&p), rec);
    std::fs::write(&p, "garbage").unwrap();
    assert_eq!(CheckRecord::load(&p), CheckRecord::default());
}

#[test]
fn an_update_follows_githubs_redirect_checks_it_and_replaces_the_appimage() {
    let (dir, target, old) = installed();
    let new = appimage(2, 12_345);
    let net = FakeNet::default().file(DL, 302, Some(CDN), b"").file(CDN, 200, None, &new);
    let mut seen = vec![];
    download_and_replace(&net, &asset_for(&new, true), &target, &AtomicBool::new(false), &mut |g, t| seen.push((g, t)))
        .unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), new);
    let kept = kept_path(&target, &current());
    assert_eq!(std::fs::read(&kept).unwrap(), old, "the version replaced is kept, named with its version");
    let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o755);
    assert_eq!(seen.last(), Some(&(12_345, 12_345)));
    assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0));
    assert_eq!(net.asked(), [DL, CDN]);
    let kept_name = format!("Lodestar.AppImage.{}.old", current());
    assert_eq!(names(dir.path()), ["Lodestar.AppImage".to_string(), kept_name.clone()]);
    // The next start: stray downloads go, the AppImage and the kept version stay.
    std::fs::write(dir.path().join(".Lodestar.AppImage.update-77.tmp"), b"x").unwrap();
    std::fs::write(dir.path().join(".Other.AppImage.update-77.tmp"), b"x").unwrap();
    assert_eq!(clean_downloads_unless(&target, |_| false), 1);
    assert_eq!(names(dir.path()), [".Other.AppImage.update-77.tmp".to_string(), "Lodestar.AppImage".into(), kept_name]);
}

#[test]
fn the_clean_after_a_start_leaves_a_download_still_being_written() {
    let (dir, target, _) = installed();
    let ours = dir.path().join(temp_name("Lodestar.AppImage"));
    std::fs::write(&ours, b"half of 0.18.17").unwrap();
    // Process 1 always runs, so its download counts as another running copy's.
    let another = dir.path().join(".Lodestar.AppImage.update-1.tmp");
    std::fs::write(&another, b"another copy's").unwrap();
    // A Lodestar that no longer runs (no pid is this big) left this one.
    let stray = dir.path().join(format!(".Lodestar.AppImage.update-{}.tmp", u32::MAX));
    std::fs::write(&stray, b"left behind").unwrap();
    assert_eq!(clean_downloads(&target), 1, "this Lodestar's own download is never taken away");
    assert!(ours.exists() && !stray.exists());
    // Another copy of Lodestar that still runs keeps its download too.
    assert_eq!(clean_downloads_unless(&target, |pid| pid == 1 || pid == std::process::id()), 0);
    assert!(another.exists());
    assert_eq!(clean_downloads_unless(&target, |_| false), 2);
}

#[test]
fn an_update_started_before_the_clean_still_installs() {
    let (_dir, target, _) = installed();
    let new = appimage(2, 3000);
    let net = FakeNet::default().file(DL, 200, None, &new);
    // The clean after the start runs while the download is on its way.
    let mut cleaned = false;
    download_and_replace(&net, &asset_for(&new, true), &target, &AtomicBool::new(false), &mut |_, _| {
        if !cleaned {
            cleaned = true;
            clean_downloads(&target);
        }
    })
    .unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), new);
}

#[test]
fn an_update_keeps_only_the_version_it_replaced() {
    let (dir, target, _) = installed();
    for v in ["0.1.0", "0.2.0-beta.1"] {
        std::fs::write(kept_path(&target, &Version::parse(v).unwrap()), b"earlier").unwrap();
    }
    // Not kept versions: other AppImages' and names that only look alike.
    let others = ["Lodestar.AppImage.notes.old", "Lodestar.AppImage.v0.1.0.old", "Other.AppImage.0.1.0.old"];
    for f in others {
        std::fs::write(dir.path().join(f), b"x").unwrap();
    }
    let new = appimage(2, 3000);
    let net = FakeNet::default().file(DL, 200, None, &new);
    download_and_replace(&net, &asset_for(&new, true), &target, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    let mut want: Vec<String> = others.iter().map(|f| f.to_string()).collect();
    want.extend(["Lodestar.AppImage".to_string(), format!("Lodestar.AppImage.{}.old", current())]);
    want.sort();
    assert_eq!(names(dir.path()), want);
}

#[test]
fn the_unversioned_old_file_of_earlier_lodestars_goes_at_the_next_start() {
    let (dir, target, _) = installed();
    std::fs::write(dir.path().join("Lodestar.AppImage.old"), b"0.18.1 kept this").unwrap();
    std::fs::write(dir.path().join("Other.AppImage.old"), b"x").unwrap();
    assert_eq!(clean_downloads(&target), 1);
    assert_eq!(names(dir.path()), ["Lodestar.AppImage", "Other.AppImage.old"]);
}

#[test]
fn a_refused_download_leaves_the_kept_version_alone() {
    let (dir, target, old) = installed();
    let kept = kept_path(&target, &Version::parse("0.1.0").unwrap());
    std::fs::write(&kept, b"the version before").unwrap();
    let new = appimage(2, 3000);
    let mut bad_sum = asset_for(&new, true);
    bad_sum.sha256 = Some(sha(b"something else"));
    let missing = FakeNet::default().file(DL, 404, None, b"");
    let served = FakeNet::default().file(DL, 200, None, &new);
    let cancelled = AtomicBool::new(true);
    for (net, asset, cancel) in [
        (&missing, asset_for(&new, true), &AtomicBool::new(false)),
        (&served, bad_sum, &AtomicBool::new(false)),
        (&served, asset_for(&new, true), &cancelled),
    ] {
        assert!(download_and_replace(net, &asset, &target, cancel, &mut |_, _| {}).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), old);
        assert_eq!(std::fs::read(&kept).unwrap(), b"the version before");
        assert_eq!(names(dir.path()), ["Lodestar.AppImage", "Lodestar.AppImage.0.1.0.old"]);
    }
}

/// An installed AppImage with two earlier versions kept beside it, and a finished download.
fn ready_to_replace() -> (tempfile::TempDir, PathBuf, PathBuf, Vec<u8>, Vec<u8>) {
    let (dir, target, old) = installed();
    keep(&target, "0.1.0", 7);
    keep(&target, "0.2.0-beta.1", 8);
    let new = appimage(2, 3000);
    let download = dir.path().join(temp_name("Lodestar.AppImage"));
    std::fs::write(&download, &new).unwrap();
    (dir, target, download, old, new)
}

#[test]
fn an_update_cut_short_anywhere_still_leaves_a_version_to_go_back_to() {
    for stop in 0..10 {
        let (dir, target, download, old, new) = ready_to_replace();
        let mut steps = 0;
        let done = replace_steps(&target, &download, &current(), &mut || {
            steps += 1;
            steps <= stop
        });
        let now = std::fs::read(&target).expect("a file at the AppImage path");
        if now == old {
            assert!(kept(&target).is_some(), "stopped before step {}: {:?}", stop + 1, names(dir.path()));
        } else {
            assert_eq!(now, new);
            assert_eq!(std::fs::read(kept_path(&target, &current())).unwrap(), old, "stopped before step {}", stop + 1);
        }
        if done.is_ok() {
            assert_eq!((stop, steps), (4, 4), "each of the 4 steps was cut short once");
            assert_eq!(
                names(dir.path()),
                ["Lodestar.AppImage".to_string(), format!("Lodestar.AppImage.{}.old", current())]
            );
            return;
        }
    }
    panic!("the update never finished");
}

#[test]
fn a_stale_file_under_the_running_versions_kept_name_makes_way_for_the_link() {
    use std::os::unix::fs::MetadataExt;
    for finish in [false, true] {
        let (dir, target, download, old, new) = ready_to_replace();
        // Left from an earlier update to this same version.
        let (stale, _) = keep(&target, &current().to_string(), 9);
        if finish {
            replace(&target, &download, &current()).unwrap();
            assert!(std::fs::read(&target).unwrap() == new, "the new version is in place");
            assert!(std::fs::read(&stale).unwrap() == old, "the running version is kept");
            assert_eq!(
                names(dir.path()),
                ["Lodestar.AppImage".to_string(), format!("Lodestar.AppImage.{}.old", current())]
            );
            continue;
        }
        // Stopped right after the link: the AppImage is still this version and the kept name is a
        // second name for it (the update didn't fall back to renaming it away).
        let mut steps = 0;
        let stopped = replace_steps(&target, &download, &current(), &mut || {
            steps += 1;
            steps <= 2
        });
        assert!(stopped.is_err());
        assert!(std::fs::read(&target).unwrap() == old, "the update fell back to renaming");
        let (linked, kept_now) = (std::fs::metadata(&target).unwrap(), std::fs::metadata(&stale).unwrap());
        assert_eq!((linked.nlink(), linked.ino()), (2, kept_now.ino()));
    }
}

#[test]
fn an_update_that_cannot_be_put_in_place_keeps_the_earlier_versions() {
    let (dir, target, download, old, _) = ready_to_replace();
    std::fs::remove_file(&download).unwrap();
    assert!(replace(&target, &download, &current()).is_err());
    assert_eq!(std::fs::read(&target).unwrap(), old);
    assert_eq!(kept(&target).map(|(_, v)| v), Some(v("0.2.0-beta.1")));
    assert_eq!(
        names(dir.path()),
        ["Lodestar.AppImage", "Lodestar.AppImage.0.1.0.old", "Lodestar.AppImage.0.2.0-beta.1.old"]
    );
}

/// `version` kept beside `target`: a made-up AppImage of `fill`, mode 755.
fn keep(target: &Path, version: &str, fill: u8) -> (PathBuf, Vec<u8>) {
    let path = kept_path(target, &v(version));
    let body = appimage(fill, 4000);
    std::fs::write(&path, &body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    (path, body)
}

#[test]
fn going_back_puts_the_kept_version_in_place_with_one_rename() {
    use std::os::unix::fs::MetadataExt;
    let (dir, target, _) = installed();
    let (path, body) = keep(&target, "0.1.0", 7);
    assert_eq!(kept(&target), Some((path.clone(), v("0.1.0"))));
    let inode = std::fs::metadata(&path).unwrap().ino();
    assert_eq!(revert(&target), Ok(v("0.1.0")));
    assert_eq!(std::fs::read(&target).unwrap(), body);
    let meta = std::fs::metadata(&target).unwrap();
    assert_eq!(meta.ino(), inode, "the kept file itself, renamed: not a copy");
    assert_eq!(meta.permissions().mode() & 0o777, 0o755, "still executable");
    assert_eq!(names(dir.path()), ["Lodestar.AppImage"]);
    assert_eq!(kept(&target), None);
}

#[test]
fn updating_again_after_going_back_keeps_the_version_gone_back_to() {
    let (dir, target, _) = installed();
    let (_, earlier) = keep(&target, "0.1.0", 7);
    revert(&target).unwrap();
    // The version gone back to updates to the newer one again (this test binary plays it).
    let new = appimage(2, 3000);
    let net = FakeNet::default().file(DL, 200, None, &new);
    download_and_replace(&net, &asset_for(&new, true), &target, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), new);
    let kept_now = kept_path(&target, &current());
    assert_eq!(std::fs::read(&kept_now).unwrap(), earlier, "the earlier version is kept again");
    assert_eq!(names(dir.path()), ["Lodestar.AppImage".to_string(), format!("Lodestar.AppImage.{}.old", current())]);
}

#[test]
fn the_newest_kept_version_older_than_this_one_is_the_one_to_go_back_to() {
    let (_dir, target, _) = installed();
    keep(&target, "0.1.0", 1);
    let (newest, _) = keep(&target, "0.2.0", 2);
    keep(&target, &current().to_string(), 3);
    keep(&target, "99.0.0", 4);
    assert_eq!(kept(&target), Some((newest, v("0.2.0"))));
}

#[test]
fn going_back_refuses_what_it_cannot_use() {
    let (dir, target, old) = installed();
    assert!(revert(&target).is_err(), "nothing kept");
    // Not an AppImage, a folder, this version or a newer one (going back must go back).
    std::fs::write(kept_path(&target, &v("0.1.0")), b"not an AppImage at all").unwrap();
    std::fs::create_dir(kept_path(&target, &v("0.2.0"))).unwrap();
    keep(&target, &current().to_string(), 3);
    keep(&target, "99.0.0", 4);
    let before = names(dir.path());
    assert_eq!(kept(&target), None);
    let e = revert(&target).unwrap_err();
    assert!(e.contains("no earlier version"), "{e}");
    assert_eq!(std::fs::read(&target).unwrap(), old);
    assert_eq!(names(dir.path()), before);
}

#[test]
fn a_private_appimage_stays_private_but_executable() {
    let (_dir, target, _) = installed();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
    let new = appimage(2, 3000);
    let net = FakeNet::default().file(DL, 200, None, &new);
    download_and_replace(&net, &asset_for(&new, true), &target, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o700);
}

/// Every refused download leaves the AppImage as it was and no file behind.
fn assert_untouched(dir: &Path, target: &Path, old: &[u8]) {
    assert_eq!(std::fs::read(target).unwrap(), old);
    assert_eq!(names(dir), ["Lodestar.AppImage"]);
}

#[test]
fn a_download_with_the_wrong_checksum_is_thrown_away() {
    let (dir, target, old) = installed();
    let new = appimage(2, 3000);
    let mut asset = asset_for(&new, true);
    asset.sha256 = Some(sha(b"something else"));
    let net = FakeNet::default().file(DL, 200, None, &new);
    let e = download_and_replace(&net, &asset, &target, &AtomicBool::new(false), &mut |_, _| {}).unwrap_err();
    assert!(e.contains("checksum"), "{e}");
    assert_untouched(dir.path(), &target, &old);
}

#[test]
fn without_a_digest_the_size_and_the_appimage_magic_must_match() {
    let (dir, target, old) = installed();
    let new = appimage(2, 3000);
    // Good without a digest.
    let net = FakeNet::default().file(DL, 200, None, &new);
    download_and_replace(&net, &asset_for(&new, false), &target, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), new);
    std::fs::write(&target, &old).unwrap();
    std::fs::remove_file(kept_path(&target, &current())).unwrap();
    // Not an AppImage.
    let html = vec![b'<'; 3000];
    let net = FakeNet::default().file(DL, 200, None, &html);
    let e = download_and_replace(&net, &asset_for(&html, false), &target, &AtomicBool::new(false), &mut |_, _| {})
        .unwrap_err();
    assert!(e.contains("isn't an AppImage"), "{e}");
    assert_untouched(dir.path(), &target, &old);
    // Shorter than the release says.
    let mut asset = asset_for(&new, false);
    asset.size += 10;
    let net = FakeNet::default().file(DL, 200, None, &new);
    let e = download_and_replace(&net, &asset, &target, &AtomicBool::new(false), &mut |_, _| {}).unwrap_err();
    assert!(e.contains("incomplete"), "{e}");
    assert_untouched(dir.path(), &target, &old);
    // Longer than the release says.
    let mut asset = asset_for(&new, false);
    asset.size -= 10;
    let e = download_and_replace(&net, &asset, &target, &AtomicBool::new(false), &mut |_, _| {}).unwrap_err();
    assert!(e.contains("stopped"), "{e}");
    assert_untouched(dir.path(), &target, &old);
}

#[test]
fn a_redirect_to_another_host_is_never_followed() {
    let (dir, target, old) = installed();
    let new = appimage(2, 3000);
    let evil = "https://evil.example/Lodestar-0.17.1-x86_64.AppImage";
    let net = FakeNet::default().file(DL, 302, Some(evil), b"").file(evil, 200, None, &new);
    let e = download_and_replace(&net, &asset_for(&new, true), &target, &AtomicBool::new(false), &mut |_, _| {})
        .unwrap_err();
    assert!(e.contains("doesn't trust"), "{e}");
    assert_eq!(net.asked(), [DL], "the other host is never asked");
    assert_untouched(dir.path(), &target, &old);
    // An asset address of another repository isn't even asked.
    let mut asset = asset_for(&new, true);
    asset.url = DL.replace("Dormant-Hero", "someone");
    let net = FakeNet::default().file(&asset.url, 200, None, &new);
    assert!(download_and_replace(&net, &asset, &target, &AtomicBool::new(false), &mut |_, _| {}).is_err());
    assert!(net.asked().is_empty());
    assert_untouched(dir.path(), &target, &old);
}

#[test]
fn errors_and_cancelling_leave_the_appimage_alone() {
    let (dir, target, old) = installed();
    let new = appimage(2, 3000);
    let net = FakeNet::default().file(DL, 404, None, b"");
    let e = download_and_replace(&net, &asset_for(&new, true), &target, &AtomicBool::new(false), &mut |_, _| {})
        .unwrap_err();
    assert!(e.contains("HTTP 404"), "{e}");
    assert_untouched(dir.path(), &target, &old);
    let net = FakeNet::default().file(DL, 200, None, &new);
    let cancel = AtomicBool::new(true);
    let e = download_and_replace(&net, &asset_for(&new, true), &target, &cancel, &mut |_, _| {}).unwrap_err();
    assert_eq!(e, "Cancelled.");
    assert_untouched(dir.path(), &target, &old);
}

#[test]
fn only_the_appimage_that_is_running_counts_as_one() {
    let (dir, target, _) = installed();
    let mount = PathBuf::from("/tmp/.mount_LodestXYZ");
    let exe = mount.join("usr/bin/lodestar");
    let env = |appimage: Option<&Path>, appdir: Option<&Path>| {
        let (a, d) = (appimage.map(|p| p.as_os_str().to_owned()), appdir.map(|p| p.as_os_str().to_owned()));
        move |k: &str| match k {
            "APPIMAGE" => a.clone(),
            "APPDIR" => d.clone(),
            _ => None,
        }
    };
    let canon = std::fs::canonicalize(&target).unwrap();
    assert_eq!(
        Install::detect(&env(Some(&target), Some(&mount)), Some(&exe)),
        Install::AppImage { path: canon.clone(), writable: true }
    );
    assert!(Install::detect(&env(Some(&target), Some(&mount)), Some(&exe)).can_update());
    // Not started from an AppImage (install.sh, cargo build).
    assert_eq!(Install::detect(&env(None, None), Some(Path::new("/home/u/.local/bin/lodestar"))), Install::Other);
    // Variables inherited from another AppImage that started this Lodestar.
    assert_eq!(
        Install::detect(&env(Some(&target), Some(&mount)), Some(Path::new("/home/u/.local/bin/lodestar"))),
        Install::Other
    );
    // APPIMAGE pointing at something that isn't an AppImage, or relative.
    let plain = dir.path().join("notes.txt");
    std::fs::write(&plain, "hello there, not an AppImage").unwrap();
    assert_eq!(Install::detect(&env(Some(&plain), Some(&mount)), Some(&exe)), Install::Other);
    assert_eq!(Install::detect(&env(Some(Path::new("Lodestar.AppImage")), Some(&mount)), Some(&exe)), Install::Other);
    assert_eq!(Install::detect(&env(Some(&target), Some(Path::new("/"))), Some(&exe)), Install::Other);
}

#[test]
fn an_appimage_in_a_read_only_folder_is_found_but_not_updated() {
    if unsafe { libc::geteuid() } == 0 {
        return; // root may write anywhere
    }
    let (dir, target, _) = installed();
    let mount = PathBuf::from("/tmp/.mount_LodestXYZ");
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let env = |k: &str| match k {
        "APPIMAGE" => Some(target.as_os_str().to_owned()),
        "APPDIR" => Some(mount.as_os_str().to_owned()),
        _ => None,
    };
    let got = Install::detect(&env, Some(&mount.join("usr/bin/lodestar")));
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(got, Install::AppImage { writable: false, .. }), "{got:?}");
    assert!(!got.can_update());
}

#[test]
fn a_restart_comes_back_as_the_window_is_now() {
    let appimage = PathBuf::from("/home/u/Applications/Lodestar.AppImage");
    // Started at login hidden in the tray and in controller mode, now in desktop mode.
    let login = LaunchOptions { force_mode: Some(Mode::Controller), in_tray: true, ..Default::default() };
    let desktop = Restart { appimage: appimage.clone(), mode: Mode::Desktop, windowed: false };
    assert_eq!(restart_args(&desktop, &login, None), ["--desktop"]);
    // A plain start that went over to controller mode in a window.
    let controller = Restart { appimage, mode: Mode::Controller, windowed: true };
    assert_eq!(restart_args(&controller, &LaunchOptions::default(), None), ["--controller", "--windowed"]);
    // `--windowed` follows the window: fullscreen turned on since then drops it.
    let windowed = LaunchOptions { windowed: true, ..Default::default() };
    let fullscreen = Restart { windowed: false, ..controller.clone() };
    assert_eq!(restart_args(&fullscreen, &windowed, None), ["--controller"]);
    // `--no-scan` and `--size` stay.
    let test_run = LaunchOptions { no_scan: true, in_tray: true, ..Default::default() };
    assert_eq!(
        restart_args(&desktop, &test_run, Some([1480.0, 900.0])),
        ["--desktop", "--no-scan", "--size", "1480x900"]
    );
}
