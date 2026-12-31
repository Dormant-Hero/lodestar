//! What the folded row of a paired PC says, the same in both modes: how it is set up, or what waits there for the
//! player.

use super::by_itself::CHOICES;
use super::pc_line;
use crate::app::AppState;
use crate::db::sharing::{PairedPc, SavesWith};
use crate::sharing::service::Status;

/// Beside the name of a PC while its row is folded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glance {
    pub says: String,
    /// The player is needed.
    pub asks: bool,
}

/// "Saves: when I ask · Favourites: on · May copy games: no".
pub fn set_up(pc: &PairedPc) -> String {
    let saves = CHOICES.iter().find(|c| c.0 == pc.saves).map_or("", |c| c.1);
    let mut rest = saves.chars();
    let saves: String = rest.next().into_iter().flat_map(char::to_lowercase).chain(rest).collect();
    let (steps, gives) = (if pc.in_step { "on" } else { "off" }, if pc.gives { "yes" } else { "no" });
    format!("Saves: {saves} · Favourites: {steps} · May copy games: {gives}")
}

impl AppState {
    /// What waits in the row of `pc`: saves on their way, or something the player is asked.
    pub(crate) fn waits_with(&self, pc: &PairedPc) -> Option<Glance> {
        let ex = &self.sharing.exchanges;
        if ex.busy(pc.id) {
            return Some(Glance { says: "Syncing saves…".into(), asks: false });
        }
        let open = ex.open.iter().filter(|o| o.pc() == pc.id).count();
        let says = match open {
            _ if pc.saves == SavesWith::Off => return None,
            _ if ex.offered.iter().any(|o| o.0 == pc.id) => "Wants to send its saves".into(),
            1 => "1 game needs your answer".into(),
            n if n > 1 => format!("{n} games need your answer"),
            _ if self.new_saves_of(pc).is_some() => "Has new saves".into(),
            _ if ex.sum(pc.id).is_some_and(|s| s.clear()) => "Newer saves found".into(),
            _ if self.by_itself_trouble(pc).is_some() => "Saves can't go there yet".into(),
            _ => return None,
        };
        Some(Glance { says, asks: true })
    }

    /// What the folded row says: that, or how the PC is set up.
    pub(crate) fn glance(&self, pc: &PairedPc) -> Glance {
        self.waits_with(pc).unwrap_or_else(|| Glance { says: set_up(pc), asks: false })
    }

    /// Nobody can tell `pc` from this PC, or from another paired one, by its name. `here`: where a name is changed.
    pub(crate) fn same_name_says(&self, pc: &PairedPc, here: &str) -> Option<String> {
        let name = pc.name.to_lowercase();
        let mut others = self.sharing.pcs.iter().filter(|p| p.id != pc.id);
        let same = others.any(|p| p.name.to_lowercase() == name) || self.sharing_name().to_lowercase() == name;
        same.then(|| format!("Another of your PCs has this name too. Change it on one of them{here}."))
    }

    /// What stays when a PC is removed: with the question.
    pub(crate) const REMOVED_STAY: &str = "Your games, saves, favourites and collections here stay.";

    /// … before the player is asked.
    pub(crate) const REMOVING: &str = "Nothing more goes between the two. All you have here stays.";

    /// … and what doesn't, with the question about `pc`.
    pub(crate) fn removing_ends(&self, pc: &PairedPc) -> String {
        let name = &pc.name;
        let listed = pc.shows && self.has_games_only_on(pc.id);
        let games =
            if listed { format!("Games that only {name} has disappear from your library. ") } else { "".into() };
        let used = pc.saves != SavesWith::Off;
        let saves = if used { format!("Saves that are only on {name} stay there. ") } else { "".into() };
        format!("{games}{saves}To connect again, pair the two again.")
    }

    /// The hours that were played there can stay, if there are any.
    pub(crate) fn hours_label(pc: &PairedPc) -> String {
        format!("Keep the hours played on {}", pc.name)
    }

    /// The row of the only PC opens by itself while something waits there.
    pub(crate) fn opens_itself(&self, pc: &PairedPc, status: &Status) -> bool {
        self.sharing.pcs.len() == 1 && (self.waits_with(pc).is_some() || pc_line(pc, Some(status)).1)
    }
}
