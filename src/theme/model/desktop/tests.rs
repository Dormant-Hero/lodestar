use crate::theme::model::{Element, ThemeFile};
use toml::Table;

const FRAME: &str = r##"
[theme]
name = "Desk"
format = 2

[desktop]
background_image = true

[desktop.frame]
strip = { side = "left", width = 44, overlay = false }
topbar = { height = 50, overlay = true }
panel = { side = "right", width = 350 }
zoom_row = true
separators = { color = "#ffffff1a", width = 1 }
inset = { margin = [4, 4, 4, 4], corner_radius = 8, border_color = "#00000000" }

[desktop.controls.button]
height = 30
padding = [10, 4]
corner_radius = 4
normal = { fill = "#2a2a2a", text = "#ffffff" }
hover = { fill = "#3a3a3a" }

[desktop.controls.scrollbar]
width = 8
thumb = "#ffffff40"
glimmer = "soon"
"##;

#[test]
fn every_frame_and_control_key_reads_and_survives_a_save() {
    let t = ThemeFile::parse(FRAME).unwrap();
    let d = &t.desktop;
    assert!(d.background_image);
    assert_eq!(d.frame.strip.as_ref().and_then(|s| s.width), Some(44.0));
    assert_eq!(d.frame.topbar.as_ref().and_then(|s| s.overlay), Some(true));
    assert_eq!(d.controls["button"].corner_radius, Some(4.0));
    assert!(d.controls["scrollbar"].extra.contains_key("glimmer"), "a newer key of a control is kept");
    let back = ThemeFile::parse(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back, t);
}

#[test]
fn boxes_stay_out_of_controller_screens_for_now() {
    let src =
        "[theme]\nformat = 2\n[[games.elements]]\ntype = \"box\"\nid = \"b\"\n[[games.elements]]\ntype = \"text\"\n";
    let t = ThemeFile::parse(src).unwrap();
    match &t.games.elements[0] {
        Element::Unknown { reason, raw, .. } => {
            assert!(reason.contains("controller screen"), "{reason}");
            assert_eq!(raw["id"].as_str(), Some("b"));
        }
        e => panic!("{e:?}"),
    }
    let back: Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back["games"]["elements"][0]["type"].as_str(), Some("box"));
}
