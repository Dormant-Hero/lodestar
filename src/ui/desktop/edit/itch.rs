//! Edit → Installation for a Windows game from itch: why Automatic is what it is, and the program, Proton build
//! and Wine prefix it starts with when Lodestar starts it itself.

use super::*;
use crate::ui::desktop::add::Protons;
use std::path::Path;

impl EditDlg {
    pub(super) fn itch_game(&self) -> Option<&ItchGame> {
        self.installs.iter().find_map(|i| i.itch.as_ref())
    }

    /// How the scan would start it with Proton, when that is what Play does as edited here.
    fn itch_proton(&self) -> Option<ItchProton> {
        self.itch_game()?;
        let used = Install::used(&self.installs, self.launch_via.as_deref(), &self.itch);
        let i = used.filter(|i| i.via == Install::PROTON)?;
        Some(ItchProton::of(&i.launch))
    }

    /// Proton is chosen, but not which program it runs.
    pub(super) fn itch_problem(&self) -> Option<String> {
        let install = self.installs.iter().find_map(|i| i.install_dir.as_deref());
        let prefix = self.itch.prefix.as_deref().filter(|_| self.itch_proton().is_some());
        if let Some(why) = prefix.and_then(|p| crate::launch::itch::prefix_problem(p, install)) {
            return Some(why.into());
        }
        let unknown = self.itch_game()?.held == Some(ItchHeld::NoProgram) && self.itch.program.is_none();
        (unknown && self.itch_proton().is_some())
            .then(|| "Installation: choose the game's program to start it with Proton".into())
    }

    pub(super) fn itch_rows(&mut self, ui: &mut Ui, st: &AppState, pal: &Pal) {
        let Some(itch) = self.itch_game() else { return };
        let (held, programs) = (itch.held, itch.programs.clone());
        let own = self.itch_proton();
        // Why Automatic leaves it to the app; what Proton means for such a game too.
        if let Some(h) = held
            && self.launch_via.as_deref() != Some(Install::ITCH)
            && !(own.is_some() && h.answered(&self.itch))
        {
            hint_text(ui, h.why(), pal);
        }
        if own.is_some() || self.itch.prefix.is_some() {
            hint_text(ui, ITCH_SAVES, pal);
        }
        let Some(scan) = own else { return };
        hint_text(ui, ITCH_UPDATES, pal);
        self.program_row(ui, &scan, held == Some(ItchHeld::NoProgram), &programs, pal);
        self.proton_row(ui, st, &scan, pal);
        self.prefix_row(ui, &scan, pal);
        ui.add_space(4.0);
    }

    fn program_row(&mut self, ui: &mut Ui, scan: &ItchProton, unknown: bool, programs: &[PathBuf], pal: &Pal) {
        let dir = self.installs.iter().find_map(|i| i.install_dir.clone()).unwrap_or_default();
        let short = |p: &Path| p.strip_prefix(&dir).unwrap_or(p).display().to_string();
        let shown = match (&self.itch.program, &scan.program) {
            (Some(p), _) => short(p),
            (None, Some(p)) if !unknown => short(p),
            _ => "Not known".into(),
        };
        form_row(ui, "Program", pal, |ui, w| {
            let w = w - 2.0 * (BUTTON_W + ui.spacing().item_spacing.x);
            if programs.is_empty() {
                path_label(ui, &shown, w, pal);
            } else {
                egui::ComboBox::from_id_salt("ls_edit_itch_program").width(w).selected_text(shown).show_ui(ui, |ui| {
                    for p in programs {
                        if ui.selectable_label(self.itch.program.as_ref() == Some(p), short(p)).clicked() {
                            self.itch.program = Some(p.clone());
                        }
                    }
                });
            }
            self.pick(ui, PickFor::ItchProgram, PickKind::File, "Choose the game's program", Some(dir.clone()));
            if self.itch.program.is_some() && icon_button(ui, Icon::Reset, false, RESET_W, "Find it again").clicked() {
                self.itch.program = None;
            }
        });
    }

    fn proton_row(&mut self, ui: &mut Ui, st: &AppState, scan: &ItchProton, pal: &Pal) {
        let list = self.protons.get_or_insert_with(|| Protons::start(ui.ctx(), st));
        list.poll();
        let builds = list.list.clone().unwrap_or_default();
        let name = |p: &Path| {
            let known = builds.iter().find(|b| b.path == p).map(|b| b.name.clone());
            known.unwrap_or_else(|| p.file_name().unwrap_or_default().to_string_lossy().into_owned())
        };
        let build = scan.proton.as_deref().filter(|p| !p.as_os_str().is_empty()).map(name);
        let auto = format!("Automatic ({})", build.as_deref().unwrap_or("none found"));
        let shown = self.itch.proton.as_deref().map_or(auto.clone(), name);
        form_row(ui, "Proton", pal, |ui, w| {
            egui::ComboBox::from_id_salt("ls_edit_itch_proton").width(w.min(300.0)).selected_text(shown).show_ui(
                ui,
                |ui| {
                    ui.selectable_value(&mut self.itch.proton, None, auto);
                    for b in &builds {
                        ui.selectable_value(&mut self.itch.proton, Some(b.path.clone()), &b.name)
                            .on_hover_text(b.path.display().to_string());
                    }
                },
            );
        });
    }

