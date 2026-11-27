//! A theme's folder: where its files are. A `Theme` holds one (`Theme::new`), and only
//! `ThemeFolder::open` makes one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug)]
pub struct ThemeFolder {
    path: PathBuf,
}

impl ThemeFolder {
    pub fn open(dir: PathBuf) -> Arc<ThemeFolder> {
        Arc::new(ThemeFolder { path: dir })
    }

    /// The folder as it was given (a link the player made stays a link).
    pub fn path(&self) -> &Path {
        &self.path
    }
}
