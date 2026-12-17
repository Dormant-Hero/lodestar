//! Looking at a game before OptiScaler goes in: which folder holds its main program, what the
//! program is (64-bit? DirectX 11, 12 or Vulkan?), which file name OptiScaler can take there,
//! and whether the game ships an anti-cheat.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

// ---- the program's header ------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    Dx12,
    Dx11,
    Vulkan,
    /// Only `dxgi.dll` is imported: DirectX 11 or 12, loaded at run time.
    Dxgi,
    /// Nothing tells (the game loads its graphics library itself).
    Unknown,
}

impl Api {
    pub fn label(self) -> &'static str {
        match self {
            Api::Dx12 => "DirectX 12",
            Api::Dx11 => "DirectX 11",
            Api::Vulkan => "Vulkan",
            Api::Dxgi => "DirectX 11 or 12",
            Api::Unknown => "not known",
        }
    }
}

/// What a Windows program's header says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExeInfo {
    pub bits64: bool,
    /// Imported libraries, lower case.
    pub imports: Vec<String>,
    pub api: Api,
}

const MAX_SECTIONS: usize = 96;
const MAX_IMPORTS: usize = 512;

/// Read a Windows program's header and import table. None when it isn't a Windows program.
pub fn read_exe(path: &Path) -> Option<ExeInfo> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut dos = [0u8; 64];
    f.read_exact(&mut dos).ok()?;
    if &dos[..2] != b"MZ" {
        return None;
    }
    let pe = u32::from_le_bytes(dos[60..64].try_into().ok()?) as u64;
    if pe > 16 * 1024 * 1024 {
        return None;
    }
    f.seek(SeekFrom::Start(pe)).ok()?;
    let mut head = [0u8; 24];
    f.read_exact(&mut head).ok()?;
    if &head[..4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes([head[4], head[5]]);
    let sections = u16::from_le_bytes([head[6], head[7]]) as usize;
    let opt_size = u16::from_le_bytes([head[20], head[21]]) as usize;
    let mut opt = vec![0u8; opt_size.min(4096)];
    f.read_exact(&mut opt).ok()?;
    let magic = u16::from_le_bytes(opt.get(..2)?.try_into().ok()?);
    let bits64 = magic == 0x20b || machine == 0x8664;
    // The import table's place: data directory 1, after 96 (PE32) or 112 (PE32+) bytes.
    let dd = if magic == 0x20b { 112 } else { 96 };
    let rd = |o: usize| opt.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let import_rva = rd(dd + 8).unwrap_or(0);
    // Section table, to turn addresses into file offsets: right after the whole optional header
    // (which may be longer than the part read above).
    f.seek(SeekFrom::Start(pe + 24 + opt_size as u64)).ok()?;
    let mut secs = vec![];
    for _ in 0..sections.min(MAX_SECTIONS) {
        let mut s = [0u8; 40];
        f.read_exact(&mut s).ok()?;
        let u = |o: usize| u32::from_le_bytes(s[o..o + 4].try_into().unwrap());
        // (virtual address, virtual size, raw size, raw offset)
        secs.push((u(12), u(8).max(u(16)), u(16), u(20)));
    }
    let to_off = |rva: u32| {
        secs.iter().find(|(va, vs, _, _)| rva >= *va && rva < va + vs).map(|(va, _, _, raw)| (rva - va + raw) as u64)
    };
    let mut imports = vec![];
    if import_rva != 0
        && let Some(mut off) = to_off(import_rva)
    {
        for _ in 0..MAX_IMPORTS {
            let mut d = [0u8; 20];
            if f.seek(SeekFrom::Start(off)).is_err() || f.read_exact(&mut d).is_err() {
                break;
            }
            if d.iter().all(|b| *b == 0) {
                break;
            }
            let name_rva = u32::from_le_bytes(d[12..16].try_into().unwrap());
            if let Some(n_off) = to_off(name_rva) {
                let mut buf = [0u8; 64];
                if f.seek(SeekFrom::Start(n_off)).is_ok() && f.read(&mut buf).is_ok() {
                    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
                    imports.push(String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase());
                }
            }
            off += 20;
        }
    }
    let has = |n: &str| imports.iter().any(|i| i == n);
    let api = if has("d3d12.dll") {
        Api::Dx12
    } else if has("d3d11.dll") {
        Api::Dx11
    } else if has("vulkan-1.dll") {
        Api::Vulkan
    } else if has("dxgi.dll") {
        Api::Dxgi
    } else {
        Api::Unknown
    };
    Some(ExeInfo { bits64, imports, api })
}

