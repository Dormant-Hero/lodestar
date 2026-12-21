use super::*;

/// Visible pixels of a rendered icon.
fn opaque(px: &[u8]) -> usize {
    px.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count()
}

#[test]
fn renders() {
    let px = render(64).unwrap();
    assert_eq!(px.len(), 64 * 64 * 4);
    assert!(px.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
}

/// Every built-in icon draws at the sizes the taskbar, the menu and the window use.
#[test]
fn every_builtin_renders_at_16_32_and_256() {
    for b in BUILTINS {
        for size in [16u32, 32, 256] {
            let px = Art::Builtin(b).render(size).unwrap_or_else(|| panic!("{} at {size}", b.id));
            assert_eq!(px.len(), (size * size * 4) as usize, "{} at {size}", b.id);
            // Most of the square is the icon's rounded tile.
            assert!(opaque(&px) * 2 > (size * size) as usize, "{} at {size}: {} opaque", b.id, opaque(&px));
        }
    }
}

/// Icons with art drawn for 16 and 32 px use it there (and at the sizes just below), and the
/// full art from 33 px up.
#[test]
fn small_sizes_use_their_own_art() {
    let b = builtin("star-chart").unwrap();
    assert_eq!(b.svg_for(16), include_bytes!("../../assets/app-icons/star-chart-16.svg"));
    assert_eq!(b.svg_for(22), include_bytes!("../../assets/app-icons/star-chart-32.svg"));
    assert_eq!(b.svg_for(32), include_bytes!("../../assets/app-icons/star-chart-32.svg"));
    assert_eq!(b.svg_for(48), b.svg());
    assert_ne!(Art::Builtin(b).render(16), render_svg(b.svg(), 16), "the 16 px art differs from the full art");
    let classic = builtin("classic").unwrap();
    assert_eq!(classic.svg_for(16), classic.svg());
}

/// Ids are what config.toml keeps: unique, plain, and the default is one of them.
#[test]
fn builtin_ids_are_unique_and_the_default_is_listed() {
    let ids: Vec<_> = BUILTINS.iter().map(|b| b.id).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), ids.len(), "{ids:?}");
    assert!(ids.iter().all(|id| id.bytes().all(|c| c.is_ascii_lowercase() || c == b'-')), "{ids:?}");
    assert_eq!(default_builtin().id, DEFAULT);
    assert_eq!(DEFAULT, "classic", "existing users keep the icon they have");
    assert!(builtin("custom").is_none(), "\"custom\" is the user's own image");
}

/// The export writes every size and the scalable SVG of the default icon.
#[test]
fn export_writes_the_default_icon() {
    let dir = tempfile::tempdir().unwrap();
    export(dir.path()).unwrap();
    for size in EXPORT_SIZES {
        let img = image::open(dir.path().join(format!("{size}x{size}/apps/lodestar.png"))).unwrap();
        assert_eq!((img.width(), img.height()), (size, size));
    }
    assert_eq!(std::fs::read(dir.path().join("scalable/apps/lodestar.svg")).unwrap(), default_builtin().svg());
}

/// A wide SVG is drawn centred in the square, not stuck to its top.
#[test]
fn a_wide_svg_is_centred() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100"><rect width="200" height="100" fill="white"/></svg>"#;
    let px = render_svg(svg, 32).unwrap();
    let alpha = |x: u32, y: u32| px[((y * 32 + x) * 4 + 3) as usize];
    assert_eq!((alpha(16, 2), alpha(16, 16), alpha(16, 29)), (0, 255, 0));
}
