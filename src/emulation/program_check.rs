//! Does a program the user picked for an emulator (Locate…, Change program, Add emulator) look
//! like that emulator? A PKG extractor picked for shadPS4 starts nothing, and nothing said why.
//! The answer is only a warning: the pick is kept (a renamed AppImage or a fork is fine).

use super::defs::EmulatorDef;
use super::detect::{self, InstallKind};
use std::io::Read;
use std::path::Path;

/// Words in a file name that say it is a helper tool, not an emulator.
const TOOL_WORDS: &[&str] = &[
    "extractor",
    "extract",
    "unpacker",
    "unpack",
    "installer",
    "patcher",
    "converter",
    "dumper",
    "decrypter",
    "decryptor",
    "updater",
    "tool",
    "tools",
];

/// Why `kind` doesn't look like `def`, as the end of "This doesn't look like <emulator>: …"
/// (None: it does, or Lodestar can't tell).
pub fn mismatch(def: &EmulatorDef, kind: &InstallKind) -> Option<String> {
    let path = match kind {
        InstallKind::Flatpak { app_id } => {
            return match detect::identify(kind) {
                Some(d) if d.id == def.id => None,
                Some(d) => Some(format!("the Flatpak {app_id} is {}", d.name)),
                None => Some(format!("{app_id} isn't a Flatpak of {} Lodestar knows", def.name)),
            };
        }
        InstallKind::AppImage { path } | InstallKind::Binary { path } | InstallKind::Steam { path, .. } => path,
    };
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(w) = tool_word(&file) {
        return Some(format!("“{file}” sounds like a tool (“{w}”), not the emulator"));
    }
    if !is_program(path) {
        return Some(format!("“{file}” isn't a program"));
    }
    match detect::identify(kind) {
        Some(d) if d.id == def.id => None,
        Some(d) => Some(format!("“{file}” looks like {}", d.name)),
        None => Some(format!("Lodestar doesn't know “{file}” as a name of {}", def.name)),
    }
}

/// The word in a file name that says it is a helper tool ("ShadPs4Plus-PkgExtractor-1.1" →
/// "extractor"), not an emulator.
pub fn tool_word(file: &str) -> Option<String> {
    detect::name_words(file).into_iter().find(|w| TOOL_WORDS.contains(&w.as_str()))
}

/// The warning shown when a program is picked for `def` ([`mismatch`]).
pub fn warning(def: &EmulatorDef, kind: &InstallKind) -> Option<String> {
    let why = mismatch(def, kind)?;
    Some(format!(
        "This doesn't look like {}: {why}. It's used anyway; if games don't start, choose another program.",
        def.name
    ))
}

/// A Linux program (ELF, an AppImage is one too) or a script. Unreadable: not judged.
fn is_program(path: &Path) -> bool {
    let mut head = [0u8; 4];
    match std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)) {
        Ok(()) => head == *b"\x7fELF" || head.starts_with(b"#!"),
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emulation::defs;
    use crate::test_support::write_file;

    #[test]
    fn a_pkg_extractor_picked_for_shadps4_is_warned_about() {
        let tmp = tempfile::tempdir().unwrap();
        let shadps4 = defs::by_id("shadps4").unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let p = tmp.path().join(name);
            write_file(&p, bytes);
            if name.ends_with(".AppImage") {
                InstallKind::AppImage { path: p }
            } else {
                InstallKind::Binary { path: p }
            }
        };
        // The owner's pick: its name matches shadPS4's AppImages, its words say it's a tool.
        let w = warning(shadps4, &file("ShadPs4Plus-PkgExtractor-1.1-linux.AppImage", b"\x7fELF")).unwrap();
        assert_eq!(
            w,
            "This doesn't look like shadPS4: “ShadPs4Plus-PkgExtractor-1.1-linux.AppImage” sounds like a tool \
             (“extractor”), not the emulator. It's used anyway; if games don't start, choose another program."
        );
        // shadPS4 itself, its launcher, an older build: fine.
        for name in ["Shadps4-sdl.AppImage", "shadPS4QtLauncher-qt.AppImage", "Shadps4-qt.AppImage", "shadps4"] {
            assert_eq!(mismatch(shadps4, &file(name, b"\x7fELF")), None, "{name}");
        }
        // Another emulator, a name nothing knows, a file that isn't a program.
        assert_eq!(
            mismatch(shadps4, &file("rpcs3-v0.0.43_linux64.AppImage", b"\x7fELF")).as_deref(),
            Some("“rpcs3-v0.0.43_linux64.AppImage” looks like RPCS3")
        );
        assert_eq!(
            mismatch(shadps4, &file("ps4emu", b"#!/bin/sh\n")).as_deref(),
            Some("Lodestar doesn't know “ps4emu” as a name of shadPS4")
        );
        assert_eq!(
            mismatch(shadps4, &file("shadps4.zip", b"PK\x03\x04")).as_deref(),
            Some("“shadps4.zip” isn't a program")
        );
    }

    #[test]
    fn flatpaks_are_checked_by_their_id() {
        let pcsx2 = defs::by_id("pcsx2").unwrap();
        let fp = |id: &str| InstallKind::Flatpak { app_id: id.into() };
        assert_eq!(mismatch(pcsx2, &fp("net.pcsx2.PCSX2")), None);
        assert_eq!(
            mismatch(pcsx2, &fp("org.duckstation.DuckStation")).as_deref(),
            Some("the Flatpak org.duckstation.DuckStation is DuckStation")
        );
        assert!(mismatch(pcsx2, &fp("org.example.Editor")).is_some());
    }
}
