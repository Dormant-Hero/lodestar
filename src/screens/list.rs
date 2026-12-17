//! The connected screens for the pickers: connector names and EDID models from
//! `/sys/class/drm`, numbered by KDE's own priority order (`kwinoutputconfig.json`, what
//! Display Configuration shows: 1 is the primary screen), joined with winit's monitors (their
//! index places a window, their size is the current mode).

use crate::game_options::caps::{self, ProbeRoots, SysScreen};

/// One connected screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screen {
    /// Connector name ("DP-2"), as KWin and winit call it.
    pub output: String,
    /// "ASUS XG27AQDMG" from the EDID; empty when unknown.
    pub model: String,
    /// KWin-style EDID identifier (`caps::edid_identifier`).
    pub id: Option<String>,
    /// KDE's number (priority, 1 = primary), else in reading order from 1.
    pub number: u32,
    /// Pixels: the current mode, else the preferred one.
    pub size: Option<(u32, u32)>,
    /// winit's monitor index (`ViewportBuilder::with_monitor`); None when winit doesn't list it.
    pub index: Option<usize>,
    /// Top-left corner in the desktop's layout, when known.
    pub position: Option<(i32, i32)>,
}

impl Screen {
    /// "1 · ASUS XG27AQDMG (DP-2), 2560×1440".
    pub fn label(&self) -> String {
        let name =
            if self.model.is_empty() { self.output.clone() } else { format!("{} ({})", self.model, self.output) };
        match self.size {
            Some((w, h)) => format!("{} · {name}, {w}×{h}", self.number),
            None => format!("{} · {name}", self.number),
        }
    }
}

/// One of winit's monitors.
#[derive(Clone, Debug, PartialEq)]
pub struct Live {
    pub index: usize,
    pub name: Option<String>,
    pub size: (u32, u32),
    pub position: (i32, i32),
}

/// The connected screens, numbered and in number order: winit's monitors (when it lists any)
/// with the model read from the matching connector, else the connectors alone.
pub fn screens(r: &ProbeRoots, live: &[Live]) -> Vec<Screen> {
    let sys = caps::connected_screens(r);
    let kde = std::fs::read(r.config_home().join("kwinoutputconfig.json")).ok();
    join(&sys, live, kde.as_deref())
}

/// [`screens`] from what was read.
pub fn join(sys: &[SysScreen], live: &[Live], kwin_config: Option<&[u8]>) -> Vec<Screen> {
    let from_sys = |s: &SysScreen| Screen {
        output: s.name.clone(),
        model: s.edid.as_deref().map(edid_model).unwrap_or_default(),
        id: s.edid.as_deref().and_then(caps::edid_identifier),
        size: s.mode,
        ..Default::default()
    };
    let mut out: Vec<Screen> = if live.is_empty() {
        sys.iter().map(from_sys).collect()
    } else {
        // A monitor winit lists more than once (under the same connector name, which is one
        // output to KWin) counts once, at its first index: that index places a window there.
        let mut named: Vec<&str> = vec![];
        live.iter()
            .filter(|l| match l.name.as_deref() {
                Some(n) if named.contains(&n) => false,
                Some(n) => {
                    named.push(n);
                    true
                }
                None => true,
            })
            .map(|l| {
                let name = l.name.clone().unwrap_or_else(|| format!("Screen {}", l.index + 1));
                let base = sys.iter().find(|s| s.name == name).map(from_sys).unwrap_or_default();
                Screen { output: name, size: Some(l.size), index: Some(l.index), position: Some(l.position), ..base }
            })
            .collect()
    };
    let kde = kwin_config.and_then(|t| kde_priorities(t, &out));
    number(&mut out, kde);
    out
}

