//! Theme options and banners through a whole import (hand-made fixture theme, no third-party
//! theme files).

use super::*;
use crate::theme::{Color, ThemeManager};

const NS: &str = r#"xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml" xmlns:sys="clr-namespace:System;assembly=mscorlib""#;

fn dict(body: &str) -> String {
    format!("<ResourceDictionary {NS}>\n{body}\n</ResourceDictionary>")
}

fn write(dir: &Path, rel: &str, data: &[u8]) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
}

fn png(rgb: [u8; 3]) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(10, 2, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A desktop theme with options: an accent colour, a banner switch (the usual Tag + trigger
/// pattern), a darken slider nothing reads and a label.
fn theme(dir: &Path) {
    write(dir, "theme.yaml", b"Id: Opt_1\nName: Options Test\nAuthor: Tester\nVersion: 1.0\nMode: Desktop\n");
    write(
        dir,
        "Constants.xaml",
        dict(
            r##"<Color x:Key="GlyphColor">#FF2A9D8F</Color>
            <SolidColorBrush x:Key="GlyphBrush" Color="{DynamicResource GlyphColor}" />
            <sys:Boolean x:Key="ShowBanners">True</sys:Boolean>
            <sys:Double x:Key="UnusedDarken">0.4</sys:Double>
            <sys:String x:Key="LOCPlayGame">Launch</sys:String>"##,
        )
        .as_bytes(),
    );
    write(
        dir,
        "DerivedStyles/GridViewItemTemplate.xaml",
        dict(
            r#"<DataTemplate x:Key="GridViewItemTemplate"><StackPanel>
            <ContentControl x:Name="ThemeExtras_Banner" Tag="{DynamicResource ShowBanners}"
              Visibility="{Binding Tag, RelativeSource={RelativeSource Self}, Converter={StaticResource BooleanToVisibilityConverter}}" />
            <Image Name="PART_ImageCover" /></StackPanel></DataTemplate>"#,
        )
        .as_bytes(),
    );
    write(
        dir,
        "thememodifier.yaml",
        b"Constants:\n    - \"Colours\"\n    - GlyphBrush: 'Accent'\n    - \"Covers\"\n    - ShowBanners: 'Show banners'\n    - UnusedDarken(0.0,1.0): 'Darken'\n    - LOCPlayGame: 'Play label'\n",
    );
    write(
        dir,
        "themeExtras.yaml",
        b"ThemeId: Opt_1\nBannersByPluginIdPath: Images/Banners/PluginId\nBannersBySpecIdPath: Images/Banners/PlatformSpecId\nDefaultBannerPath: Images/Banners/Unknown.png\n",
    );
    write(dir, "Images/Banners/PluginId/cb91dfc9-b977-43bf-8e70-55f46e410fab.png", &png([20, 60, 200]));
    write(dir, "Images/Banners/PlatformSpecId/nintendo_64.png", &png([200, 20, 20]));
    write(dir, "Images/Banners/Unknown.png", &png([90, 90, 90]));
    write(dir, "Images/Background.jpg", &png([1, 2, 3]));
}

fn accent(dir: &Path) -> Color {
    ThemeFile::parse(&std::fs::read_to_string(dir.join("theme.toml")).unwrap()).unwrap().palette.accent
}

#[test]
fn options_are_offered_applied_and_kept() {
    let src = tempfile::tempdir().unwrap();
    let themes = crate::theme::TempThemes::new();
    theme(src.path());
    let rep = import(src.path(), themes.path()).unwrap();
    let dir = rep.dir.clone();
    // The accent and the banner switch change what Lodestar draws; the slider and the label don't.
    let spec = options::read(&dir).expect("options");
    let eff: Vec<&str> = spec.effective().map(|o| o.key.as_str()).collect();
    assert_eq!(eff, ["GlyphBrush", "ShowBanners"]);
    assert_eq!(spec.others(), 2);
    assert_eq!(rep.options, 2);
    assert!(rep.groups.iter().any(|g| g.title == "Theme options"), "{:?}", rep.groups);
    // The theme's own files are kept to apply options later (no package needed).
    assert!(dir.join(options::SNAPSHOT).join("Constants.xaml").is_file());
    assert!(dir.join(options::SNAPSHOT).join("Images/Banners/Unknown.png").is_file());
    assert_eq!(accent(&dir), Color([0x2a, 0x9d, 0x8f, 255]));
    // Banners for Steam, the Nintendo 64 and everything else.
    let b = extras::Banners::load(&dir).unwrap();
    assert!(b.shown);
    assert_eq!(b.image("steam", None).as_deref(), Some("images/banners/source/steam.png"));
    assert_eq!(b.image("emulator", Some("Nintendo 64")).as_deref(), Some("images/banners/platform/Nintendo 64.png"));
    assert_eq!(b.image("lutris", None).as_deref(), Some("images/banners/default.png"));

    // Apply options without the original folder; an install record survives.
    std::fs::write(dir.join(crate::theme::catalog::RECORD), "x = 1\n").unwrap();
    let original_source = rep.source.clone();
    drop(src);
    let values: BTreeMap<String, String> =
        [("GlyphBrush".to_string(), "#FFFF0000".to_string()), ("ShowBanners".to_string(), "False".to_string())].into();
    let rep2 = apply_options(themes.path(), &rep.key, &values).unwrap();
    assert_eq!(rep2.key, rep.key);
    assert_eq!(rep2.source, original_source);
    assert_eq!(accent(&dir), Color([255, 0, 0, 255]));
    assert!(!extras::Banners::load(&dir).unwrap().shown);
    assert!(dir.join(crate::theme::catalog::RECORD).is_file());
    let spec = options::read(&dir).unwrap();
    assert_eq!(spec.values, values);
    // The switch keeps its effect from the other side too (marked again after the quick apply).
    assert_eq!(spec.effective().count(), 2);
    assert!(!refresh_option_effects(themes.path(), &rep.key).unwrap());
    assert_eq!(options::read(&dir).unwrap().effective().count(), 2);

    // Another import of the same theme keeps the chosen values; resetting clears them.
    let src = tempfile::tempdir().unwrap();
    theme(src.path());
    let rep3 = import(src.path(), themes.path()).unwrap();
    assert_eq!(rep3.option_values, values);
    assert_eq!(accent(&dir), Color([255, 0, 0, 255]));
    apply_options(themes.path(), &rep.key, &BTreeMap::new()).unwrap();
    assert_eq!(accent(&dir), Color([0x2a, 0x9d, 0x8f, 255]));
    assert!(options::read(&dir).unwrap().values.is_empty());
    // Values that aren't options, or equal the theme's own, are dropped.
    let junk: BTreeMap<String, String> =
        [("Nope".to_string(), "1".to_string()), ("ShowBanners".to_string(), "True".to_string())].into();
    let r = apply_options(themes.path(), &rep.key, &junk).unwrap();
    assert!(r.option_values.is_empty());
}

#[test]
fn a_kept_copy_that_is_a_link_is_never_read() {
    // A folder copied in by hand can carry its kept copy as a link to any folder (relative
    // links survive a copy). The rebuild must not import what it points at.
    let src = tempfile::tempdir().unwrap();
    let themes = crate::theme::TempThemes::new();
    theme(src.path());
    let rep = import(src.path(), themes.path()).unwrap();
    drop(src);
    let private = tempfile::tempdir().unwrap();
    theme(private.path());
    write(private.path(), "Constants.xaml", dict(r##"<Color x:Key="GlyphColor">#FF102030</Color>"##).as_bytes());
    let kept = rep.dir.join(options::SNAPSHOT);
    std::fs::remove_dir_all(&kept).unwrap();
    std::os::unix::fs::symlink(private.path(), &kept).unwrap();
    let e = apply_options(themes.path(), &rep.key, &BTreeMap::new()).unwrap_err();
    assert!(format!("{e:#}").contains("import the theme again"), "{e:#}");
    assert!(refresh_option_effects(themes.path(), &rep.key).is_err());
    assert_eq!(accent(&rep.dir), Color([0x2a, 0x9d, 0x8f, 255]), "nothing was imported from the link");
}

#[test]
fn a_folder_linked_inside_a_kept_copy_is_never_linked_into_the_theme() {
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join(options::SNAPSHOT);
    write(&kept, "theme.yaml", b"Name: Kept\n");
    write(&kept, "Fonts/own.ttf", b"own");
    let private = tempfile::tempdir().unwrap();
    write(private.path(), "secret.ttf", b"private");
    std::os::unix::fs::symlink(private.path(), kept.join("Linked")).unwrap();
    let source = Source::open(&kept).unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    assert!(!source.put("Linked/secret.ttf", &out.join("secret.ttf"), 1 << 20));
    assert!(!out.join("secret.ttf").exists());
    assert!(source.put("Fonts/own.ttf", &out.join("own.ttf"), 1 << 20));
    assert_eq!(std::fs::read(out.join("own.ttf")).unwrap(), b"own");
}

/// The identity record beside `themes`, as text ("" when there is none).
fn record(themes: &Path) -> String {
    std::fs::read_to_string(themes.with_file_name("theme-identities.toml")).unwrap_or_default()
}

#[test]
fn an_older_import_applies_options_only_from_its_kept_copy() {
    // An import made before the identity record existed is granted by the first run, from the
    // records in its folder: its kept copy is used, the `source` its record names never is.
    let src = tempfile::tempdir().unwrap();
    let themes = crate::theme::TempThemes::new();
    theme(src.path());
    let rep = import(src.path(), themes.path()).unwrap();
    std::fs::remove_file(themes.path().with_file_name("theme-identities.toml")).unwrap();
    let red: BTreeMap<String, String> = [("GlyphBrush".to_string(), "#FFFF0000".to_string())].into();
    apply_options(themes.path(), &rep.key, &red).unwrap();
    assert_eq!(accent(&rep.dir), Color([255, 0, 0, 255]));
    // Rebuilt from its own copy, the grant is still the first run's.
    assert!(crate::theme::identities::first_run_grant(themes.path(), &rep.key), "{}", record(themes.path()));
    std::fs::remove_dir_all(rep.dir.join(options::SNAPSHOT)).unwrap();
    let e = apply_options(themes.path(), &rep.key, &BTreeMap::new()).unwrap_err();
    assert!(format!("{e:#}").contains("import the theme again"), "{e:#}");
    assert_eq!(accent(&rep.dir), Color([255, 0, 0, 255]), "the original folder is still there, but not read");
    // Imported again, the grant is the importer's own.
    import(src.path(), themes.path()).unwrap();
    assert!(!crate::theme::identities::first_run_grant(themes.path(), &rep.key), "{}", record(themes.path()));
}

const CLONE_TOML: &str = "[theme]\nname = \"Options Test\"\norigin = \"playnite\"\n";

/// A folder copied into `themes` by hand, carrying an import's records, its `source` naming
/// `private`, which holds a Playnite theme of its own.
fn clone_with_records(themes: &Path, private: &Path) {
    theme(private);
    let clone = themes.join("options-test");
    write(&clone, "theme.toml", CLONE_TOML.as_bytes());
    let rec = format!("source = {:?}\nmode = \"desktop\"\nplaynite_id = \"Opt_1\"\n", private.display());
    write(&clone, RECORD, rec.as_bytes());
    write(&clone, options::FILE, b"[[options]]\nkey = \"GlyphBrush\"\neffect = true\n");
}

/// Nothing was imported over the clone from the folder its record names.
fn clone_untouched(themes: &Path) {
    assert_eq!(std::fs::read_to_string(themes.join("options-test/theme.toml")).unwrap(), CLONE_TOML);
    assert!(!themes.join("options-test").join(options::SNAPSHOT).exists());
}

fn older_install(root: &Path) -> crate::config::Paths {
    let paths = crate::config::Paths {
        home: root.join("home"),
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
    };
    std::fs::create_dir_all(&paths.data_dir).unwrap();
    std::fs::write(paths.db_file(), b"").unwrap();
    paths
}

#[test]
fn a_folder_copied_in_while_the_first_run_waits_gets_nothing_its_record_names() {
    // An older install whose themes folder is away at the first start: a theme written meanwhile
    // makes the folder, and the first run waits, granting what is put in it from its records.
    let root = tempfile::tempdir().unwrap();
    let paths = older_install(root.path());
    let themes = paths.themes_dir();
    paths.ensure();
    crate::theme::identities::start(&paths);
    let mut m = ThemeManager::new(themes.clone());
    m.create_folder().unwrap();
    let private = root.path().join("private");
    clone_with_records(&themes, &private);
    m.refresh();
    assert!(crate::theme::identities::first_run_grant(&themes, "options-test"), "{}", record(&themes));
    let e = apply_options(&themes, "options-test", &BTreeMap::new()).unwrap_err();
    assert!(format!("{e:#}").contains("import the theme again"), "{e:#}");
    assert!(refresh_option_effects(&themes, "options-test").is_err());
    clone_untouched(&themes);
}

#[test]
fn a_folder_made_by_hand_at_an_older_installs_first_start_gets_nothing_its_record_names() {
    // The themes folder missing at the first start, made by hand in a file manager, and a copied
    // folder put in before Lodestar lists it: the first run takes it for an older import.
    let root = tempfile::tempdir().unwrap();
    let paths = older_install(root.path());
    let themes = paths.themes_dir();
    paths.ensure();
    crate::theme::identities::start(&paths);
    ThemeManager::new(themes.clone());
    std::fs::create_dir_all(&themes).unwrap();
    let private = root.path().join("private");
    clone_with_records(&themes, &private);
    ThemeManager::new(themes.clone());
    assert!(crate::theme::identities::import_grant(&themes, "options-test").is_some(), "{}", record(&themes));
    let e = apply_options(&themes, "options-test", &BTreeMap::new()).unwrap_err();
    assert!(format!("{e:#}").contains("import the theme again"), "{e:#}");
    clone_untouched(&themes);
}

#[test]
fn themes_without_options_keep_no_copy() {
    let src = tempfile::tempdir().unwrap();
    let themes = crate::theme::TempThemes::new();
    theme(src.path());
    std::fs::remove_file(src.path().join("thememodifier.yaml")).unwrap();
    let rep = import(src.path(), themes.path()).unwrap();
    assert!(!rep.dir.join(options::SNAPSHOT).exists());
    assert!(options::read(&rep.dir).is_none());
    assert_eq!(rep.options, 0);
    assert!(apply_options(themes.path(), &rep.key, &BTreeMap::new()).is_ok(), "falls back to the original folder");
    drop(src);
    assert!(apply_options(themes.path(), &rep.key, &BTreeMap::new()).is_err());
}

#[test]
fn static_tag_triggers_follow_the_theme_constants() {
    use super::tree::{Texts, Tree};
    let xaml = dict(
        r#"<sys:Boolean x:Key="Round">False</sys:Boolean>
        <Style x:Key="S" TargetType="Border">
          <Setter Property="CornerRadius" Value="0" />
          <Style.Triggers>
            <DataTrigger Binding="{Binding RelativeSource={RelativeSource Self}, Path=Tag}" Value="True">
              <Setter Property="CornerRadius" Value="8" />
            </DataTrigger>
            <DataTrigger Binding="{Binding Source={StaticResource Round}}" Value="False">
              <Setter Property="Opacity" Value="0.5" />
            </DataTrigger>
            <DataTrigger Binding="{Binding IsInstalled}" Value="False">
              <Setter Property="Opacity" Value="0.1" />
            </DataTrigger>
          </Style.Triggers>
        </Style>
        <DataTemplate x:Key="T"><Grid>
          <Border x:Name="Mask" Tag="{DynamicResource Round}" />
          <Border x:Name="A" Style="{StaticResource S}" Tag="{DynamicResource Round}" />
          <Border x:Name="B" Style="{StaticResource S}" Tag="True" />
          <TextBlock x:Name="C">
            <TextBlock.Style><Style TargetType="TextBlock">
              <Setter Property="Visibility" Value="Visible" />
              <Style.Triggers><DataTrigger Binding="{Binding ElementName=Mask, Path=Tag}" Value="False">
                <Setter Property="Visibility" Value="Collapsed" /></DataTrigger></Style.Triggers>
            </Style></TextBlock.Style>
          </TextBlock>
        </Grid></DataTemplate>"#,
    );
    let texts = Texts::with_theme(Mode::Desktop, vec![("Constants.xaml".into(), xaml)]);
    let tree = Tree::build(&texts, &[]);
    let tpl = tree.resource("T").unwrap();
    let get = |name: &str, prop: &str| tree.get(tree.named(tpl, name).unwrap(), prop);
    assert_eq!(get("A", "CornerRadius").and_then(|v| v.max_side()), Some(0.0));
    assert_eq!(get("B", "CornerRadius").and_then(|v| v.max_side()), Some(8.0));
    // The constant-bound trigger applies; the game-bound one (runtime) doesn't.
    assert_eq!(get("A", "Opacity").and_then(|v| v.num()), Some(0.5));
    assert_eq!(get("C", "Visibility").and_then(|v| v.text().map(str::to_string)).as_deref(), Some("Collapsed"));
}

/// Playnite's "Show game titles" is its user's setting, not the theme's: a fullscreen theme
/// offers it as an option of its own, off (Playnite's default) until the player turns it on.
/// A desktop theme doesn't.
#[test]
fn fullscreen_themes_offer_playnites_game_titles_switch() {
    let src = tempfile::tempdir().unwrap();
    let themes = crate::theme::TempThemes::new();
    // Playnite's own fullscreen views underneath: their tiles name the game by the setting.
    write(
        src.path(),
        "theme.yaml",
        b"Id: Titles_1\nName: Titles Test\nAuthor: Tester\nVersion: 1.0\nMode: Fullscreen\n",
    );
    let rep = import(src.path(), themes.path()).unwrap();
    let spec = options::read(&rep.dir).expect("options");
    let titles = spec.effective().find(|o| o.key == "Fullscreen.ShowGameTitles").expect("titles option");
    assert_eq!((titles.label.as_str(), titles.default.as_str()), ("Theme's game titles (Playnite setting)", "False"));
    let caption = |dir: &Path| {
        std::fs::read_to_string(dir.join("theme.toml")).unwrap().contains(r#"item_caption = "{game.name}""#)
    };
    assert!(!caption(&rep.dir));
    let on: BTreeMap<String, String> = [("Fullscreen.ShowGameTitles".to_string(), "True".to_string())].into();
    let rep2 = apply_options(themes.path(), &rep.key, &on).unwrap();
    assert!(caption(&rep2.dir));
    assert_eq!(options::read(&rep2.dir).unwrap().values, on);

    let desktop = crate::theme::TempThemes::new();
    theme(desktop.path());
    let rep = import(desktop.path(), themes.path()).unwrap();
    assert!(options::read(&rep.dir).unwrap().options.iter().all(|o| !o.is_setting()));
}
