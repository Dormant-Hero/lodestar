//! Which program an itch game's folder is started with, for starting it without the itch app, and what speaks
//! against that. In itch's own order: the game's manifest (`.itch.toml`, its `[[actions]]`), what itch found
//! in the folder (the verdict's candidates), then a look into the folder.
//!
//! Only programs inside the game's folder count, and never through a link. Read-only.

use crate::addgame::{norm_name, programs};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

/// What was found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub programs: Programs,
    /// The game asks for the player's itch key (a manifest action's `scope`): only the app can give it that.
    pub key: bool,
    /// Its developer wants it in itch's sandbox (a manifest action's `sandbox`).
    pub sandbox: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Programs {
    #[default]
    None,
    One {
        path: PathBuf,
        args: Vec<String>,
    },
    /// Equally good ones, the likeliest first.
    Several(Vec<PathBuf>),
}

/// A manifest is a few lines; anything bigger isn't one.
const MANIFEST_MAX: u64 = 256 * 1024;
/// Programs whose scores (`programs::score`) are this close are equally good.
const CLOSE: i64 = 100;

struct Action {
    name: String,
    program: PathBuf,
    args: Vec<String>,
    key: bool,
    sandbox: bool,
}

/// The Windows program of the game called `name` in `dir`. `listed`: the programs itch found there, by their
/// paths in the folder; `chosen`: the one the player chose in the itch app (an action's name or such a path).
pub fn windows(dir: &Path, name: &str, listed: &[String], chosen: Option<&str>) -> Found {
    let actions = actions(dir);
    if !actions.is_empty() {
        let is = |a: &&Action, n: &str| a.name.eq_ignore_ascii_case(n);
        let one = chosen
            .and_then(|c| actions.iter().find(|a| is(a, c) || inside(dir, c).as_ref() == Some(&a.program)))
            .or_else(|| actions.iter().find(|a| is(a, "play")))
            .or(if actions.len() == 1 { actions.first() } else { None });
        return match one {
            Some(a) => Found {
                programs: Programs::One { path: a.program.clone(), args: a.args.clone() },
                key: a.key,
                sandbox: a.sandbox,
            },
            None => Found {
                programs: match actions.iter().map(|a| a.program.clone()).collect::<BTreeSet<_>>() {
                    // (Several ways to start the one program: the first, as the itch app lists them.)
                    all if all.len() == 1 => {
                        Programs::One { path: actions[0].program.clone(), args: actions[0].args.clone() }
                    }
                    all => Programs::Several(all.into_iter().collect()),
                },
                key: actions.iter().any(|a| a.key),
                sandbox: actions.iter().any(|a| a.sandbox),
            },
        };
    }
    let hit = |p: &str| programs::windows_hit(dir, &inside(dir, p)?);
    if let Some(h) = chosen.and_then(hit) {
        return Found { programs: Programs::One { path: h.path, args: vec![] }, ..Default::default() };
    }
    let mut hits: Vec<programs::Hit> = listed.iter().filter_map(|p| hit(p)).collect();
    if hits.is_empty() {
        hits = programs::shallowest_windows(dir);
    }
    Found { programs: best(dir, name, hits), ..Default::default() }
}

/// The manifest's actions that start a Windows program which is there.
fn actions(dir: &Path) -> Vec<Action> {
    let file = dir.join(".itch.toml");
    if !std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= MANIFEST_MAX) {
        return vec![];
    }
    let Some(t) = std::fs::read_to_string(&file).ok().and_then(|t| t.parse::<toml::Table>().ok()) else {
        log::info!("itch: a game's .itch.toml can't be read; looking for its program instead");
        return vec![];
    };
    let list = t.get("actions").and_then(|a| a.as_array()).map(Vec::as_slice).unwrap_or_default();
    let text = |a: &toml::Value, k: &str| a.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    list.iter()
        .filter(|a| matches!(text(a, "platform").as_str(), "" | "windows"))
        .filter_map(|a| {
            let args = a.get("args").and_then(|v| v.as_array()).map(Vec::as_slice).unwrap_or_default();
            Some(Action {
                name: text(a, "name"),
                program: inside(dir, &text(a, "path")).filter(|p| programs::is_windows_program(p))?,
                args: args.iter().filter_map(|v| v.as_str()).map(str::to_string).collect(),
                key: !text(a, "scope").is_empty(),
                sandbox: a.get("sandbox").and_then(|v| v.as_bool()).unwrap_or(false),
            })
        })
        .collect()
}

