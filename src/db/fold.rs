//! Folding one library row into another when both are the same game (a second copy of a ROM,
//! a RomM game now on disk, a shortcut into another library's game).
//!
//! What the user gave the row that goes moves to the row that stays: favourite, playtime and
//! play count (added up; playtime the larger of the two where both rows count the same hours),
//! last played (the later one), tags (both sets), custom name, rating, launch / controller
//! overrides (each only where the row that stays has none of its own), own artwork and edits
//! (field by field, [`merge`]), its play sessions, and its places in the user's collections.
//!
//! Whether the game that stays is hidden depends on the fold. A shortcut or a Lutris copy of
//! another library's game ([`fold_shortcut`], [`fold_same_hours`]) leaves the game hidden only
//! when both rows were: hiding the extra copy was the way to tidy the list, and so was hiding the
//! one that stays while keeping the other in view. A row a scan lists again later (Steam left the
//! game out once, Steam was switched off for a while) starts out hidden when the game it is a copy
//! of is hidden (`Db::merge_scan`), so folding it back keeps the game hidden. Every other fold (a
//! RomM game now on disk, a second copy of a ROM, a game an add-on claims) leaves the game that
//! stays hidden or in view as it was: the row that goes was in view because a scan listed it, not
//! because the user put it there.
//! Fetched artwork / metadata move only when the row that stays has none.

use crate::model::{Art, UserEdits, sort_key};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

/// Move what the user gave row `from` to row `to`, then delete `from`.
pub(super) fn fold_into(conn: &Connection, from: i64, to: i64) -> Result<()> {
    fold_rows(conn, from, to, Count::Add, Hidden::Kept)
}

/// [`fold_into`] for a shortcut into another library's game: the game stays hidden only when
/// both rows were (see the module docs).
pub(super) fn fold_shortcut(conn: &Connection, from: i64, to: i64) -> Result<()> {
    fold_rows(conn, from, to, Count::Add, Hidden::Both)
}

/// [`fold_into`] for a game an add-on claims again (`scan::claims`): its row came back while
/// the add-on stopped claiming it, with the hours its library counts, which already moved to
/// the add-on game the first time. Playtime is the larger of the two instead of added up; play
/// counts (Lodestar's own launches of each row) still add up.
pub(super) fn fold_claimed(conn: &Connection, from: i64, to: i64) -> Result<()> {
    fold_rows(conn, from, to, Count::Larger, Hidden::Kept)
}

/// [`fold_into`] for a row whose hours the game that stays counts too: a Steam game Lutris lists
/// (its Steam runner starts the game through Steam), or a shortcut that starts a Steam game.
/// Steam counts every hour of a game started through it, so the row's hours are among the Steam
/// game's own. Playtime is the larger of the two instead of added up, so folding the row again
/// after it came back (Steam left the game out for a scan) adds nothing; play counts (Lodestar's
/// own launches of each row) still add up. The game stays hidden only when both rows were.
pub(super) fn fold_same_hours(conn: &Connection, from: i64, to: i64) -> Result<()> {
    fold_rows(conn, from, to, Count::Larger, Hidden::Both)
}

/// How the playtime of two rows combines.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Count {
    Add,
    Larger,
}

/// Whether the game that stays is hidden.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hidden {
    /// Only when both rows were.
    Both,
    /// As it was (the row that goes was in view because a scan listed it).
    Kept,
}

fn fold_rows(conn: &Connection, from: i64, to: i64, count: Count, hidden: Hidden) -> Result<()> {
    move_user_data(conn, from, to, count, hidden)?;
    super::sessions::move_sessions(conn, from, to)?;
    super::played::move_played(conn, from, to)?;
    replace_in_collections(conn, from, Some(to))?;
    conn.execute("DELETE FROM games WHERE id = ?1", [from])?;
    Ok(())
}

