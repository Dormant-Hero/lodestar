use crate::theme::model::notes::NoteKind;
use crate::theme::{Color, Element, PaletteValue, ThemeFile};

/// A theme whose palette has a slot, an extra colour and an extra number.
const PALETTE: &str = "[palette]\naccent = \"#4c8dff\"\nglass = \"#ffffff14\"\ngap = 12\n";

fn load(src: &str) -> (ThemeFile, Vec<crate::theme::Note>) {
    ThemeFile::load(&format!("{PALETTE}{src}")).expect("loads")
}

fn rect(file: &ThemeFile) -> (&crate::theme::Brush, &Option<crate::theme::Ref<Color>>) {
    let Element::Rect { color, border_color, .. } = &file.games.elements[0] else { panic!("not a rect") };
    (color, border_color)
}

#[test]
fn a_colour_takes_the_value_of_the_palette_entry_it_names() {
    let (file, notes) = load(
        "[[games.elements]]\ntype = \"rect\"\nid = \"r\"\n\
         color = \"@accent\"\nborder_color = \"@accent/80\"\ntrack = \"@glass\"\n",
    );
    let (color, border) = rect(&file);
    assert_eq!(color.average(), Color::parse("#4c8dff").unwrap());
    assert_eq!(border.as_ref().unwrap().get(), Color::parse("#4c8dff80").unwrap());
    assert_eq!(border.as_ref().unwrap().name(), Some("accent"));
    let Element::Rect { track, .. } = &file.games.elements[0] else { panic!() };
    assert_eq!(track.as_ref().unwrap().get(), Color::parse("#ffffff14").unwrap());
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn a_colour_naming_an_entry_the_theme_hasnt_got_draws_nothing_and_is_named() {
    let (file, notes) = load("[[games.elements]]\ntype = \"rect\"\nid = \"r\"\ncolor = \"@nope\"\n");
    assert_eq!(rect(&file).0.average(), Color::TRANSPARENT);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].key, "[games] r.color");
    assert!(matches!(&notes[0].kind, NoteKind::UnknownName { name } if name == "nope"));
    // The name stays in the model, so the file keeps it.
    assert!(file.to_theme_toml(None).unwrap().contains("color = \"@nope\""));
}

#[test]
fn a_palette_entry_holds_a_colour_or_a_number_of_its_own_and_never_a_reference() {
    let (file, notes) = load("");
    assert_eq!(file.palette.accent, Color::parse("#4c8dff").unwrap());
    assert_eq!(file.palette.extra.get("glass"), Some(&PaletteValue::Color(Color::parse("#ffffff14").unwrap())));
    assert_eq!(file.palette.extra.get("gap"), Some(&PaletteValue::Number(12.0)));
    assert!(notes.is_empty(), "{notes:?}");
    // A slot is a slot, never an extra of the same name.
    let (file, _) = load("");
    assert!(!file.palette.extra.contains_key("accent"));
    // An entry that is a reference, or isn't a colour or a number, can't be read.
    let (file, notes) = ThemeFile::load("[palette]\nglass = \"@accent\"\nmood = true\n").unwrap();
    assert!(file.palette.extra.is_empty());
    let keys: Vec<&str> = notes.iter().map(|n| n.key.as_str()).collect();
    assert_eq!(keys, ["[palette] glass", "[palette] mood"]);
    assert!(notes.iter().all(|n| matches!(n.kind, NoteKind::Unread { .. })), "{notes:?}");
    // A name no reference could write is kept and named.
    let (file, notes) = ThemeFile::load("[palette]\n\"my glass\" = \"#ffffff14\"\n").unwrap();
    assert!(file.palette.extra.contains_key("my glass"));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].key, "[palette] my glass");
    assert!(matches!(notes[0].kind, NoteKind::Unused { .. }));
}

#[test]
fn a_reference_is_written_back_as_the_name_it_was_read_as() {
    let src = format!(
        "{PALETTE}[[games.elements]]\ntype = \"text\"\nid = \"t\"\n\
         style = {{ color = \"@accent/40\" }}\nbackground = \"@glass\"\n\
         [[games.elements]]\ntype = \"rect\"\nid = \"r\"\ncolor = {{ stops = [[\"@accent\", 0.0], [\"#000000\", 1.0]] }}\n"
    );
    let file = ThemeFile::parse(&src).unwrap();
    let text = file.to_theme_toml(None).unwrap();
    assert!(text.contains("color = \"@accent/40\""), "{text}");
    assert!(text.contains("background = \"@glass\""), "{text}");
    assert!(text.contains("[\"@accent\", 0.0]"), "{text}");
    // The writer's safety nets: the tidy form reads back as the same model, references and all.
    assert_eq!(ThemeFile::parse(&text).unwrap(), file);
    let raw = crate::theme::model::load::read_table(&src).unwrap();
    assert_eq!(ThemeFile::parse(&file.to_theme_toml(Some(&raw)).unwrap()).unwrap(), file);
}

