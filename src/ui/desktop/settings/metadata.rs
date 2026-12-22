//! Settings → Metadata: where descriptions and artwork come from, in sections of rows: online
//! metadata, the metadata and artwork source lists, and the keys some sources need.

use super::rows::{self, Section, section};
use super::*;
use crate::art::SourceKind;
use crate::ui::desktop::emulation_ui::{self, row_separator};
use crate::ui::desktop::sources_ui;

pub(super) fn page(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, pal: &Pal) -> bool {
    let mut ch = false;
    ch |= section(ui, st, d, pal, Section::open("metadata.online", "Online metadata"), |ui, st, _| online(ui, st, pal));
    let lead = "Where a game's description, genres, companies and release date come from, asked in this \
                order: the first store that knows the game fills them. IGDB and Wikipedia (above) fill \
                what the stores leave empty.";
    ch |= section(
        ui,
        st,
        d,
        pal,
        Section::open("metadata.sources", "Metadata sources").lead(lead).bare(),
        |ui, st, _| {
            let mut ch = sources_ui::meta_source_list(ui, st, pal);
            ui.add_space(8.0);
            emulation_ui::card(ui, pal, |ui| ch |= store_options(ui, st, pal));
            ch
        },
    );
    let lead = "Searched in this order. Downloads take each image from the first source that knows the \
                game for sure. Sources that need a key are skipped until it is set below.";
    ch |= section(ui, st, d, pal, Section::open("metadata.art", "Artwork sources").lead(lead).bare(), |ui, st, _| {
        sources_ui::source_list(ui, st, pal)
    });
    let sgdb = if st.config.metadata.steamgriddb_key.as_deref().is_some_and(|k| !k.trim().is_empty()) {
        "key set"
    } else {
        "no key"
    };
    // "Needs an API key — set it up below" in the list above (this frame or an earlier one):
    // open the section with that key and bring it into view.
    let wanted = sources_ui::scroll_wanted(ui);
    let sgdb_wanted = wanted.as_deref() == Some(SourceKind::SteamGridDb.name());
    if sgdb_wanted {
        sources_ui::take_scroll(ui, SourceKind::SteamGridDb);
        d.reveal = Some("metadata.steamgriddb".into());
    }
    if wanted.as_deref().is_some_and(|n| n == SourceKind::Igdb.name() || n == SourceKind::TheGamesDb.name()) {
        // Opened here; the key's own part scrolls itself into view once it has opened.
        d.opened.insert("metadata.keys".into());
    }
    ch |= section(ui, st, d, pal, Section::closed("metadata.steamgriddb", "SteamGridDB").summary(sgdb), |ui, st, d| {
        steamgriddb(ui, st, d, sgdb_wanted, pal)
    });
    let keys = {
        let m = &st.config.metadata;
        let word = |k: SourceKind| if k.configured(m) { "ready" } else { "not set up" };
        format!("IGDB {} · TheGamesDB {}", word(SourceKind::Igdb), word(SourceKind::TheGamesDb))
    };
    ch |= section(
        ui,
        st,
        d,
        pal,
        Section::closed("metadata.keys", "More sources with your own key").summary(keys),
        |ui, st, d| {
            let mut ch = false;
            emulation_ui::indented(ui, |ui| {
                ui.add_space(8.0);
                ch = sources_ui::keyed_sources(ui, st, &mut d.show_key, pal);
            });
            ch
        },
    );
    ui.add_space(8.0);
    let pending = st.metadata.pending();
    if pending > 0 {
        ui.horizontal(|ui| {
            {
                let c = ui.visuals().strong_text_color();
                crate::ui::widgets::lazy_spinner(ui, 16.0, c);
            }
            ui.label(RichText::new(format!("{pending} lookups queued")).color(pal.dim));
        });
    }
    ch
}

