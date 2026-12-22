use super::*;
use crate::app_icon_app::{choice_for, known_icons};
use crate::scan::desktop::parse_exec;
use menu::Record;

struct Rig {
    dir: tempfile::TempDir,
    places: Places,
    record: Record,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let mut places = Places::of_the_user(&dir.path().join("home"));
        places.system = vec![dir.path().join("usr/applications")];
        let record = Record::new(&dir.path().join("data"));
        Rig { dir, places, record }
    }

    fn add(&self, appimage: &Path) -> Result<bool, Error> {
        let icon = choice_for("dusk", self.dir.path());
        add(&self.places, appimage, &self.record, &icon.art, &known_icons(&icon))
    }

    fn remove(&self) -> Result<(), Error> {
        remove(&self.places, &self.record, &known_icons(&choice_for("dusk", self.dir.path())))
    }

    fn write(&self, dir: &Path, name: &str, text: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.places.entry()).unwrap()
    }

    /// An AppImage that is there.
    fn appimage(&self, name: &str) -> PathBuf {
        self.write(&self.dir.path().join("apps"), name, "x")
    }

    /// Every file under the home and the data folder.
    fn files(&self) -> Vec<PathBuf> {
        let mut all = vec![];
        let mut todo = vec![self.dir.path().join("home"), self.dir.path().join("data")];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                if e.path().is_dir() { todo.push(e.path()) } else { all.push(e.path()) }
            }
        }
        all
    }
}

/// Written whole, with the chosen icon, found again as Lodestar's, and gone without a trace.
#[test]
fn added_and_removed_again() {
    let rig = Rig::new();
    let app = rig.appimage("Lodestar.AppImage");
    assert_eq!(look(&rig.places, &app), State::Missing);
    assert!(rig.files().is_empty(), "looking writes nothing");
    assert!(rig.add(&app).unwrap(), "with its icon");
    assert_eq!(look(&rig.places, &app), State::Ours(app.clone()));
    let e = DesktopEntry::parse(&rig.text()).unwrap();
    assert_eq!(parse_exec(e.get("Exec").unwrap()), [app.to_str().unwrap(), "--desktop"]);
    assert_eq!((e.get("Name"), e.get("Icon")), (Some("Lodestar"), Some("lodestar")));
    let svg = std::fs::read(rig.places.hicolor.join("scalable/apps/lodestar.svg")).unwrap();
    assert_eq!(svg, crate::icon::builtin("dusk").unwrap().svg(), "the chosen icon");
    rig.remove().unwrap();
    assert_eq!(look(&rig.places, &app), State::Missing);
    assert_eq!(rig.files(), Vec::<PathBuf>::new());
}

/// Wayland desktops find a window's entry by its app id: the file's name, and StartupWMClass.
#[test]
fn the_entry_is_the_windows() {
    let main = include_str!("../main.rs");
    let id = main.split_once(".with_app_id(\"").unwrap().1.split_once('"').unwrap().0;
    assert_eq!(FILE, format!("{id}.desktop"));
    let e = DesktopEntry::parse(&entry("/a")).unwrap();
    assert_eq!(e.get("StartupWMClass"), Some(id));
}