/// Number the screens: by KDE's priorities when it has them for exactly these screens, else in
/// reading order (top to bottom, left to right, then by name). Sorted by number.
fn number(screens: &mut [Screen], kde: Option<Vec<u32>>) {
    let mut order: Vec<usize> = (0..screens.len()).collect();
    match kde {
        Some(p) => order.sort_by_key(|&i| (p[i], screens[i].output.clone())),
        None => order.sort_by_key(|&i| {
            let (x, y) = screens[i].position.unwrap_or((i32::MAX, i32::MAX));
            (y, x, screens[i].output.clone())
        }),
    }
    for (n, i) in order.into_iter().enumerate() {
        screens[i].number = n as u32 + 1;
    }
    screens.sort_by_key(|s| s.number);
}

/// KDE's priority of each screen (same order as `screens`) from `kwinoutputconfig.json`: the last
/// saved setup whose enabled outputs are exactly these screens (by connector, and by EDID where
/// both know it). None when no setup fits.
fn kde_priorities(text: &[u8], screens: &[Screen]) -> Option<Vec<u32>> {
    let v: serde_json::Value = serde_json::from_slice(text).ok()?;
    let section = |name: &str| -> Vec<serde_json::Value> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter(|s| s.get("name").and_then(|n| n.as_str()) == Some(name))
            .filter_map(|s| s.get("data")?.as_array().cloned())
            .flatten()
            .collect()
    };
    let outputs = section("outputs");
    let fits = |idx: usize, s: &Screen| {
        let Some(o) = outputs.get(idx) else { return false };
        let same_port = o.get("connectorName").and_then(|n| n.as_str()) == Some(s.output.as_str());
        let kwin_id = o.get("edidIdentifier").and_then(|n| n.as_str());
        same_port && kwin_id.zip(s.id.as_deref()).is_none_or(|(k, id)| caps::edid_id_matches(k, id))
    };
    section("setups").iter().rev().find_map(|setup| {
        let enabled: Vec<(usize, u32)> = setup
            .get("outputs")?
            .as_array()?
            .iter()
            .filter(|o| o.get("enabled").and_then(|e| e.as_bool()) == Some(true))
            .filter_map(|o| Some((o.get("outputIndex")?.as_u64()? as usize, o.get("priority")?.as_u64()? as u32)))
            .collect();
        if enabled.len() != screens.len() {
            return None;
        }
        screens.iter().map(|s| enabled.iter().find(|(idx, _)| fits(*idx, s)).map(|(_, p)| *p)).collect()
    })
}

/// The monitor's name from its EDID: the maker (by its PNP id, when it is a well-known one) and
/// the display name descriptor ("ASUS XG27AQDMG"). Empty when the EDID has no name.
pub fn edid_model(e: &[u8]) -> String {
    if e.len() < 128 {
        return String::new();
    }
    let model = (0..4)
        .map(|i| &e[54 + 18 * i..72 + 18 * i])
        .find(|d| d[..3] == [0, 0, 0] && d[3] == 0xfc)
        .map(|d| {
            let text: String = d[5..].iter().take_while(|&&b| b != 0x0a && b != 0).map(|&b| b as char).collect();
            text.trim().to_string()
        })
        .unwrap_or_default();
    if model.is_empty() {
        return model;
    }
    let pnp = caps::edid_identifier(e).and_then(|id| id.split(' ').next().map(str::to_string)).unwrap_or_default();
    match maker(&pnp) {
        Some(m) if !model.to_ascii_lowercase().starts_with(&m.to_ascii_lowercase()) => format!("{m} {model}"),
        _ => model,
    }
}

/// Well-known monitor makers by EDID PNP id.
fn maker(pnp: &str) -> Option<&'static str> {
    Some(match pnp {
        "AAC" | "ACR" => "Acer",
        "AOC" => "AOC",
        "AUS" => "ASUS",
        "BNQ" => "BenQ",
        "DEL" => "Dell",
        "ENC" => "EIZO",
        "GBT" => "Gigabyte",
        "GSM" => "LG",
        "HPN" | "HWP" => "HP",
        "IVM" => "iiyama",
        "LEN" => "Lenovo",
        "MSI" => "MSI",
        "NEC" => "NEC",
        "PHL" => "Philips",
        "SAM" | "SEC" => "Samsung",
        "SNY" => "Sony",
        "VSC" => "ViewSonic",
        _ => return None,
    })
}
