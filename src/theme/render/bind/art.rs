//! `art.*`: the selected game's pictures.

use super::*;

impl Binder<'_> {
    pub(super) fn art_value(&self, key: &str, out: &mut String) {
        let g = self.game;
        let art = |sel: fn(&Art) -> &Option<std::path::PathBuf>, out: &mut String| {
            if let Some(p) = g.and_then(|g| sel(&g.art).as_ref()) {
                out.push_str(&p.to_string_lossy());
            }
        };
        match key {
            "art.cover" => art(|a| &a.cover, out),
            "art.hero" => art(|a| &a.hero, out),
            "art.logo" => art(|a| &a.logo, out),
            "art.icon" => art(|a| &a.icon, out),
            "art.banner" => art(|a| &a.banner, out),
            _ => {}
        }
    }
}
