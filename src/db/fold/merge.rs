//! What the user set on two rows of one game, merged field by field when one row folds into the
//! other ([`super::fold_into`]): the row that goes fills what the row that stays left empty, the
//! row that stays keeps its own value where both have one, notes are joined, and lists (links,
//! actions, ROMs) and per-option maps (game options, emulator switches) take both rows' entries.
//! Each function returns the fields where the row that goes had a value of its own that couldn't
//! be kept (the caller logs their names, never the values).

use crate::model::{Art, GameAction, GameScripts, PlayChoice, UserEdits};
use std::collections::BTreeMap;

/// Fill the empty picture slots of `to` from `from`.
pub(super) fn art(to: &mut Art, from: &Art) -> Vec<&'static str> {
    // Every slot is named, so a new one can't be left out by mistake.
    let Art { cover, hero, logo, icon, banner, video } = from;
    let mut kept = vec![];
    for (name, mine, theirs) in [
        ("cover", &to.cover, cover),
        ("hero", &to.hero, hero),
        ("logo", &to.logo, logo),
        ("icon", &to.icon, icon),
        ("banner", &to.banner, banner),
        ("video", &to.video, video),
    ] {
        if mine.is_some() && theirs.is_some() && mine != theirs {
            kept.push(name);
        }
    }
    to.fill_from(from);
    kept
}

/// Whether the row that stays shows the same pictures as the row that goes did.
#[derive(Clone, Copy)]
pub(super) struct SamePictures {
    pub logo: bool,
    /// [`Art::background`].
    pub background: bool,
}

/// Merge the edits of the row that goes (`from`) into those of the row that stays (`to`). Where
/// the logo is and how the background is cropped move only with their picture (`same`).
pub(super) fn edits(to: &mut UserEdits, mut from: UserEdits, same: SamePictures) -> Vec<&'static str> {
    to.migrate();
    from.migrate();
    let mut kept = vec![];
    // Every field is named, so one added later has to be merged here before this builds.
    let UserEdits {
        sort_name,
        platform,
        description,
        developer,
        publisher,
        genres,
        features,
        release_year,
        release_date,
        series,
        age_rating,
        region,
        completion,
        user_score,
        critic_score,
        community_score,
        version,
        manual,
        notes,
        game_options,
        hdr,
        install_dir,
        folder_chosen,
        installed,
        install_size,
        launch_via,
        itch,
        links,
        hide_auto_links,
        actions,
        scripts,
        logo_placement,
        themed_logo_placement,
        logo_hidden,
        background_placement,
        emulator,
        emulator_profile,
        emulator_options,
        emulator_args,
        emulator_version,
        roms,
        play_default,
        start_file,
        ra_game_id,
        metadata_source,
        theme_video,
    } = from;
    let k = &mut kept;
    fill("sort_name", &mut to.sort_name, sort_name, k);
    fill("platform", &mut to.platform, platform, k);
    fill("description", &mut to.description, description, k);
    fill("developer", &mut to.developer, developer, k);
    fill("publisher", &mut to.publisher, publisher, k);
    fill("genres", &mut to.genres, genres, k);
    fill("features", &mut to.features, features, k);
    fill("release_year", &mut to.release_year, release_year, k);
    fill("release_date", &mut to.release_date, release_date, k);
    fill("series", &mut to.series, series, k);
    fill("age_rating", &mut to.age_rating, age_rating, k);
    fill("region", &mut to.region, region, k);
    fill("completion", &mut to.completion, completion, k);
    fill("user_score", &mut to.user_score, user_score, k);
    fill("critic_score", &mut to.critic_score, critic_score, k);
    fill("community_score", &mut to.community_score, community_score, k);
    fill("version", &mut to.version, version, k);
    fill("manual", &mut to.manual, manual, k);
    join_notes(&mut to.notes, notes);
    // `overlay` lays the row that stays over the other's: its own options win, the rest fill in.
    let options = game_options.overlay(&to.game_options);
    if options.overlay(&game_options) != options {
        k.push("game_options");
    }
    to.game_options = options;
    to.hdr |= hdr;
    // (It says something of the folder it came with.)
    if to.install_dir.is_none() || to.install_dir == install_dir {
        to.folder_chosen |= folder_chosen;
    }
    fill("install_dir", &mut to.install_dir, install_dir, k);
    fill("installed", &mut to.installed, installed, k);
    fill("install_size", &mut to.install_size, install_size, k);
    fill("launch_via", &mut to.launch_via, launch_via, k);
    if to.itch.is_default() {
        to.itch = itch;
    } else if !itch.is_default() && to.itch != itch {
        k.push("itch");
    }
    union(&mut to.links, links);
    to.hide_auto_links |= hide_auto_links;
    let their_actions = actions.clone();
    union(&mut to.actions, actions);
    merge_scripts(&mut to.scripts, scripts, k);
    if same.logo {
        fill("logo_placement", &mut to.logo_placement, logo_placement, k);
        fill("themed_logo_placement", &mut to.themed_logo_placement, themed_logo_placement, k);
        to.logo_hidden |= logo_hidden;
    } else {
        leave("logo_placement", &to.logo_placement, logo_placement, k);
        leave("themed_logo_placement", &to.themed_logo_placement, themed_logo_placement, k);
        if logo_hidden && !to.logo_hidden {
            k.push("logo_hidden");
        }
    }
    if same.background {
        fill("background_placement", &mut to.background_placement, background_placement, k);
    } else {
        leave("background_placement", &to.background_placement, background_placement, k);
    }
    fill("emulator", &mut to.emulator, emulator, k);
    fill("emulator_profile", &mut to.emulator_profile, emulator_profile, k);
    merge_map("emulator_options", &mut to.emulator_options, emulator_options, k);
    fill_text("emulator_args", &mut to.emulator_args, emulator_args, k);
    fill("emulator_version", &mut to.emulator_version, emulator_version, k);
    union(&mut to.roms, roms);
    // "Always use this" names an action by its place in the list, which the actions moving over
    // changed.
    let play_default = play_default.and_then(|c| moved_choice(c, &their_actions, &to.actions));
    fill("play_default", &mut to.play_default, play_default, k);
    fill("start_file", &mut to.start_file, start_file, k);
    fill("ra_game_id", &mut to.ra_game_id, ra_game_id, k);
    fill("metadata_source", &mut to.metadata_source, metadata_source, k);
    fill("theme_video", &mut to.theme_video, theme_video, k);
    kept
}