    fn prefix_row(&mut self, ui: &mut Ui, scan: &ItchProton, pal: &Pal) {
        let prefix = self.itch.prefix.clone().or(scan.prefix.clone()).unwrap_or_default();
        form_row(ui, "Wine prefix", pal, |ui, w| {
            path_label(ui, &prefix.display().to_string(), w - 2.0 * (BUTTON_W + ui.spacing().item_spacing.x), pal);
            let start = Some(prefix.clone()).filter(|p| p.is_dir());
            self.pick(ui, PickFor::ItchPrefix, PickKind::Folder, "Choose the Wine prefix folder", start);
        });
        hint_text(ui, "The game's own Windows folder. Its saves are in it.", pal);
    }

    fn pick(&mut self, ui: &mut Ui, what: PickFor, kind: PickKind, title: &str, start: Option<PathBuf>) {
        let button = egui::Button::new("Choose…").min_size(vec2(BUTTON_W, 26.0));
        if ui.add_enabled(self.picker.is_none(), button).clicked() {
            self.picker = Some((what, Pick::start(ui.ctx(), kind, title, start)));
        }
    }
}

const BUTTON_W: f32 = 78.0;

/// A path, cut short to `w` (all of it on hover).
fn path_label(ui: &mut Ui, text: &str, w: f32, pal: &Pal) {
    ui.allocate_ui_with_layout(vec2(w.max(60.0), 26.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_width(w.max(60.0));
        ui.add(egui::Label::new(RichText::new(text).size(13.0).color(pal.text)).truncate());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(held: Option<ItchHeld>) -> Game {
        let mut g = crate::ui::desktop::tests::fake_game(9, "Made-up Valley", Source::Itch);
        let launch = |exe: &str| LaunchSpec::Command {
            program: "umu-run".into(),
            args: vec![exe.into()],
            cwd: None,
            env: vec![("WINEPREFIX".into(), "/p".into()), ("PROTONPATH".into(), "/protons/two".into())],
        };
        let own = Install {
            via: Install::PROTON.into(),
            install_dir: Some("/g".into()),
            launch: launch(if held == Some(ItchHeld::NoProgram) { "/g" } else { "/g/a.exe" }),
            size_bytes: None,
            itch: None,
        };
        let app = Install {
            via: Install::ITCH.into(),
            launch: LaunchSpec::Url("itch://caves/9/launch".into()),
            itch: Some(ItchGame { held, ..Default::default() }),
            ..own.clone()
        };
        g.installs = if held.is_none() { vec![own, app] } else { vec![app, own] };
        g
    }

    /// Every text the rows draw.
    fn texts(d: &mut EditDlg) -> String {
        let tmp = tempfile::tempdir().unwrap();
        let st = AppState::for_test(tmp.path());
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0));
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut full = egui::Context::default().run_ui(input, |ui| d.itch_rows(ui, &st, &Pal::default()));
        full.textures_delta.clear();
        fn walk(s: &egui::Shape, out: &mut String) {
            match s {
                egui::Shape::Text(t) => out.push_str(&format!("{}\n", t.galley.text())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = String::new();
        full.shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    #[test]
    fn what_proton_runs_is_shown_and_saved() {
        let g = game(None);
        let mut d = EditDlg::from_game(&g, 0);
        let t = texts(&mut d);
        for line in ["a.exe", "Automatic (two)", "/p", ITCH_UPDATES, "are kept apart"] {
            assert!(t.contains(line), "{line} in {t}");
        }
        assert_eq!(d.build_edits(&g.edits).itch, ItchProton::default(), "nothing touched, nothing saved");
        d.itch.program = Some("/g/b.exe".into());
        d.itch.proton = Some("/protons/one".into());
        let t = texts(&mut d);
        assert!(t.contains("b.exe") && !t.contains("a.exe"), "{t}");
        assert_eq!(d.build_edits(&g.edits).itch.program.as_deref(), Some(Path::new("/g/b.exe")));
        // With the itch app there is nothing to set.
        d.launch_via = Some("itch".into());
        assert_eq!(texts(&mut d), "");
        d.itch.prefix = Some("/p".into());
        assert!(texts(&mut d).contains("are kept apart"), "it was started with Proton before");
    }

    #[test]
    fn why_it_stays_with_the_app_is_said_and_an_unknown_program_must_be_chosen() {
        let g = game(Some(ItchHeld::NoProgram));
        let mut d = EditDlg::from_game(&g, 0);
        assert_eq!(texts(&mut d).trim(), ItchHeld::NoProgram.why());
        assert!(d.problem().is_none());
        d.launch_via = Some("proton".into());
        assert!(texts(&mut d).contains("Not known"));
        assert!(d.problem().is_some());
        d.itch.program = Some("/g/b.exe".into());
        assert!(d.problem().is_none());
        assert!(!texts(&mut d).contains(ItchHeld::NoProgram.why()), "it is chosen");

        let mut l = g.clone();
        assert_eq!((l.starts_with().as_str(), l.launch_vias()), ("Automatic (itch app)", vec!["itch"]));
        l.edits.itch.program = Some("/g/b.exe".into());
        assert_eq!(l.launch_vias(), ["itch", "proton"]);
        l.edits.launch_via = Some("itch".into());
        assert_eq!((l.starts_with().as_str(), l.starts_with_note()), ("itch app", None));
        assert_eq!(game(None).starts_with_note(), Some(ITCH_UPDATES));
    }
}