#[derive(Default)]
struct UserData {
    favorite: bool,
    playtime: i64,
    /// The part of it that its launcher doesn't count.
    own_secs: i64,
    play_count: i64,
    last_played: Option<i64>,
    user_name: Option<String>,
    user_rating: Option<i64>,
    tags: Vec<String>,
    user_art: String,
    /// The scanner's pictures.
    art: String,
    launch_override: Option<String>,
    controller_override: Option<String>,
    edits: String,
    fetched_at: Option<i64>,
    fetched_art: String,
    fetched_meta: String,
    added: Option<i64>,
    hidden: bool,
}

fn read(conn: &Connection, id: i64) -> Result<UserData> {
    Ok(conn.query_row(
        "SELECT favorite, playtime_secs, play_count, last_played, user_name, user_rating, tags_json, user_art_json, \
         launch_override_json, controller_override, edits_json, fetched_at, fetched_art_json, fetched_meta_json, added, \
         hidden, art_json, own_secs FROM games WHERE id = ?1",
        [id],
        |r| {
            Ok(UserData {
                favorite: r.get::<_, i64>(0)? != 0,
                playtime: r.get(1)?,
                play_count: r.get(2)?,
                last_played: r.get(3)?,
                user_name: r.get(4)?,
                user_rating: r.get(5)?,
                tags: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default(),
                user_art: r.get(7)?,
                launch_override: r.get(8)?,
                controller_override: r.get(9)?,
                edits: r.get(10)?,
                fetched_at: r.get(11)?,
                fetched_art: r.get(12)?,
                fetched_meta: r.get(13)?,
                added: r.get(14)?,
                hidden: r.get::<_, i64>(15)? != 0,
                art: r.get(16)?,
                own_secs: r.get(17)?,
            })
        },
    )?)
}

/// Log what the row that goes had set where the row that stays has its own (names only).
fn log_kept(from: i64, to: i64, what: &str, kept: &[&str]) {
    if !kept.is_empty() {
        log::info!(
            "library: game {to} kept its own {what} ({}) over those of game {from}, folded into it",
            kept.join(", ")
        );
    }
}

impl UserData {
    /// The pictures the row shows: its own, else the scanner's, else fetched ones.
    fn pictures(&self) -> Art {
        let mut art: Art = super::json_or_default(&self.user_art);
        art.fill_from(&super::json_or_default(&self.art));
        art.fill_from(&super::json_or_default(&self.fetched_art));
        art
    }
}

/// The settings both rows set, each to its own value: the row that stays keeps its own.
fn kept_settings(mine: &UserData, theirs: &UserData) -> Vec<&'static str> {
    fn both_set<T: PartialEq>(mine: &Option<T>, theirs: &Option<T>) -> bool {
        mine.is_some() && theirs.is_some() && mine != theirs
    }
    [
        ("user_name", both_set(&mine.user_name, &theirs.user_name)),
        ("user_rating", both_set(&mine.user_rating, &theirs.user_rating)),
        ("launch_override", both_set(&mine.launch_override, &theirs.launch_override)),
        ("controller_override", both_set(&mine.controller_override, &theirs.controller_override)),
    ]
    .into_iter()
    .filter_map(|(name, conflict)| conflict.then_some(name))
    .collect()
}

fn empty_json(s: &str) -> bool {
    matches!(s.trim(), "" | "{}" | "null")
}

/// Row `old` goes (folded into `new`, or deleted): its place in the manual collections goes to
/// `new` (or it leaves them). SQLite may give a deleted row's id to a new game, which would
/// otherwise turn up in the collection.
pub(super) fn replace_in_collections(conn: &Connection, old: i64, new: Option<i64>) -> Result<()> {
    use crate::library::user;
    let Some(s) =
        conn.query_row("SELECT value FROM kv WHERE key = ?1", [user::KV], |r| r.get::<_, String>(0)).optional()?
    else {
        return Ok(());
    };
    let mut colls = user::parse(&s);
    if user::replace_in(&mut colls, old, new) {
        conn.execute("UPDATE kv SET value = ?2 WHERE key = ?1", params![user::KV, serde_json::to_string(&colls)?])?;
    }
    Ok(())
}