/// The row that goes's "Always use this" `c` once its actions (`from`) are among `to`: the same
/// action at its new place. None when it named an action the row didn't have.
fn moved_choice(mut c: PlayChoice, from: &[GameAction], to: &[GameAction]) -> Option<PlayChoice> {
    if let Some(i) = c.action {
        let action = from.get(i)?;
        c.action = Some(to.iter().position(|a| a == action)?);
    }
    Some(c)
}

fn fill<T: PartialEq>(name: &'static str, to: &mut Option<T>, from: Option<T>, kept: &mut Vec<&'static str>) {
    let Some(from) = from else { return };
    match to {
        None => *to = Some(from),
        Some(mine) if *mine != from => kept.push(name),
        Some(_) => {}
    }
}

/// `from` is left behind (made for another picture): named when it differs from `to`.
fn leave<T: PartialEq>(name: &'static str, to: &Option<T>, from: Option<T>, kept: &mut Vec<&'static str>) {
    if from.is_some() && *to != from {
        kept.push(name);
    }
}

fn fill_text(name: &'static str, to: &mut String, from: String, kept: &mut Vec<&'static str>) {
    if to.trim().is_empty() {
        *to = from;
    } else if !from.trim().is_empty() && from != *to {
        kept.push(name);
    }
}

/// Both rows' notes, each text once.
fn join_notes(to: &mut String, from: String) {
    let (mine, theirs) = (to.trim(), from.trim());
    if theirs.is_empty() || mine.contains(theirs) {
        return;
    }
    if theirs.contains(mine) {
        *to = from;
    } else {
        *to = format!("{mine}\n\n{theirs}");
    }
}

fn union<T: PartialEq>(to: &mut Vec<T>, from: Vec<T>) {
    for x in from {
        if !to.contains(&x) {
            to.push(x);
        }
    }
}

fn merge_map<V: PartialEq>(
    name: &'static str,
    to: &mut BTreeMap<String, V>,
    from: BTreeMap<String, V>,
    kept: &mut Vec<&'static str>,
) {
    for (key, v) in from {
        match to.get(&key) {
            None => {
                to.insert(key, v);
            }
            Some(mine) if *mine != v => kept.push(name),
            Some(_) => {}
        }
    }
    kept.dedup();
}

fn merge_scripts(to: &mut GameScripts, from: GameScripts, kept: &mut Vec<&'static str>) {
    let default = GameScripts::default();
    if from == default {
        return;
    }
    if *to == default {
        *to = from;
        return;
    }
    fill_text("scripts", &mut to.before_start, from.before_start, kept);
    fill_text("scripts", &mut to.after_start, from.after_start, kept);
    fill_text("scripts", &mut to.after_exit, from.after_exit, kept);
    if to.use_global != from.use_global {
        kept.push("scripts");
    }
    kept.dedup();
}