/// Online metadata: the Steam store, artwork after a scan, IGDB and Wikipedia. Returns "changed".
fn online(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let mut ch = false;
    let m = &mut st.config.metadata;
    ch |= rows::switch(
        ui,
        pal,
        "Fetch missing covers and descriptions from the Steam store",
        "Steam games, no account needed",
        None,
        &mut m.steam_store,
    );
    row_separator(ui, pal);
    ch |= rows::switch(
        ui,
        pal,
        "Find artwork for new games without any after a scan",
        "",
        Some(
            "Each game is looked up once per source, by its name (or its Steam / GOG id), in the \
             order below. Only exact matches are used, and art a game already has is never replaced.",
        ),
        &mut st.config.art.auto_fill,
    );
    row_separator(ui, pal);
    let m = &mut st.config.metadata;
    let igdb_ready = m.igdb_credentials().is_some();
    ch |= rows::switch(
        ui,
        pal,
        "Fill in missing descriptions, genres, release dates, scores and series from IGDB",
        if igdb_ready { "" } else { "Needs IGDB set up below (a free Twitch application)" },
        Some("Only exact matches; what a game already has (and your own edits) is kept."),
        &mut m.igdb_metadata,
    );
    row_separator(ui, pal);
    ch |= rows::switch(
        ui,
        pal,
        "Fill in missing descriptions from Wikipedia",
        "No account needed",
        Some(
            "Asked after the Steam store and IGDB. Only the game's own English article is used \
             (not a film or book of the same name); the game page links to it.",
        ),
        &mut m.wikipedia,
    );
    if m.wikipedia {
        row_separator(ui, pal);
        ch |= rows::switch(
            ui,
            pal,
            "Prefer Wikipedia's description",
            "",
            Some(
                "Use the Wikipedia article's text even when the Steam store or IGDB has a \
                 description. Descriptions you wrote yourself are always kept.",
            ),
            &mut m.prefer_wikipedia,
        );
    }
    ch
}

/// Under the metadata sources: matching by title, store descriptions and store clips. Returns
/// "changed".
fn store_options(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    let mut ch = false;
    // Pointless while no source in the list can run; the reason is the step to take.
    let no_source = st.config.metadata.no_meta_source().map(|why| why.in_settings());
    let m = &mut st.config.metadata;
    ui.add_enabled_ui(no_source.is_none(), |ui| {
        ch |= rows::switch(
            ui,
            pal,
            "Also match non-Steam games by exact title",
            no_source.unwrap_or(""),
            Some(
                "PC games from other stores, launchers and folders that lack details (a description, \
                 developer, genres or year) are looked up in the sources above by their exact title too. \
                 Only one exact match counts, and a year in the name (or one the game already has) must \
                 agree. Off: a game's title is sent to a store only when you ask for that game (Download \
                 metadata…, or a store picked under Metadata from in Edit Game Details).",
            ),
            &mut m.match_by_title,
        );
        row_separator(ui, pal);
        ch |= rows::switch(
            ui,
            pal,
            "Show store descriptions with their pictures and clips",
            no_source.unwrap_or(""),
            Some(
                "Steam games: the game page shows the store's full description, with its headings, \
                 pictures and short clips, instead of the short summary. It is fetched from the store \
                 the first time you open a game's page; clips play only when ffmpeg is installed. \
                 Off: the short description, as before.",
            ),
            &mut m.rich_descriptions,
        );
    });
    row_separator(ui, pal);
    ch |= store_clips(ui, st, pal);
    ch
}

/// SteamGridDB: where to get a key, the key, whether it works, and where keys are kept.
fn steamgriddb(ui: &mut Ui, st: &mut AppState, d: &mut SettingsDlg, wanted: bool, pal: &Pal) -> bool {
    let mut ch = false;
    rows::note(
        ui,
        pal,
        "With an API key, art for non-Steam games is looked up on SteamGridDB (steamgriddb.com → Preferences → API). \
         Copy the key there and paste it here with Ctrl+V.",
    );
    emulation_ui::indented(ui, |ui| {
        if crate::ui::desktop::dialogs::link_text(
            ui,
            "Open steamgriddb.com → API",
            "https://www.steamgriddb.com/profile/preferences/api",
            pal,
        ) {
            st.open_url("https://www.steamgriddb.com/profile/preferences/api");
        }
        let key = d.key_edit.get_or_insert_with(|| st.config.metadata.steamgriddb_key.clone().unwrap_or_default());
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(key)
                    .password(!d.show_key)
                    .hint_text("API key")
                    .desired_width(340.0)
                    .font(egui::TextStyle::Monospace),
            );
            if wanted {
                r.request_focus();
            }
            if ui.small_button(if d.show_key { "Hide" } else { "Show" }).clicked() {
                d.show_key = !d.show_key;
            }
            if !d.check_key && !key.trim().is_empty() && ui.small_button("Check").clicked() {
                d.check_key = true;
            }
            if r.changed() {
                let k = key.trim().to_string();
                st.config.metadata.steamgriddb_key = if k.is_empty() { None } else { Some(k) };
                d.check_key = true;
                ch = true;
            }
        });
        if d.check_key
            && let Some(c) = st.sgdb_key_check(key)
        {
            ui.horizontal(|ui| crate::ui::desktop::welcome_ui::key_status(ui, &c, pal));
        }
        sources_ui::keys_place(ui, st, pal);
    });
    ch
}