// ---- the main program ----------------------------------------------------------------------

/// A program in the game's folder that may be the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub exe: PathBuf,
    pub size: u64,
    /// The launch names it, or it is an Unreal Engine game's `-Shipping` program.
    pub sure: bool,
}

/// Folders that hold installers, runtimes and anti-cheat, never the game.
const SKIP_DIRS: &[&str] = &[
    "_commonredist",
    "commonredist",
    "redist",
    "redistributables",
    "directx",
    "dotnet",
    "vcredist",
    "support",
    "__installer",
    "installers",
    "easyanticheat",
    "battleye",
    "engine",
    "crashreportclient",
    "steamworks shared",
];
/// Words in a program's name that mean it isn't the game.
const NOT_GAME: &[&str] = &[
    "unins",
    "setup",
    "install",
    "crash",
    "report",
    "redist",
    "vc_",
    "dxsetup",
    "dotnet",
    "prereq",
    "helper",
    "easyanticheat",
    "start_protected_game",
    "beservice",
    "cef",
    "webhelper",
    "qtwebengine",
    "updater",
    "uploader",
    "server",
];

/// Programs in `root` (a few folders deep) that may be the game, best first. `named` is a
/// program the launch command names, put first when it is inside `root`.
pub fn candidates(root: &Path, named: Option<&Path>) -> Vec<Candidate> {
    let mut out = vec![];
    walk(root, 0, &mut out, &mut 0);
    for c in out.iter_mut() {
        let n = c.exe.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        c.sure = n.ends_with("-shipping.exe");
    }
    if let Some(named) = named
        && named.starts_with(root)
    {
        match out.iter().position(|c| c.exe == named) {
            Some(i) => out[i].sure = true,
            None => {
                if let Ok(m) = std::fs::metadata(named) {
                    out.push(Candidate { exe: named.to_path_buf(), size: m.len(), sure: true });
                }
            }
        }
        // The launch's own program first, then UE's `-Shipping` programs, then by size.
        out.sort_by_key(|c| (c.exe != named, !c.sure, std::cmp::Reverse(c.size)));
    } else {
        out.sort_by_key(|c| (!c.sure, std::cmp::Reverse(c.size)));
    }
    out
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<Candidate>, seen: &mut usize) {
    if depth > 6 || *seen > 20_000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        *seen += 1;
        let Ok(ft) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().to_lowercase();
        if ft.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) {
                walk(&e.path(), depth + 1, out, seen);
            }
        } else if ft.is_file() && name.ends_with(".exe") && !NOT_GAME.iter().any(|w| name.contains(w)) {
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            if size >= 64 * 1024 {
                out.push(Candidate { exe: e.path(), size, sure: false });
            }
        }
    }
}

/// The `.exe` a launch command names (a direct program, or the program `wine` / `proton run` /
/// `umu-run` is given).
pub fn named_exe(program: &str, args: &[String]) -> Option<PathBuf> {
    std::iter::once(program)
        .chain(args.iter().map(String::as_str))
        .find(|w| w.to_ascii_lowercase().ends_with(".exe") && w.starts_with('/'))
        .map(PathBuf::from)
}

// ---- the name OptiScaler takes -------------------------------------------------------------

/// Names a game loads OptiScaler under, in OptiScaler's own order of preference (`d3d12.dll`
/// is left out: it stands in for a library the game itself loads, and is for the player to
/// choose when the wiki says so).
pub const DLL_NAMES: &[&str] = &["dxgi.dll", "winmm.dll", "dbghelp.dll", "version.dll", "wininet.dll", "winhttp.dll"];

