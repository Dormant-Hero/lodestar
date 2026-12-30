//! The games of the paired PCs in this library, for each PC that lets this one copy its games. There is a switch for it
//! per PC ([`PairedPc::shows`]), on at first: what counts is that the other PC allows it. Without a paired PC, or with
//! the switch off, nothing here asks, writes or says anything.
//!
//! What a PC said it has is kept ([`lists`]), so its games are there while it is off. They come and go without a word.

use crate::db::Db;
use crate::db::sharing::PairedPc;
use crate::sharing::games::Shown;
use crate::sharing::lists;
use std::path::Path;

/// The library has the games of those lists now, and no others (after each scan, and when a list changed). Whether that
/// changed anything.
pub fn merge(db: &mut Db, data: &Path) -> anyhow::Result<bool> {
    let pcs: Vec<PairedPc> = db.paired_pcs()?.into_iter().filter(|p| p.shows).collect();
    let all: Vec<Vec<Shown>> = pcs.iter().map(|p| lists::of(data, p.id, &p.key).unwrap_or_default()).collect();
    // (What can't be copied isn't offered.)
    let ready: Vec<Vec<&Shown>> = all.iter().map(|games| games.iter().filter(|g| g.ready).collect()).collect();
    db.merge_paired(&pcs.iter().zip(ready).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests;
