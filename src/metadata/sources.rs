//! The metadata sources: the stores that supply a game's description, genres, companies and
//! release date. Settings → Metadata → Metadata sources lists them in the order they are asked
//! (`MetaList`, saved as `MetadataConfig::meta_source_order` / `meta_sources_off`); the first
//! that knows the game fills those fields. IGDB and Wikipedia aren't in the list: they keep their
//! own switches and fill what the stores leave empty, as before.
//!
//! Which store is asked for a game, and how, follows these rules in this order (the code:
//! `MetadataConfig::meta_source_on`, `Job::store_allowed`, `metadata::title_search`):
//! 1. A store switched off in the list is never asked. Steam also needs the Steam store checkbox
//!    (`steam_store`), which rules everything Steam: art, ProtonDB and the store page.
//! 2. A store picked for the game in Edit Game Details (`UserEdits::metadata_source`) is the only
//!    store asked for it.
//! 3. A store that knows the game by id (a Steam game's appid) is asked by id, never by title.
//! 4. Otherwise a store is asked for the game's exact title only when the user asked: the title
//!    switch (`match_by_title`, PC games only), Download metadata… for that game, or a store
//!    picked for that game. A title is never sent to a store unasked.
//! 5. IGDB and Wikipedia come after the stores whatever the above says, under their own switches.

use crate::config::{MetadataConfig, Named, SourceList};
use serde::{Deserialize, Serialize};

/// A store that supplies metadata. Saved by its lower-case key (`UserEdits::metadata_source`),
/// shown by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MetaSource {
    Steam,
}

impl MetaSource {
    /// Every source, in the built-in order.
    pub const ALL: [MetaSource; 1] = [MetaSource::Steam];

    pub fn name(self) -> &'static str {
        match self {
            MetaSource::Steam => "Steam",
        }
    }

    /// One line for Settings: what the source has.
    pub fn blurb(self) -> &'static str {
        match self {
            MetaSource::Steam => "Description, genres, developer, publisher, release date and features",
        }
    }
}

impl Named for MetaSource {
    fn name(self) -> &'static str {
        MetaSource::name(self)
    }
}

/// The metadata source list of Settings → Metadata.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MetaList;

impl SourceList for MetaList {
    type Source = MetaSource;
    fn default_order(self) -> &'static [MetaSource] {
        &MetaSource::ALL
    }
    fn order(self, cfg: &MetadataConfig) -> &[String] {
        &cfg.meta_source_order
    }
    fn order_mut(self, cfg: &mut MetadataConfig) -> &mut Vec<String> {
        &mut cfg.meta_source_order
    }
    fn off(self, cfg: &MetadataConfig) -> Vec<String> {
        cfg.meta_sources_off.clone()
    }
    fn set_off(self, cfg: &mut MetadataConfig, off: Vec<String>) {
        cfg.meta_sources_off = off;
    }
}