/// Steam store clips as the games' videos, with how many games have one and Download now.
fn store_clips(ui: &mut Ui, st: &mut AppState, pal: &Pal) -> bool {
    use crate::ui::controller::settings::STORE_CLIPS_NOW;
    let steam = st.config.metadata.steam_store;
    let mut changed = false;
    ui.add_enabled_ui(steam, |ui| {
        changed = rows::switch(
            ui,
            pal,
            "Download a short store clip for each Steam game, for themes that play game videos",
            if steam { "" } else { "Needs the Steam store switched on above" },
            Some(
                "Steam games get a silent clip from their store page as their video: the short looping clip \
                 some store pages show, or 30 seconds of the trailer (up to 16 MB). Controller themes that \
                 play game videos show it; a video you add yourself always comes first. Playing them needs \
                 ffmpeg. Off: the clips are removed again.",
            ),
            &mut st.config.metadata.store_clips,
        );
    });
    if steam && st.config.metadata.store_clips {
        row_separator(ui, pal);
        let n = st.store_clip_count();
        let have = if n == 1 { "1 game has one".to_string() } else { format!("{n} games have one") };
        let mut now = false;
        let prefer = &mut st.config.metadata.store_clip_prefer;
        let before = *prefer;
        rows::row(ui, pal, "Clip to prefer", &have, None, |ui| {
            now = ui
                .button(STORE_CLIPS_NOW)
                .on_hover_text("Ask the store for every Steam game without a video now")
                .clicked();
            egui::ComboBox::from_id_salt("store_clip_prefer").selected_text(prefer.label()).show_ui(ui, |ui| {
                use crate::config::StoreClipPrefer as P;
                ui.selectable_value(prefer, P::Loop, P::Loop.label())
                    .on_hover_text("The store page's short looping clip, else 30 seconds of the trailer");
                ui.selectable_value(prefer, P::Trailer, P::Trailer.label())
                    .on_hover_text("30 seconds of the trailer, else the short looping clip");
            });
        });
        changed |= *prefer != before;
        if now {
            let n = st.download_store_clips_now();
            st.notify(crate::video_app::store_clips_queued_text(n));
        }
        if !crate::media::videos_available() {
            rows::warning(ui, pal, &crate::media::deps::message(crate::media::deps::Need::Video));
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(st: &mut AppState, d: &mut SettingsDlg) {
        let ctx = st.ctx().clone();
        let pal = Pal::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            page(ui, st, d, &pal);
        })
        .textures_delta
        .clear();
    }

    /// "Needs an API key — set it up below" on SteamGridDB in the artwork list opens the
    /// SteamGridDB section (folded, as it starts) and shows the key field, for this visit only.
    #[test]
    fn the_set_it_up_link_opens_the_steamgriddb_section() {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(tmp.path());
        let mut d = SettingsDlg::new(Tab::Metadata);
        let shows_field = |st: &mut AppState, d: &mut SettingsDlg| {
            let ctx = st.ctx().clone();
            let pal = Pal::default();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                page(ui, st, d, &pal);
            });
            out.textures_delta.clear();
            out.shapes.iter().any(|c| matches!(&c.shape, egui::Shape::Text(t) if t.galley.job.text == "API key"))
        };
        assert!(!shows_field(&mut st, &mut d), "folded at first");
        // What the link does, in the middle of a frame drawn before this one.
        let ctx = st.ctx().clone();
        super::sources_ui::request_scroll(&ctx, SourceKind::SteamGridDb);
        assert!(shows_field(&mut st, &mut d), "the link opens the section");
        assert!(super::sources_ui::scroll_wanted_ctx(&ctx).is_none(), "the request is used up");
        assert!(st.config.desktop.settings_open.is_empty(), "how it starts is unchanged");
    }

    /// Opening the page must not send the saved key to SteamGridDB: only an edit or Check does.
    #[test]
    fn the_saved_key_is_checked_only_when_asked() {
        let tmp = tempfile::tempdir().unwrap();
        let mut st = AppState::for_test(tmp.path());
        st.config.metadata.steamgriddb_key = Some("0123456789abcdef".into());
        let mut d = SettingsDlg::new(Tab::Metadata);
        // The key field in sight: its section open.
        d.opened.insert("metadata.steamgriddb".into());
        for _ in 0..3 {
            draw(&mut st, &mut d);
        }
        assert!(st.art_state.key_check.untouched(), "the page asked about the key on its own");
        // Check (or an edit) asks once the field stays the same a moment.
        d.check_key = true;
        draw(&mut st, &mut d);
        assert!(!st.art_state.key_check.untouched());
    }
}