/// The file `rel` names in the game's folder: a real file, reached through no link, or None (a web address, a
/// folder, a way out of the game's folder).
fn inside(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel = rel.replace('\\', "/");
    let mut p = dir.to_path_buf();
    let mut last = None;
    for c in Path::new(&rel).components() {
        match c {
            Component::CurDir => continue,
            Component::Normal(n) => p.push(n),
            _ => return None,
        }
        last = Some(std::fs::symlink_metadata(&p).ok().filter(|m| m.is_dir() || m.is_file())?);
    }
    last.filter(|m| m.is_file()).map(|_| p)
}

/// The game's program among `hits`: the ones highest up in the folder, by their names and sizes. Of the same
/// program for 32 and 64 bits, the 64-bit one.
fn best(dir: &Path, name: &str, mut hits: Vec<programs::Hit>) -> Programs {
    let Some(top) = hits.iter().map(|h| h.depth).min() else { return Programs::None };
    hits.retain(|h| h.depth == top);
    let folder = dir.file_name().and_then(|s| s.to_str()).unwrap_or(name);
    let score = |h: &programs::Hit| programs::score(h, folder).max(programs::score(h, name));
    hits.sort_by(|a, b| score(b).cmp(&score(a)).then_with(|| a.path.cmp(&b.path)));
    let most = score(&hits[0]);
    hits.retain(|h| most - score(h) < CLOSE);
    let stem = |h: &programs::Hit| norm_name(&h.path.file_stem().unwrap_or_default().to_string_lossy());
    if hits.len() > 1 && hits.iter().all(|h| without_bits(&stem(h)) == without_bits(&stem(&hits[0]))) {
        // (`x86_64` is 64 bits.)
        let is64 = |h: &programs::Hit| stem(h).contains("64");
        let plain = |h: &programs::Hit| !["32", "86"].iter().any(|n| stem(h).contains(n));
        let of = |is: &dyn Fn(&programs::Hit) -> bool| match hits.iter().filter(|h| is(h)).collect::<Vec<_>>()[..] {
            [one] => Some(one.path.clone()),
            _ => None,
        };
        if let Some(path) = of(&is64).or_else(|| of(&plain)) {
            return Programs::One { path, args: vec![] };
        }
    }
    match hits.as_slice() {
        [h] => Programs::One { path: h.path.clone(), args: vec![] },
        _ => Programs::Several(hits.into_iter().map(|h| h.path).collect()),
    }
}