/// Every colour key of the format, as one `"@probe"` reference each, and the keys that look
/// like references but are text. The expected list is written out by hand (not read from the
/// walk under test).
#[test]
fn every_colour_key_is_a_reference_field_and_no_text_key_is() {
    let src = "
[palette]
probe = '#010203'
[collections]
background = '@probe'
[[collections.elements]]
type = 'image'
id = 'i'
path = '@probe'
visible_if = '@probe'
tint = '@probe'
overlay = '@probe'
shadow = '@probe'
fallback_text = '@probe'
fallback_style = { color = '@probe', shadow = { color = '@probe' } }
item_background = '@probe'
caption_background = '@probe'
uninstalled_scrim = '@probe'
selected_glow = { color = '@probe' }
[[collections.elements]]
type = 'text'
id = 't'
text = '@probe'
style = { color = '@probe' }
background = '@probe'
[[collections.elements]]
type = 'rect'
id = 'r'
color = '@probe'
border_color = '@probe'
track = '@probe'
fill = '@probe'
shadow = '@probe'
[[collections.elements]]
type = 'carousel'
id = 'c'
item_text_style = { color = '@probe' }
background = '@probe'
selected_border = '@probe'
item_tint = '@probe'
[[collections.elements]]
type = 'grid'
id = 'g'
item_text_style = { color = '@probe' }
selected_border = '@probe'
tiles = { background_color = '@probe', selector_color = '@probe', image_color = '@probe', selected_image_color = '@probe', selected_text_color = '@probe', selected_text_background = '@probe' }
[[collections.elements]]
type = 'textlist'
id = 'l'
style = { color = '@probe' }
selected_color = '@probe'
selector_color = '@probe'
favorite_color = '@probe'
selected_background = '@probe'
[[collections.elements]]
type = 'rating'
id = 'v'
color = '@probe'
value = '@probe'
[[collections.elements]]
type = 'datetime'
id = 'd'
style = { color = '@probe' }
background = '@probe'
format = '@probe'
[[collections.elements]]
type = 'rail'
id = 'n'
style = { color = '@probe' }
current_color = '@probe'
selector_color = '@probe'
background = '@probe'
[[collections.elements]]
type = 'rows'
id = 'w'
title_style = { color = '@probe' }
item_text_style = { color = '@probe' }
selected_border = '@probe'
[[collections.elements]]
type = 'badges'
id = 'b'
color = '@probe'
[[collections.elements]]
type = 'stack'
id = 's'
background = '@probe'
border_color = '@probe'
shadow = '@probe'
[[collections.elements.children]]
type = 'text'
id = 'k'
style = { color = '@probe' }
[[collections.elements]]
type = 'helpbar'
id = 'h'
style = { color = '@probe' }
icon_color = '@probe'
background = '@probe'
[desktop]
background_dim_color = '@probe'
background_image_masks = [{ stops = [['@probe', 0.0], ['@probe', 1.0]] }]
background_image_layers = ['@probe']
tile_fill = '@probe'
caption_fill = '@probe'
list_fill = '@probe'
card_fill = '@probe'
card_border = { color = '@probe', width = 1 }
rows = { selected_fill = '@probe', selected_bar = { color = '@probe', width = 2 }, selected_text = '@probe', text = '@probe', text_uninstalled = '@probe' }
selection_border = { color = '@probe', width = 2 }
window_gradient = '@probe'
sidebar_fill = '@probe'
topbar_fill = '@probe'
details_fill = '@probe'
[desktop.frame]
separators = { color = '@probe', width = 1 }
inset = { border_color = '@probe' }
[desktop.controls.play]
normal = { fill = '@probe', text = '@probe', border = '@probe' }
hover = { fill = '@probe' }
thumb = '@probe'
thumb_hover = '@probe'
track = '@probe'
[[desktop.views.topbar.elements]]
type = 'box'
id = 'x'
background = '@probe'
border_color = '@probe'
shadow = '@probe'
";
    let (file, notes) = ThemeFile::load(src).expect("loads");
    // Every name is in the palette, so nothing is unknown (the `shadow` notes are D4's).
    assert!(!notes.iter().any(|n| matches!(n.kind, NoteKind::UnknownName { .. })), "{notes:?}");
    let mut found: Vec<String> = file.references().into_iter().map(|(key, name)| format!("{key} = {name}")).collect();
    found.sort();
    let want = [
        "[collections] b.color = probe",
        "[collections] background = probe",
        "[collections] c.background = probe",
        "[collections] c.item_text_style.color = probe",
        "[collections] c.item_tint = probe",
        "[collections] c.selected_border = probe",
        "[collections] d.background = probe",
        "[collections] d.style.color = probe",
        "[collections] g.item_text_style.color = probe",
        "[collections] g.selected_border = probe",
        "[collections] g.tiles.background_color = probe",
        "[collections] g.tiles.image_color = probe",
        "[collections] g.tiles.selected_image_color = probe",
        "[collections] g.tiles.selected_text_background = probe",
        "[collections] g.tiles.selected_text_color = probe",
        "[collections] g.tiles.selector_color = probe",
        "[collections] h.background = probe",
        "[collections] h.icon_color = probe",
        "[collections] h.style.color = probe",
        "[collections] i.caption_background = probe",
        "[collections] i.fallback_style.color = probe",
        "[collections] i.fallback_style.shadow.color = probe",
        "[collections] i.item_background = probe",
        "[collections] i.overlay = probe",
        "[collections] i.selected_glow.color = probe",
        "[collections] i.shadow.color = probe",
        "[collections] i.tint = probe",
        "[collections] i.uninstalled_scrim = probe",
        "[collections] l.favorite_color = probe",
        "[collections] l.selected_background = probe",
        "[collections] l.selected_color = probe",
        "[collections] l.selector_color = probe",
        "[collections] l.style.color = probe",
        "[collections] n.background = probe",
        "[collections] n.current_color = probe",
        "[collections] n.selector_color = probe",
        "[collections] n.style.color = probe",
        "[collections] r.border_color = probe",
        "[collections] r.color = probe",
        "[collections] r.shadow.color = probe",
        "[collections] r.track = probe",
        "[collections] s.background = probe",
        "[collections] s.border_color = probe",
        "[collections] s.shadow.color = probe",
        "[collections] s/k.style.color = probe",
        "[collections] t.background = probe",
        "[collections] t.style.color = probe",
        "[collections] v.color = probe",
        "[collections] w.item_text_style.color = probe",
        "[collections] w.selected_border = probe",
        "[collections] w.title_style.color = probe",
        "[desktop.controls.play] hover.fill = probe",
        "[desktop.controls.play] normal.border = probe",
        "[desktop.controls.play] normal.fill = probe",
        "[desktop.controls.play] normal.text = probe",
        "[desktop.controls.play] thumb = probe",
        "[desktop.controls.play] thumb_hover = probe",
        "[desktop.controls.play] track = probe",
        "[desktop.views.topbar] x.background = probe",
        "[desktop.views.topbar] x.border_color = probe",
        "[desktop.views.topbar] x.shadow.color = probe",
        "[desktop] background_dim_color = probe",
        "[desktop] background_image_layers[0] = probe",
        "[desktop] background_image_masks[0].stops[0] = probe",
        "[desktop] background_image_masks[0].stops[1] = probe",
        "[desktop] caption_fill = probe",
        "[desktop] card_border.color = probe",
        "[desktop] card_fill = probe",
        "[desktop] details_fill = probe",
        "[desktop] frame.inset.border_color = probe",
        "[desktop] frame.separators.color = probe",
        "[desktop] list_fill = probe",
        "[desktop] rows.selected_bar.color = probe",
        "[desktop] rows.selected_fill = probe",
        "[desktop] rows.selected_text = probe",
        "[desktop] rows.text = probe",
        "[desktop] rows.text_uninstalled = probe",
        "[desktop] selection_border.color = probe",
        "[desktop] sidebar_fill = probe",
        "[desktop] tile_fill = probe",
        "[desktop] topbar_fill = probe",
        "[desktop] window_gradient = probe",
    ];
    assert_eq!(found, want);
}