/// Any path an AppImage can have comes back as it was, in every command of the entry.
#[test]
fn odd_paths_are_written_so_they_read_back() {
    for path in [
        "/home/a/Lodestar.AppImage",
        "/home/a/My Games/Lodestar (1).AppImage",
        "/home/a/it's \"here\"/Lodestar.AppImage",
        "/home/a/100%/50%U %f/Lodestar.AppImage",
        "/home/a/Spiele für Zoë/ロードスター.AppImage",
        "/home/a/$HOME `id` \\ back\\slash;&|/L.AppImage",
        "/home/a/tab\there\nline/L.AppImage",
        "/home/a/@BIN@/[Desktop Entry]/L=1.AppImage",
        "/home/a/x=1 50%U \"q\" $HOME/L.AppImage",
    ] {
        let text = entry(path);
        assert_eq!(text.lines().count(), TEMPLATE.lines().count() + 1, "{path:?}");
        let e = DesktopEntry::parse(&text).unwrap();
        assert_eq!(e.string(MARKER).as_deref(), Some(path));
        let commands: Vec<Vec<String>> = text.lines().filter_map(|l| l.strip_prefix("Exec=")).map(started).collect();
        let want = ["--desktop", "--controller", "--scan"].map(|arg| vec![path.to_string(), arg.to_string()]);
        assert_eq!(commands, want, "{path:?}");
        // Moved to an ordinary place and back again.
        let there = repoint(&text, path, "/x/L.AppImage").unwrap();
        assert_eq!(there, entry("/x/L.AppImage"), "{path:?}");
        assert_eq!(repoint(&there, "/x/L.AppImage", path).unwrap(), text, "{path:?}");
    }
}

/// What an `Exec` value starts, seen through the `sh` that starts paths launchers can't.
fn started(value: &str) -> Vec<String> {
    let argv = parse_exec(value);
    let odd = argv.iter().any(|a| a.contains(['%', '=']));
    assert_eq!(argv[..2] == ["sh", "-c"], odd, "{value}");
    if odd { argv[3..].to_vec() } else { argv }
}

/// `sh` starts exactly that program with those arguments.
#[test]
fn an_odd_path_really_starts() {
    use std::os::unix::fs::PermissionsExt;
    let rig = Rig::new();
    let app = rig.appimage("x=1 50%U \"q\" $HOME `id`/L.AppImage");
    std::fs::write(&app, "#!/bin/sh\nprintf '%s|' \"$0\" \"$@\"\n").unwrap();
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
    let text = entry(app.to_str().unwrap());
    let argv = parse_exec(DesktopEntry::parse(&text).unwrap().get("Exec").unwrap());
    let out = std::process::Command::new(&argv[0]).args(&argv[1..]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), format!("{}|--desktop|", app.display()));
}