/// The first name no file in `folder` has (in any case): OptiScaler never takes the place of a
/// library the game or another mod (ReShade …) put there.
pub fn free_dll_name(folder: &Path) -> Option<&'static str> {
    let taken: Vec<String> = std::fs::read_dir(folder)
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect())
        .unwrap_or_default();
    DLL_NAMES.iter().copied().find(|n| !taken.iter().any(|t| t == n))
}

/// OptiScaler is already in `folder` (put there by hand or by another program): its settings
/// file or its own DLL under its own name.
pub fn has_optiscaler(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|rd| {
        rd.flatten().any(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n == "optiscaler.ini" || n == "optiscaler.dll"
        })
    })
}

// ---- anti-cheat ----------------------------------------------------------------------------

/// Anti-cheat systems found by their files or folders (a few folders deep). An empty answer
/// doesn't mean the game has none: Valve's VAC, for one, leaves nothing to find.
pub fn anti_cheat(root: &Path) -> Vec<&'static str> {
    let mut found = vec![];
    scan_ac(root, 0, &mut found, &mut 0);
    found.sort();
    found.dedup();
    found
}

/// (name in lower case, whether it must be the whole name or only its start, anti-cheat)
const AC_SIGNS: &[(&str, bool, &str)] = &[
    ("easyanticheat", false, "Easy Anti-Cheat"),
    ("start_protected_game.exe", true, "Easy Anti-Cheat"),
    ("battleye", true, "BattlEye"),
    ("beclient_x64.dll", true, "BattlEye"),
    ("beservice", false, "BattlEye"),
    ("vgk.sys", true, "Riot Vanguard"),
    ("xigncode", false, "XIGNCODE3"),
    ("gameguard", false, "nProtect GameGuard"),
    ("equ8", false, "EQU8"),
    ("mhyprot", false, "miHoYo anti-cheat"),
    ("ace-base", false, "Anti-Cheat Expert"),
    ("pnkbstr", false, "PunkBuster"),
    ("punkbuster", false, "PunkBuster"),
    ("eac_launcher", false, "Easy Anti-Cheat"),
];

