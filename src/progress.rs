//! How far something long is, for whichever window shows it: a store app that is set up, a game
//! that a store loads.

/// What it does now, and how much of that is done.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// One line: "Getting the installer: 3 of about 5 MB".
    pub says: String,
    /// 0 to 1. None: not known, or nothing to measure.
    pub part: Option<f32>,
    /// What happened so far, the newest last.
    pub lines: Vec<String>,
}
