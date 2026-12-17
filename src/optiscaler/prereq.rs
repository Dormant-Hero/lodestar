//! What FSR 4 through OptiScaler needs on Linux (OptiScaler's wiki: an AMD RDNA 2 or newer GPU,
//! Mesa 25.2 or newer, and a Proton that can upgrade to FSR 4: GE-Proton 10-4+, proton-cachyos
//! 10.0-20250623+, Proton-EM 10.0-2D+ or Proton Experimental's Bleeding Edge). Lodestar only
//! says what is missing; it never changes the player's Proton or drivers.

use crate::game_options::{Gpu, OptionState};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Ok(String),
    Missing(String),
    /// Lodestar can't tell; the text says what to check.
    Unknown(String),
}

impl Status {
    pub fn text(&self) -> &str {
        match self {
            Status::Ok(s) | Status::Missing(s) | Status::Unknown(s) => s,
        }
    }
    pub fn is_missing(&self) -> bool {
        matches!(self, Status::Missing(_))
    }
}

/// The three checks, in the order they are shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fsr4 {
    pub gpu: Status,
    pub mesa: Status,
    pub proton: Status,
}

impl Fsr4 {
    pub fn all(&self) -> [(&'static str, &Status); 3] {
        [("Graphics card", &self.gpu), ("Mesa driver", &self.mesa), ("Proton", &self.proton)]
    }
    pub fn ready(&self) -> bool {
        self.all().iter().all(|(_, s)| !s.is_missing())
    }
}

/// The GPU games render on (`render`), or any GPU when Lodestar doesn't know which.
pub fn gpu(render: Option<&Gpu>, all: &[Gpu]) -> Status {
    let generation = |g: &Gpu| match (g.vendor, g.gc_ip) {
        (0x1002, Some((12, _))) => Some("RDNA 4"),
        (0x1002, Some((11, _))) => Some("RDNA 3"),
        (0x1002, Some((10, m))) if m >= 3 => Some("RDNA 2"),
        _ => None,
    };
    if all.is_empty() {
        return Status::Unknown(
            "Lodestar couldn't see the graphics card. FSR 4 needs an AMD Radeon RX 6000 or newer.".into(),
        );
    }
    let g = render.or_else(|| all.iter().find(|g| generation(g).is_some()));
    match g.and_then(|g| generation(g).map(|n| (g, n))) {
        Some((_, "RDNA 2")) => Status::Ok("AMD RDNA 2 (FSR 4 runs, more slowly than on newer cards)".into()),
        Some((_, n)) => Status::Ok(format!("AMD {n}")),
        None => Status::Missing("FSR 4 needs an AMD Radeon RX 6000 or newer graphics card.".into()),
    }
}

/// The Mesa version found (25.2 or newer passes).
pub fn mesa(found: Option<(u32, u32)>) -> Status {
    match found {
        Some((a, b)) if (a, b) >= (25, 2) => Status::Ok(format!("Mesa {a}.{b}")),
        Some((a, b)) => Status::Missing(format!(
            "FSR 4 needs Mesa 25.2 or newer; this system has Mesa {a}.{b}. Update the system's graphics drivers."
        )),
        None => Status::Unknown("Lodestar couldn't tell the Mesa version. FSR 4 needs Mesa 25.2 or newer.".into()),
    }
}

/// From the game's launch: whether its Proton can switch FSR 4 on (the FSR 4 upgrade option's
/// own check). Steam picks the Proton of a Steam game itself.
pub fn proton(steam: bool, fsr4_option: Option<&OptionState>) -> Status {
    const WHICH: &str = "GE-Proton 10-4 or newer, proton-cachyos, Proton-EM or Proton Experimental (Bleeding Edge)";
    if steam {
        return Status::Unknown(format!(
            "Steam chooses this game's Proton: pick {WHICH} in the game's Steam properties."
        ));
    }
    match fsr4_option {
        Some(OptionState::Unavailable(why)) => Status::Missing(format!("{why} FSR 4 needs {WHICH}.")),
        Some(OptionState::NotApplicable) => Status::Missing("This game doesn't run through Proton here.".into()),
        _ => Status::Ok("The game's Proton can switch FSR 4 on".into()),
    }
}

/// The Mesa version of the RADV Vulkan driver on this system (read once from the driver file
/// its Vulkan ICD names).
pub fn mesa_version() -> Option<(u32, u32)> {
    static V: std::sync::OnceLock<Option<(u32, u32)>> = std::sync::OnceLock::new();
    *V.get_or_init(|| radv_library().and_then(|p| std::fs::read(p).ok()).and_then(|b| mesa_in(&b)))
}

fn radv_library() -> Option<PathBuf> {
    for dir in ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d", "/usr/local/share/vulkan/icd.d"] {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !(name.starts_with("radeon_icd") && name.ends_with(".json")) || name.contains("i686") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            let Some(lib) = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v["ICD"]["library_path"].as_str().map(PathBuf::from))
            else {
                continue;
            };
            if lib.is_absolute() {
                if lib.is_file() {
                    return Some(lib);
                }
                continue;
            }
            for base in ["/usr/lib", "/usr/lib64", "/usr/lib/x86_64-linux-gnu"] {
                let p = PathBuf::from(base).join(&lib);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// The first `Mesa <major>.<minor>` in a driver file.
fn mesa_in(bytes: &[u8]) -> Option<(u32, u32)> {
    let pat = b"Mesa ";
    let mut i = 0;
    while let Some(off) = bytes[i..].windows(pat.len()).position(|w| w == pat) {
        let at = i + off + pat.len();
        let rest = &bytes[at..bytes.len().min(at + 12)];
        let s: String = rest.iter().take_while(|c| c.is_ascii_digit() || **c == b'.').map(|c| *c as char).collect();
        let mut parts = s.split('.');
        if let (Some(Ok(a)), Some(Ok(b))) = (parts.next().map(str::parse), parts.next().map(str::parse))
            && (10..100).contains(&a)
        {
            return Some((a, b));
        }
        i = at;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amd(gc: (u8, u8)) -> Gpu {
        Gpu { vendor: 0x1002, gc_ip: Some(gc), ..Default::default() }
    }

    #[test]
    fn gpu_generations() {
        assert_eq!(gpu(None, &[amd((12, 0))]), Status::Ok("AMD RDNA 4".into()));
        assert!(matches!(gpu(None, &[amd((10, 3))]), Status::Ok(_)));
        assert!(gpu(None, &[amd((10, 1))]).is_missing());
        let nv = Gpu { vendor: 0x10de, ..Default::default() };
        assert!(gpu(Some(&nv), &[nv.clone(), amd((11, 0))]).is_missing(), "games render on the NVIDIA card");
        assert!(matches!(gpu(None, &[]), Status::Unknown(_)));
    }

    #[test]
    fn mesa_versions() {
        assert_eq!(mesa_in(b"\0\0Mesa 25.2.4-arch1.1\0"), Some((25, 2)));
        assert_eq!(mesa_in(b"Mesa driver Mesa 24.0.9"), Some((24, 0)));
        assert_eq!(mesa_in(b"nothing"), None);
        assert!(matches!(mesa(Some((25, 3))), Status::Ok(_)));
        assert!(mesa(Some((25, 1))).is_missing());
        assert!(matches!(mesa(None), Status::Unknown(_)));
    }

    #[test]
    fn proton_states() {
        assert!(matches!(proton(true, None), Status::Unknown(_)));
        assert!(proton(false, Some(&OptionState::Unavailable("Not supported by Proton 9.".into()))).is_missing());
        assert!(matches!(proton(false, Some(&OptionState::Applied)), Status::Ok(_)));
    }
}