fn scan_ac(dir: &Path, depth: usize, found: &mut Vec<&'static str>, seen: &mut usize) {
    if depth > 4 || *seen > 20_000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        *seen += 1;
        let name = e.file_name().to_string_lossy().to_lowercase();
        for (sign, whole, ac) in AC_SIGNS {
            if if *whole { name == *sign } else { name.starts_with(sign) } {
                found.push(ac);
            }
        }
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            scan_ac(&e.path(), depth + 1, found, seen);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal 64-bit (or 32-bit) Windows program importing `dlls`.
    pub(crate) fn fake_exe(bits64: bool, dlls: &[&str]) -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        b[0] = b'M';
        b[1] = b'Z';
        b[60..64].copy_from_slice(&0x80u32.to_le_bytes());
        let pe = 0x80;
        b[pe..pe + 4].copy_from_slice(b"PE\0\0");
        let machine: u16 = if bits64 { 0x8664 } else { 0x14c };
        b[pe + 4..pe + 6].copy_from_slice(&machine.to_le_bytes());
        b[pe + 6..pe + 8].copy_from_slice(&1u16.to_le_bytes());
        let opt_size: u16 = if bits64 { 240 } else { 224 };
        b[pe + 20..pe + 22].copy_from_slice(&opt_size.to_le_bytes());
        let opt = pe + 24;
        b[opt..opt + 2].copy_from_slice(&(if bits64 { 0x20bu16 } else { 0x10b }).to_le_bytes());
        let dd = opt + if bits64 { 112 } else { 96 };
        // One section at RVA 0x1000, file offset 0x200, 0x200 long; imports at its start.
        b[dd + 8..dd + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        let sec = opt + opt_size as usize;
        b[sec + 8..sec + 12].copy_from_slice(&0x200u32.to_le_bytes());
        b[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        b[sec + 16..sec + 20].copy_from_slice(&0x200u32.to_le_bytes());
        b[sec + 20..sec + 24].copy_from_slice(&0x200u32.to_le_bytes());
        // Descriptors, then the names after them.
        let names_at = 0x200 + 20 * (dlls.len() + 1);
        let mut n = names_at;
        for (i, d) in dlls.iter().enumerate() {
            let desc = 0x200 + 20 * i;
            let rva = 0x1000 + (n - 0x200) as u32;
            b[desc + 12..desc + 16].copy_from_slice(&rva.to_le_bytes());
            b[n..n + d.len()].copy_from_slice(d.as_bytes());
            n += d.len() + 1;
        }
        b.resize(0x10000 + 0x400, 0);
        b
    }

    #[test]
    fn reads_the_graphics_library_and_bits() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("g.exe");
        std::fs::write(&p, fake_exe(true, &["KERNEL32.dll", "D3D12.dll", "dxgi.dll"])).unwrap();
        let i = read_exe(&p).unwrap();
        assert!(i.bits64);
        assert_eq!(i.api, Api::Dx12);
        assert_eq!(i.imports, ["kernel32.dll", "d3d12.dll", "dxgi.dll"]);
        std::fs::write(&p, fake_exe(false, &["d3d11.dll"])).unwrap();
        let i = read_exe(&p).unwrap();
        assert!(!i.bits64);
        assert_eq!(i.api, Api::Dx11);
        std::fs::write(&p, fake_exe(true, &["vulkan-1.dll"])).unwrap();
        assert_eq!(read_exe(&p).unwrap().api, Api::Vulkan);
        std::fs::write(&p, b"#!/bin/sh\n").unwrap();
        assert!(read_exe(&p).is_none());
    }

    #[test]
    fn finds_the_game_and_skips_installers_and_unreal_helpers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let put = |rel: &str, size: usize| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, vec![0u8; size]).unwrap();
        };
        put("Game/Binaries/Win64/Game-Win64-Shipping.exe", 200_000);
        put("Game.exe", 100_000);
        put("Engine/Binaries/Win64/CrashReportClient.exe", 900_000);
        put("_CommonRedist/vcredist/vc_redist.x64.exe", 900_000);
        put("unins000.exe", 900_000);
        let c = candidates(root, None);
        let names: Vec<_> = c.iter().map(|c| c.exe.strip_prefix(root).unwrap().to_path_buf()).collect();
        assert_eq!(names, [PathBuf::from("Game/Binaries/Win64/Game-Win64-Shipping.exe"), PathBuf::from("Game.exe")]);
        assert!(c[0].sure && !c[1].sure);
        // The launch's own program comes first.
        let c = candidates(root, Some(&root.join("Game.exe")));
        assert_eq!(c[0].exe, root.join("Game.exe"));
        assert!(c[0].sure);
    }

    #[test]
    fn the_launch_names_its_program() {
        let args = vec!["run".to_string(), "/games/G/bin/G.EXE".to_string(), "-dx12".to_string()];
        assert_eq!(named_exe("/x/proton", &args), Some(PathBuf::from("/games/G/bin/G.EXE")));
        assert_eq!(named_exe("steam", &[]), None);
    }

    #[test]
    fn takes_a_free_name_never_another_mods() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(free_dll_name(dir.path()), Some("dxgi.dll"));
        std::fs::write(dir.path().join("DXGI.dll"), b"reshade").unwrap();
        assert_eq!(free_dll_name(dir.path()), Some("winmm.dll"));
    }

    #[test]
    fn finds_anti_cheat_by_its_files() {
        let dir = tempfile::tempdir().unwrap();
        assert!(anti_cheat(dir.path()).is_empty());
        std::fs::create_dir_all(dir.path().join("EasyAntiCheat")).unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        std::fs::write(dir.path().join("bin/BEClient_x64.dll"), b"").unwrap();
        assert_eq!(anti_cheat(dir.path()), ["BattlEye", "Easy Anti-Cheat"]);
    }
}