/// Everyone else's ways to put Lodestar in the menu: found, and nothing written over or beside
/// them, nor removed.
#[test]
fn other_entries_are_left_alone() {
    let rig = Rig::new();
    let app = rig.appimage("Lodestar.AppImage");
    let (own, system) = (rig.places.own.clone(), rig.places.system[0].clone());
    let start = |exec: &str| format!("[Desktop Entry]\nType=Application\nName=x\nExec={exec}\n");
    let link = rig.dir.path().join("link.AppImage");
    let theirs = rig.appimage("Applications/Lodestar_0123.AppImage").display().to_string();
    let lever = rig.appimage("AppImages/lodestar.appimage").display().to_string();
    let here = app.display();
    std::os::unix::fs::symlink(&app, &link).unwrap();
    let cases = [
        ("install.sh", &own, FILE, TEMPLATE.replace("@BIN@", "/home/a/.local/bin/lodestar")),
        ("the player hid it", &own, FILE, "[Desktop Entry]\nHidden=true\n".into()),
        ("not an entry", &own, FILE, "?".into()),
        ("a package", &system, FILE, TEMPLATE.replace("@BIN@", "lodestar")),
        ("a package's id", &system, "io.github.Dormant_Hero.Lodestar.desktop", start("lodestar-bin")),
        ("AppImageLauncher", &own, "appimagekit_0123456789abcdef-Lodestar.desktop", TEMPLATE.replace("@BIN@", &theirs)),
        ("Gear Lever", &own, "gearlever_lodestar_ab12.desktop", start(&format!("{lever} %U\nTryExec={lever}"))),
        ("the player", &own, "games/mine.desktop", start(&format!("env A=1 {here}"))),
        ("with a tool", &own, "mine.desktop", start(&format!("env -u A gamescope -f -- {here} --controller"))),
        ("in a shell", &own, "mine.desktop", start(&format!("sh -c 'sleep 1; exec \"{here}\"'"))),
        ("through a link", &own, "mine.desktop", start(&link.display().to_string())),
    ];
    for (who, dir, name, text) in cases {
        let p = rig.write(dir, name, &text);
        assert_eq!(look(&rig.places, &app), State::Theirs(p.clone()), "{who}");
        assert!(matches!(rig.add(&app), Err(Error::Theirs)), "{who}");
        rig.remove().unwrap();
        assert!(!follow(&rig.places, &app).unwrap(), "{who}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), text, "{who}");
        std::fs::remove_file(&p).unwrap();
        assert_eq!(rig.files(), Vec::<PathBuf>::new(), "{who}");
    }
    // A linked lodestar.desktop, even a broken one and even to an entry of Lodestar's.
    std::fs::create_dir_all(&own).unwrap();
    for to in ["/nonexistent", rig.write(rig.dir.path(), "dotfile", &entry("/gone")).to_str().unwrap()] {
        std::os::unix::fs::symlink(to, own.join(FILE)).unwrap();
        assert_eq!(look(&rig.places, &app), State::Theirs(own.join(FILE)), "{to}");
        assert!(!follow(&rig.places, &app).unwrap());
        rig.remove().unwrap();
        std::fs::remove_file(own.join(FILE)).unwrap();
    }
}

/// Entries that show nothing (hidden, or left over from an AppImage that is gone) and shortcuts to
/// games don't keep the player from adding Lodestar, and stay as they are.
#[test]
fn dead_entries_and_games_dont_count() {
    let rig = Rig::new();
    let app = rig.appimage("Lodestar.AppImage");
    let (own, system) = (rig.places.own.clone(), rig.places.system[0].clone());
    let start = |exec: &str| format!("[Desktop Entry]\nStartupWMClass=lodestar\nIcon=x\nExec={exec}\n");
    let here = app.display().to_string();
    for (what, name, text) in [
        ("its AppImage is gone", "gearlever_lodestar_1.desktop", start("/gone/lodestar.appimage")),
        ("a tool with one that is gone", "a.desktop", start("gamemoderun /gone/Lodestar.AppImage")),
        ("TryExec", "b.desktop", start("lodestar\nTryExec=/gone/x")),
        ("hidden", "c.desktop", start(&format!("{here}\nNoDisplay=true"))),
        ("a game", "d.desktop", start(&format!("{here} --play 5\nX-Lodestar-Game-Id=5"))),
    ] {
        let p = rig.write(&own, name, &text);
        assert_eq!(look(&rig.places, &app), State::Missing, "{what}");
        rig.add(&app).unwrap();
        rig.remove().unwrap();
        assert_eq!(rig.files(), std::slice::from_ref(&p), "{what}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), text, "{what}");
        std::fs::remove_file(p).unwrap();
    }
    // The player's hidden entry stands for the system's of the same name.
    rig.write(&system, "org.x.Lodestar.desktop", &start("lodestar"));
    assert!(matches!(look(&rig.places, &app), State::Theirs(_)));
    rig.write(&own, "org.x.Lodestar.desktop", "[Desktop Entry]\nHidden=true\n");
    assert_eq!(look(&rig.places, &app), State::Missing);
}

/// Lodestar's own entry that the player hid or made start something else: said so, never written
/// over, and removed when asked.
#[test]
fn an_entry_the_player_changed_is_only_removed() {
    let rig = Rig::new();
    let app = rig.appimage("Lodestar.AppImage");
    let exec = format!("Exec={} --desktop", app.display());
    for (was, now) in [(exec.as_str(), "Exec=/home/a/my-script"), ("Terminal=false", "NoDisplay=true")] {
        rig.add(&app).unwrap();
        let text = rig.text().replacen(was, now, 1);
        std::fs::write(rig.places.entry(), &text).unwrap();
        assert_eq!(look(&rig.places, &app), State::Changed, "{now}");
        assert!(matches!(rig.add(&app), Err(Error::Theirs)), "{now}");
        assert_eq!(rig.text(), text);
        rig.remove().unwrap();
        assert_eq!(rig.files(), Vec::<PathBuf>::new(), "{now}");
    }
}

/// "Start this copy": the entry's other changes stay.
#[test]
fn another_copy_takes_over_an_edited_entry() {
    let rig = Rig::new();
    let (one, two) = (rig.appimage("Lodestar.AppImage"), rig.appimage("two/Lodestar.AppImage"));
    rig.add(&one).unwrap();
    let text = rig.text().replacen("Name=Lodestar", "Name=My games", 1);
    std::fs::write(rig.places.entry(), &text).unwrap();
    assert_eq!(look(&rig.places, &two), State::Ours(one.clone()));
    rig.add(&two).unwrap();
    assert_eq!(rig.text(), text.replace(one.to_str().unwrap(), two.to_str().unwrap()));
    assert_eq!(look(&rig.places, &two), State::Ours(two));
}

/// An icon that can't be removed: the entry stays, so that it can be tried again.
#[test]
fn a_failed_removal_can_be_tried_again() {
    use std::os::unix::fs::PermissionsExt;
    let rig = Rig::new();
    let app = rig.appimage("Lodestar.AppImage");
    rig.add(&app).unwrap();
    let locked = rig.places.hicolor.join("48x48/apps");
    let mode = |m| std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o555);
    let done = rig.remove();
    mode(0o755);
    // The administrator isn't stopped by the folder's mode.
    if done.is_err() {
        assert_eq!(look(&rig.places, &app), State::Ours(app));
        rig.remove().unwrap();
    }
    assert_eq!(rig.files(), Vec::<PathBuf>::new());
}

/// Entries of other programs don't count.
#[test]
fn other_programs_are_not_lodestar() {
    let rig = Rig::new();
    let app = rig.appimage("Lodestar.AppImage");
    for (name, exec) in [("a.desktop", "/usr/bin/other"), ("lodestar-notes.desktop", "gedit lodestar.txt")] {
        rig.write(&rig.places.own, name, &format!("[Desktop Entry]\nExec={exec}\n"));
    }
    rig.write(&rig.places.own, "gone.desktop", "[Desktop Entry]\nStartupWMClass=lodestar\nHidden=true\n");
    assert_eq!(look(&rig.places, &app), State::Missing);
}

/// The AppImage moved: the entry starts it at its new place, with what the player changed kept.
/// Another copy started once leaves an entry that still works as it is.
#[test]
fn the_entry_follows_an_appimage_that_moved() {
    let rig = Rig::new();
    let (old, new) = (rig.appimage("Lodestar.AppImage"), rig.appimage("My Games/Lodestar 100%.AppImage"));
    assert!(!follow(&rig.places, &new).unwrap(), "no entry: none is made");
    assert!(rig.files().is_empty());
    rig.add(&old).unwrap();
    let text = rig.text();
    assert!(!follow(&rig.places, &new).unwrap(), "the other copy is still there");
    assert_eq!(rig.text(), text);
    std::fs::remove_file(&old).unwrap();
    // A menu editor's changes, field codes and a comment among them.
    let was = exec(old.to_str().unwrap());
    let edited = text.replacen(&format!("Exec={was} --desktop"), &format!("Exec=env A=1 {was} --tray %U"), 1);
    let edited = edited.replacen("Name=Lodestar", &format!("TryExec={}\nName=My games\n# mine", old.display()), 1);
    std::fs::write(rig.places.entry(), &edited).unwrap();
    assert!(follow(&rig.places, &new).unwrap());
    let now = exec(new.to_str().unwrap());
    let (from, to) = (old.display().to_string(), new.display().to_string());
    let line = |l: &str| if l.starts_with("Exec=") { l.replace(&was, &now) } else { l.replace(&from, &to) };
    let want: String = edited.split_inclusive('\n').map(line).collect();
    assert_eq!(rig.text(), want);
    assert_eq!(look(&rig.places, &new), State::Ours(new.clone()));
    assert!(!follow(&rig.places, &new).unwrap(), "once");
}

/// The player made the entry start something of their own: not Lodestar's to correct.
#[test]
fn an_entry_that_starts_something_else_now_is_not_followed() {
    let rig = Rig::new();
    let text = entry("/gone/L.AppImage").replacen("Exec=/gone/L.AppImage --desktop", "Exec=/home/a/my-script", 1);
    rig.write(&rig.places.own, FILE, &text);
    assert!(!follow(&rig.places, &rig.appimage("L.AppImage")).unwrap());
    assert_eq!(rig.text(), text);
}

/// A path that begins with the old one, or an editor's own quoting.
#[test]
fn only_the_whole_program_is_replaced() {
    let r = |v: &str| replace_program(v, "/a/L", "/b c/L");
    assert_eq!(r("/a/L.old --desktop"), None);
    assert_eq!(r("/a/L.old /a/L").as_deref(), Some("/a/L.old \"/b c/L\""));
    assert_eq!(r("\"/a/L\" --desktop").as_deref(), Some("\"/b c/L\" --desktop"));
    // To and from a path that `sh` has to start, also when an editor wrote it another way.
    let odd = replace_program("A \"/a/L\" --tray", "/a/L", "/5%/L").unwrap();
    assert_eq!(odd, format!("A {} --tray", exec("/5%/L")));
    // KDE's menu editor writes single quotes; field codes stay.
    let kde = r#"sh -c 'exec "$0" "$@"' /5%%/L --desktop %U"#;
    assert_eq!(replace_program(kde, "/5%/L", "/a/L").as_deref(), Some("/a/L --desktop %U"));
    assert_eq!(replace_program(kde, "/5%/L", "/6%/L"), Some(format!("{} --desktop %U", exec("/6%/L"))));
    let kde = "env 'A=1 2' '/My Games/L' --desktop";
    assert_eq!(replace_program(kde, "/My Games/L", "/a/L").as_deref(), Some("env \"A=1 2\" /a/L --desktop"));
    assert_eq!(r("/a/L 'not closed"), None);
}

/// The icons stay for another entry that shows them.
#[test]
fn icons_another_entry_shows_stay() {
    let rig = Rig::new();
    let app = rig.appimage("Lodestar.AppImage");
    rig.add(&app).unwrap();
    rig.write(&rig.places.own, "lodestar-controller.desktop", "[Desktop Entry]\nExec=x\nIcon=lodestar\n");
    rig.remove().unwrap();
    assert!(!rig.places.entry().exists());
    assert!(rig.places.hicolor.join("48x48/apps/lodestar.png").is_file());
}

/// Another program's icon under Lodestar's name stays, and the entry is added all the same.
#[test]
fn someone_elses_icon_stays() {
    let rig = Rig::new();
    let icon = rig.write(&rig.places.hicolor, "48x48/apps/lodestar.png", "theirs");
    assert!(!rig.add(&rig.appimage("Lodestar.AppImage")).unwrap(), "said so");
    assert!(rig.places.entry().is_file());
    rig.remove().unwrap();
    assert_eq!(rig.files(), [icon]);
}

/// It can't be written: said in words, and no icons are left without an entry.
#[test]
fn a_failure_leaves_nothing_behind() {
    let rig = Rig::new();
    // A file where the folder should be.
    let in_the_way = rig.write(rig.places.own.parent().unwrap(), "applications", "x");
    let e = rig.add(&rig.appimage("Lodestar.AppImage")).unwrap_err().to_string();
    assert!(e.contains(&format!("{} can't be written to (", in_the_way.display())), "{e}");
    assert_eq!(rig.files(), [in_the_way]);
    use std::os::unix::ffi::OsStrExt;
    let odd = Path::new(std::ffi::OsStr::from_bytes(b"/a/\xff.AppImage"));
    assert!(matches!(rig.add(odd), Err(Error::Path)));
}
