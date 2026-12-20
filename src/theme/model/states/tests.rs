use crate::theme::model::notes::NoteKind;
use crate::theme::model::*;

fn part(elements: &str) -> String {
    format!("[theme]\nname = \"S\"\nformat = {FORMAT}\n\n[desktop.views.page]\n{elements}")
}

fn page(t: &ThemeFile) -> &View {
    t.desktop.views.get(DeskPart::Page).expect("the page reads")
}

/// The file written for `t`, read back, equals `t`, and writing it again gives the same text.
fn round_trip(t: &ThemeFile) -> String {
    let text = t.to_theme_toml(None).unwrap();
    let back = ThemeFile::parse(&text).unwrap();
    assert_eq!(&back, t);
    assert_eq!(back.to_theme_toml(None).unwrap(), text);
    text
}

#[test]
fn states_and_active_if_read_in_every_form_and_write_back_equal() {
    let inline = part(
        r##"elements = [
    { type = "rect", id = "tab", active_if = "{var.tab} == 1", states = [
        { when = "{self.hovered}", set = { color = "#3a3a3a" } },
        { when = "{self.active}", set = { color = "#ffffff", width = 120 }, duration_ms = 120 },
    ] },
]
"##,
    );
    let tidy = part(
        r##"
[[desktop.views.page.elements]]
type = "rect"
id = "tab"
active_if = "{var.tab} == 1"

[[desktop.views.page.elements.states]]
when = "{self.hovered}"
set = { color = "#3a3a3a" }

[[desktop.views.page.elements.states]]
when = "{self.active}"
duration_ms = 120

[desktop.views.page.elements.states.set]
color = "#ffffff"
width = 120
"##,
    );
    let a = ThemeFile::parse(&inline).unwrap();
    let b = ThemeFile::parse(&tidy).unwrap();
    assert_eq!(a, b);
    let c = page(&a).elements[0].common();
    assert_eq!(c.active_if.as_deref(), Some("{var.tab} == 1"));
    let states = c.states.as_deref().expect("states read");
    assert_eq!(states.len(), 2);
    assert_eq!(states[0].when.as_deref(), Some("{self.hovered}"));
    assert_eq!(states[0].set["color"].as_str(), Some("#3a3a3a"));
    assert_eq!(states[1].set["width"].as_integer(), Some(120));
    assert_eq!(states[1].extra["duration_ms"].as_integer(), Some(120), "a later version's key is kept");
    let text = round_trip(&a);
    assert!(text.contains("states = [{ "), "written inline: {text}");
}

#[test]
fn a_state_without_a_condition_reads_and_is_kept() {
    let t = ThemeFile::parse(&part(
        "elements = [{ type = \"rect\", states = [{ on = \"shown\", set = { opacity = 0.5 } }] }]\n",
    ))
    .unwrap();
    let states = page(&t).elements[0].common().states.as_deref().unwrap();
    assert_eq!(states[0].when, None);
    assert_eq!(states[0].extra["on"].as_str(), Some("shown"));
    round_trip(&t);
}

#[test]
fn a_states_value_that_cant_be_read_is_kept_and_written_back() {
    // A desktop part with a key it can't read falls back as a whole and is written back as it
    // was; a controller view keeps the key aside.
    let t = ThemeFile::parse(&part("elements = [{ type = \"rect\", states = [{ when = 3 }] }]\n")).unwrap();
    assert!(t.desktop.views.get(DeskPart::Page).is_none());
    let back: toml::Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back["desktop"]["views"]["page"]["elements"][0]["states"][0]["when"].as_integer(), Some(3));

    let src = format!(
        "[theme]\nformat = {FORMAT}\n\n[[games.elements]]\ntype = \"rect\"\nstates = \"hover\"\nactive_if = 4\n"
    );
    let t = ThemeFile::parse(&src).unwrap();
    let c = t.games.elements[0].common();
    assert!(c.states.is_none() && c.active_if.is_none());
    assert!(c.unread.contains("states") && c.unread.contains("active_if"));
    let back: toml::Table = toml::from_str(&t.to_theme_toml(None).unwrap()).unwrap();
    assert_eq!(back["games"]["elements"][0]["states"].as_str(), Some("hover"));
    assert_eq!(back["games"]["elements"][0]["active_if"].as_integer(), Some(4));
}

#[test]
fn an_element_keeps_its_first_sixteen_states_and_what_they_set_is_held() {
    let states: Vec<String> = (0..20)
        .map(|i| format!("{{ when = \"{{game.favorite}}\", set = {{ opacity = 0.{i}, blur = 1e9 }} }}"))
        .collect();
    let src = part(&format!("elements = [{{ type = \"image\", id = \"p\", states = [{}] }}]\n", states.join(", ")));
    let (t, notes) = ThemeFile::read(&toml::from_str(&src).unwrap()).unwrap();
    let kept = page(&t).elements[0].common().states.as_deref().unwrap();
    assert_eq!(kept.len(), limits::STATES);
    assert!(
        notes.iter().any(|n| n.key == "[desktop.views.page] p.states"
            && n.kind == NoteKind::Trimmed { count: 20, kept: limits::STATES }),
        "{notes:?}"
    );
    assert_eq!(kept[3].set["blur"].as_float(), Some(f64::from(limits::BLUR.points.max)));
    assert!(notes.iter().any(|n| n.key == "[desktop.views.page] p.states[3].set.blur"), "{notes:?}");
}