/// Move what the user gave row `from` onto row `to` (see the module docs).
fn move_user_data(conn: &Connection, from: i64, to: i64, count: Count, hidden: Hidden) -> Result<()> {
    let a = read(conn, from)?;
    let mut b = read(conn, to)?;
    let their_pictures = a.pictures();
    b.favorite |= a.favorite;
    if hidden == Hidden::Both {
        b.hidden &= a.hidden;
    }
    b.playtime = match count {
        Count::Add => b.playtime.max(0).saturating_add(a.playtime.max(0)),
        Count::Larger => b.playtime.max(a.playtime).max(0),
    };
    b.own_secs = match count {
        Count::Add => b.own_secs.saturating_add(a.own_secs),
        Count::Larger => b.own_secs.max(a.own_secs),
    };
    b.play_count = b.play_count.max(0).saturating_add(a.play_count.max(0));
    b.last_played = match (b.last_played, a.last_played) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, y) => x.or(y),
    };
    log_kept(from, to, "settings", &kept_settings(&b, &a));
    let renamed = b.user_name.is_none() && a.user_name.is_some();
    b.user_name = b.user_name.or(a.user_name);
    b.user_rating = b.user_rating.or(a.user_rating);
    for t in a.tags {
        if !b.tags.contains(&t) {
            b.tags.push(t);
        }
    }
    if empty_json(&b.user_art) {
        b.user_art = a.user_art;
    } else if !empty_json(&a.user_art) {
        let mut art: Art = super::json_or_default(&b.user_art);
        let kept = merge::art(&mut art, &super::json_or_default(&a.user_art));
        log_kept(from, to, "pictures", &kept);
        b.user_art = serde_json::to_string(&art)?;
    }
    b.launch_override = b.launch_override.or(a.launch_override);
    b.controller_override = b.controller_override.or(a.controller_override);
    if b.fetched_at.is_none() && a.fetched_at.is_some() {
        b.fetched_at = a.fetched_at;
        b.fetched_art = a.fetched_art;
        b.fetched_meta = a.fetched_meta;
    }
    // A logo's place and a background's crop were made for one picture: they move only where the
    // game that stays shows the same one.
    let pictures = b.pictures();
    let same = merge::SamePictures {
        logo: pictures.logo == their_pictures.logo,
        background: pictures.background() == their_pictures.background(),
    };
    if !empty_json(&a.edits) {
        if empty_json(&b.edits) && same.logo && same.background {
            b.edits = a.edits;
        } else {
            let mut edits =
                if empty_json(&b.edits) { UserEdits::default() } else { super::edits_from_json(&b.edits, to) };
            let kept = merge::edits(&mut edits, super::edits_from_json(&a.edits, from), same);
            log_kept(from, to, "edits", &kept);
            b.edits = serde_json::to_string(&edits)?;
        }
    }
    b.added = match (b.added, a.added) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, y) => x.or(y),
    };
    conn.execute(
        "UPDATE games SET favorite=?2, playtime_secs=?3, play_count=?4, last_played=?5, user_name=?6, user_rating=?7, \
         tags_json=?8, user_art_json=?9, launch_override_json=?10, controller_override=?11, edits_json=?12, \
         fetched_at=?13, fetched_art_json=?14, fetched_meta_json=?15, added=COALESCE(?16, added), hidden=?17, own_secs=?18 WHERE id=?1",
        params![
            to,
            b.favorite as i64,
            b.playtime,
            b.play_count,
            b.last_played,
            b.user_name,
            b.user_rating,
            serde_json::to_string(&b.tags)?,
            b.user_art,
            b.launch_override,
            b.controller_override,
            b.edits,
            b.fetched_at,
            b.fetched_art,
            b.fetched_meta,
            b.added,
            b.hidden as i64,
            b.own_secs,
        ],
    )?;
    if renamed && let Some(n) = &b.user_name {
        conn.execute("UPDATE games SET sort_name = ?2 WHERE id = ?1", params![to, sort_key(n)])?;
    }
    Ok(())
}

mod merge;
#[cfg(test)]
mod tests;