/// A program's name without what says how many bits it is for.
fn without_bits(stem: &str) -> String {
    let mut s = stem.to_string();
    for w in ["win32", "win64", "x8664", "amd64", "x86", "x64", "32bit", "64bit", "32", "64"] {
        s = s.replace(w, "");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A game's folder with these files, each of so many bytes.
    fn game(files: &[(&str, usize)]) -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("made-up-valley");
        for (f, n) in files {
            let p = dir.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, vec![b'M'; *n]).unwrap();
        }
        (t, dir)
    }
    fn found(dir: &Path) -> Programs {
        windows(dir, "Made-up Valley", &[], None).programs
    }
    fn one(dir: &Path, p: &str) -> Programs {
        Programs::One { path: dir.join(p), args: vec![] }
    }

    #[test]
    fn the_program_highest_up_is_the_games() {
        // An Unreal game: its own starter, the engine's programs, and thousands of files before it.
        let mut files: Vec<(String, usize)> = (0..600).map(|i| (format!("Engine/Content/{i}.uasset"), 1)).collect();
        files.extend(
            [
                ("Engine/Binaries/Win64/CrashReportClient.exe", 9000),
                ("Engine/Extras/Redist/en-us/UEPrereqSetup_x64.exe", 90_000),
                ("Valley.exe", 400),
                ("Valley/Binaries/Win64/Valley-Win64-Shipping.exe", 200_000),
            ]
            .map(|(f, n)| (f.to_string(), n)),
        );
        let files: Vec<(&str, usize)> = files.iter().map(|(f, n)| (f.as_str(), *n)).collect();
        let (_t, dir) = game(&files);
        assert_eq!(found(&dir), one(&dir, "Valley.exe"));
        // Unity's crash handler and an uninstaller are never it, and a folder around the game is no matter.
        let (_t, dir) =
            game(&[("v1/Valley.exe", 600), ("v1/UnityCrashHandler64.exe", 9000), ("v1/unins000.exe", 9000)]);
        assert_eq!(found(&dir), one(&dir, "v1/Valley.exe"));
        let (_t, dir) = game(&[("readme.txt", 5), ("setup.exe", 900)]);
        assert_eq!(found(&dir), Programs::None);
    }

    #[test]
    fn equally_good_programs_are_all_offered() {
        let (_t, dir) = game(&[("Alpha.exe", 1000), ("Beta.exe", 900)]);
        assert_eq!(found(&dir), Programs::Several(vec![dir.join("Alpha.exe"), dir.join("Beta.exe")]));
        // One named like the game is it; so is the 64-bit one of two.
        let (_t, dir) = game(&[("Alpha.exe", 9000), ("MadeUpValley.exe", 900)]);
        assert_eq!(found(&dir), one(&dir, "MadeUpValley.exe"));
        for (a, b) in [("Alpha_x86.exe", "Alpha_x64.exe"), ("Alpha32.exe", "Alpha.exe"), ("Alpha.exe", "Alpha64.exe")] {
            let (_t, dir) = game(&[(a, 1000), (b, 1000)]);
            assert_eq!(found(&dir), one(&dir, b), "{a} {b}");
        }
    }

    #[test]
    fn what_itch_found_and_what_the_player_chose_there_come_first() {
        let (_t, dir) = game(&[("Alpha.exe", 1000), ("Beta.exe", 1000), ("sub/Gamma.exe", 1000)]);
        let listed = ["sub/Gamma.exe".to_string()];
        assert_eq!(windows(&dir, "x", &listed, None).programs, one(&dir, "sub/Gamma.exe"));
        let two = ["Alpha.exe".to_string(), "Beta.exe".into(), "gone.exe".into()];
        assert_eq!(windows(&dir, "x", &two, Some("Beta.exe")).programs, one(&dir, "Beta.exe"));
        assert!(matches!(windows(&dir, "x", &two, Some("gone.exe")).programs, Programs::Several(v) if v.len() == 2));
        // Nothing it listed is there any more: the folder is looked through.
        let gone = ["old.exe".to_string()];
        assert!(matches!(windows(&dir, "x", &gone, None).programs, Programs::Several(v) if v.len() == 2));
        assert_eq!(windows(&dir, "x", &gone, Some("Beta.exe")).programs, one(&dir, "Beta.exe"));
    }

    #[test]
    fn the_games_manifest_decides() {
        let (_t, dir) = game(&[("Alpha.exe", 1000), ("tools/Editor.exe", 1000), ("Made-up Valley.exe", 1000)]);
        let manifest = |text: &str| {
            fs::write(dir.join(".itch.toml"), text).unwrap();
            windows(&dir, "Made-up Valley", &[], None)
        };
        let play = "[[actions]]\nname = \"play\"\npath = \"Alpha.exe\"\nargs = [\"--full\", \"a b\"]\n";
        let editor = "[[actions]]\nname = \"editor\"\npath = \"tools\\\\Editor.exe\"\nscope = \"profile:me\"\n";
        let f = manifest(&format!("{editor}{play}"));
        let args = vec!["--full".to_string(), "a b".into()];
        assert_eq!(f.programs, Programs::One { path: dir.join("Alpha.exe"), args });
        assert!(!f.key, "only the editor asks for it");
        let f = manifest(editor);
        assert_eq!(f.programs, one(&dir, "tools/Editor.exe"));
        assert!(f.key);
        let f = manifest(&format!("{}{editor}", play.replace("\"play\"", "\"story\"")));
        assert!(matches!(&f.programs, Programs::Several(v) if v.len() == 2) && f.key);
        let again = play.replace("\"play\"", "\"story\"");
        let f = manifest(&format!("{again}{}", again.replace("--full", "--window").replace("story", "other")));
        let args = vec!["--full".to_string(), "a b".into()];
        assert_eq!(f.programs, Programs::One { path: dir.join("Alpha.exe"), args }, "one program, two ways");
        manifest(&format!("{play}{editor}"));
        let by_name = windows(&dir, "x", &[], Some("editor"));
        assert_eq!(by_name.programs, one(&dir, "tools/Editor.exe"), "chosen in the itch app");
        assert!(manifest(&format!("{play}sandbox = true\n")).sandbox);
        // Web addresses, folders, other systems, ways out of the folder and broken files: as if not there.
        fs::write(dir.parent().unwrap().join("out.exe"), "MZ").unwrap();
        std::os::unix::fs::symlink(dir.parent().unwrap().join("out.exe"), dir.join("link.exe")).unwrap();
        for path in ["https://example.org/x.exe", "tools", "../out.exe", "/etc/passwd", "link.exe", "gone.exe", ""] {
            let f = manifest(&format!("[[actions]]\nname = \"play\"\npath = \"{path}\"\n"));
            assert_eq!(f.programs, one(&dir, "Made-up Valley.exe"), "{path}");
        }
        let f = manifest(&format!("{play}platform = \"linux\"\n"));
        assert_eq!(f.programs, one(&dir, "Made-up Valley.exe"));
        assert_eq!(manifest("[[actions\nname").programs, one(&dir, "Made-up Valley.exe"));
    }
}
