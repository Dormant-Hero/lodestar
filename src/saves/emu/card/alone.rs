//! One game's saves out of a card's backup, without the other games': how an emulator's cards are made anew for it, and
//! why not. (What is around that is [`crate::saves::worker::one_game`]'s.)

use super::Maker;

/// From the card here, the backup's, and names of saves: a new card.
type Put = fn(Vec<u8>, Vec<u8>, &[String]) -> Result<Vec<u8>, No>;
/// Of the card before, the backup's, the new one, and names of saves: whether the new one is right.
type Check = fn(&[u8], &[u8], &[u8], &[String]) -> Result<(), Wrong>;
/// Of the card here, the backup's, and names of saves: whether they are the same on both.
type IsThere = fn(&[u8], &[u8], &[String]) -> Result<bool, Wrong>;

/// How the cards of an emulator are made anew. All of it works in memory, on the bytes of whole cards.
pub struct Alone {
    /// The card here with the named saves as they are on the card in the backup.
    pub put: Put,
    /// The card before, the backup's and the new one: Err when the new one isn't exactly that. It shares nothing with
    /// `put`.
    pub check: Check,
    /// The named saves are the same on both cards already.
    pub is_there: IsThere,
    /// Where the player deletes a save, for "Delete a save you don't need first, in …".
    pub delete_in: &'static str,
    /// A card may be a folder too.
    pub folders: bool,
}

/// Why a new card isn't right, for the log: no names, no contents.
pub type Wrong = &'static str;

/// Why a game can't be put on the card by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum No {
    /// So many bytes too few are free on the card.
    Room(u64),
    /// The card has as many saves as its list can hold.
    Full,
    /// What is on the card here doesn't add up.
    Card,
    /// … in the backup.
    Backup,
    /// Something was being written on the card here when it stopped (`true`), or on the backup's.
    CutOff(bool),
    /// A game takes such a save only on the card it was made on, and the one here is another, or was formatted since.
    Tied,
    /// Names on one of the two cards are in Japanese writing, and on the other they aren't.
    Writing,
    /// The game keeps its saves in a way that isn't known to go back alone.
    Kept,
}

impl No {
    /// What to say of a card of `m`, before "Nothing was changed".
    pub fn line(&self, m: &Maker) -> String {
        let e = m.name;
        match self {
            No::Room(short) => format!(
                "The card has too little free room for this game's saves: {} more is needed. {}",
                crate::saves::size_label(*short),
                delete_one(m)
            ),
            No::Full => format!("There are as many saves on the card as fit in its list. {}", delete_one(m)),
            No::Card => "The card here is damaged, so one game alone can't be put on it safely. The whole card can \
                         still be restored."
                .into(),
            No::Backup => "The card in this backup is damaged, so one game alone can't be taken from it safely. The \
                           whole card can still be restored."
                .into(),
            No::CutOff(true) => format!(
                "The last time something was saved on the card here, it was cut off. Start a game with this card in {e} \
                 once, which repairs it, close {e} and try again."
            ),
            No::CutOff(false) => "Something was being saved on the card when this backup was made, so one game alone \
                                  can't be taken from it safely. Choose another backup, or restore the whole card."
                .into(),
            No::Tied => "This game's saves only work on the card they were made on. The card here is another one, or \
                         was formatted since. The whole card can still be restored."
                .into(),
            No::Writing => {
                "One of the two cards, the one here or the one in the backup, is for Japanese games and the \
                            other isn't, so one game alone can't go from one to the other. The whole card can still \
                            be restored."
                    .into()
            }
            No::Kept => "This game's saves are kept in a way Lodestar can't put back alone. The whole card can still \
                         be restored."
                .into(),
        }
    }
}

fn delete_one(m: &Maker) -> String {
    let at = m.one_game.as_ref().map_or(m.name, |a| a.delete_in);
    format!("Delete a save you don't need first, in {at}.")
}
