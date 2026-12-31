//! The app's side of sharing between the player's own PCs (sharing.rs): starting and stopping it
//! with its switch, this Lodestar's own key, keeping what the service tells of (paired PCs), and
//! the words the settings page shows, the same in both modes.

use crate::app::AppState;
use crate::config::secret;
use crate::db::sharing::{PairedPc, SharedNetwork};
use crate::model::{format_last_played, now_unix};
use crate::sharing::find::new_announced_name;
use crate::sharing::firewall::{self, Firewall};
use crate::sharing::home::{self, Network, NoNetwork};
use crate::sharing::identity::Identity;
use crate::sharing::pair::{Side, clean_name, digits_of};
use crate::sharing::service::{Event, PORT, Pairing, Place, Service, Start, Status, Step, Trouble, typed_address};
use saves::Exchanges;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub mod at_a_glance;
pub mod before_play;
pub mod by_itself;
pub mod copies;
pub mod games;
pub mod games_page;
pub mod in_library;
pub mod in_step;
pub mod saves;

/// A PC paired with the code that never connected since is forgotten after a day.
const HALF_PAIRED_SECS: i64 = 24 * 60 * 60;

/// How long after the switch the network this PC is on is taken for the one that is meant.
const HERE: Duration = Duration::from_secs(30);

fn half_paired(pc: &PairedPc, now: i64) -> bool {
    pc.seen.is_none() && pc.paired < now - HALF_PAIRED_SECS
}

/// This Lodestar's own key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyState {
    /// The stored keys weren't read yet.
    #[default]
    Waiting,
    Ready,
    /// It was made once, but the keyring doesn't give it back (locked, or gone).
    Missing,
    /// None could be made.
    Failed,
}

#[derive(Default)]
pub struct SharingState {
    service: Option<Service>,
    pub key: KeyState,
    pub pcs: Vec<PairedPc>,
    pub networks: Vec<SharedNetwork>,
    /// The switch was just turned on for the first time, then: share on the network this PC is on.
    here: Option<Instant>,
    /// What ran before is still ending; the next one waits, or it would find its port taken.
    ending: Option<std::thread::JoinHandle<()>>,
    /// The firewall of this PC, once looked for.
    firewall: Option<Arc<OnceLock<Option<Firewall>>>>,
    /// Saves that are got and sent.
    pub exchanges: Exchanges,
    /// … and those that go by themselves.
    pub by_itself: by_itself::ByItself,
    /// Games that are copied from the paired PCs.
    pub copies: copies::Copies,
    /// Their games in this library.
    pub in_library: in_library::InLibrary,
    /// What is the same here and there.
    pub in_step: in_step::InStep,
    /// Which games of this PC can be copied.
    pub ahead: games::ahead::Ahead,
    /// What each PC last asked for, to copy it.
    pub given: games::GivenTo,
    /// A game's start that waits for them.
    pub before_play: before_play::BeforePlay,
}

impl SharingState {
    /// What runs now (None: nothing does).
    pub fn status(&self) -> Option<Status> {
        self.service.as_ref().map(Service::status)
    }

    /// Everything ends now; what takes a moment does so on the side.
    fn stop(&mut self, ctx: &egui::Context) {
        if let Some(s) = self.service.take() {
            let (ctx, before) = (ctx.clone(), self.ending.take());
            self.ending = Some(std::thread::spawn(move || {
                drop(s);
                before.map(std::thread::JoinHandle::join);
                ctx.request_repaint();
            }));
        }
        (self.key, self.here) = (KeyState::Waiting, None);
    }
}

impl AppState {
    /// What the other PCs call this one: the player's name for it, else the system's.
    pub(crate) fn sharing_name(&self) -> String {
        clean_name(&self.config.sharing.name)
            .or_else(|| clean_name(&std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default()))
            .unwrap_or_else(|| "PC".into())
    }

    /// The switch was turned: start or stop.
    pub(crate) fn sharing_switched(&mut self) {
        self.save_config();
        self.stop_sharing();
        if self.config.sharing.enabled {
            // The network the player switches it on at is meant; later ones are asked about.
            self.sharing.here = self.db.shared_networks().is_ok_and(|n| n.is_empty()).then(Instant::now);
            self.poll_sharing();
        }
        self.saves_used_changed();
    }

    /// Start it when it should run and can, and keep what it tells of.
    pub(crate) fn poll_sharing(&mut self) {
        self.show_games_while_sharing();
        if !self.config.sharing.enabled {
            if self.sharing.service.is_some() {
                self.stop_sharing();
            }
            self.finish_taking();
            self.finish_copying();
            return;
        }
        if self.sharing.service.is_none() {
            self.start_sharing();
        }
        let Some(s) = &self.sharing.service else {
            self.finish_copying();
            return self.finish_taking();
        };
        let events: Vec<Event> = std::iter::from_fn(|| s.next_event()).collect();
        if !events.is_empty() {
            for e in events {
                self.sharing_event(e);
            }
            self.reload_sharing();
        }
        self.poll_giving();
        self.poll_ahead();
        self.poll_exchanges();
        self.poll_copies();
        self.poll_lists();
        self.poll_in_step();
        let Some(since) = self.sharing.here else { return };
        match self.sharing.status().map(|s| s.place) {
            // (Not one it comes to later, a café's: that is asked about.)
            _ if since.elapsed() > HERE => self.sharing.here = None,
            Some(Place::Elsewhere(n)) => self.share_on(&n),
            None | Some(Place::Starting | Place::Nowhere(NoNetwork::NotYet)) => {}
            Some(_) => self.sharing.here = None,
        }
    }

    fn stop_sharing(&mut self) {
        let ctx = self.ctx().clone();
        self.sharing.exchanges.stop(None);
        self.sharing.copies.stop(None);
        self.note_under_way();
        self.sharing.by_itself.clear();
        self.sharing.before_play.clear();
        self.sharing.stop(&ctx);
    }

    fn sharing_event(&mut self, e: Event) {
        let now = now_unix();
        let text = |at: Option<SocketAddr>| at.map(|a| a.to_string()).unwrap_or_default();
        let kept = match e {
            Event::Paired { key, name, at } => {
                self.notify(format!("Paired with {name}"));
                self.db.add_paired_pc(&key, &name, &text(at), now)
            }
            Event::Seen { key, .. } if self.sharing.pcs.iter().any(|p| p.key == key && half_paired(p, now)) => {
                if let Some(s) = &self.sharing.service {
                    s.remove(key);
                }
                self.db.remove_paired_pc(&key)
            }
            Event::Seen { key, name, at } => self.db.paired_pc_seen(&key, &name, &text(at), now),
        };
        if let Err(e) = kept {
            log::warn!("sharing: a paired PC couldn't be kept: {e:#}");
        }
    }

    pub(crate) fn reload_sharing(&mut self) {
        // (Of an update: with save backups off no saves went anywhere.)
        if let Err(e) = self.db.settle_saves(self.config.save_backups.enabled) {
            log::warn!("sharing: {e:#}");
        }
        let pcs = self.db.paired_pcs();
        let known = pcs.is_ok();
        self.sharing.pcs = pcs.unwrap_or_default();
        if known {
            self.copies_of_gone_pcs();
            self.show_games_of_those_paired();
        }
        self.sharing.networks = self.db.shared_networks().unwrap_or_default();
        self.say_who_may_have_games();
        self.say_who_is_in_step();
        self.saves_used_changed();
    }

    fn start_sharing(&mut self) {
        if self.sharing.key == KeyState::Failed || !self.keys_read() {
            return;
        }
        if self.sharing.ending.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        self.sharing.ending = None;
        let Some(me) = self.own_sharing_key() else { return };
        if let Err(e) = self.db.forget_half_paired(now_unix() - HALF_PAIRED_SECS) {
            log::warn!("sharing: {e:#}");
        }
        self.reload_sharing();
        saves::clean(&self.paths.data_dir);
        let ctx = self.ctx().clone();
        self.sharing.service = Some(Service::start(Start {
            me,
            name: self.sharing_name(),
            // (Tests of several Lodestars run at once.)
            port: if cfg!(test) { 0 } else { PORT },
            paired: self.sharing.pcs.iter().map(|p| (p.key, p.address.parse().ok())).collect(),
            networks: self.sharing.networks.clone(),
            network: Box::new(home::now),
            wake: Box::new(move || ctx.request_repaint()),
        }));
        self.say_who_may_have_games();
        self.say_who_is_in_step();
    }

    /// This Lodestar's key: the stored one, or a new one when it never had any. One that was
    /// made but isn't there now is never replaced here: the keyring may only be locked, and the
    /// paired PCs know that key.
    fn own_sharing_key(&mut self) -> Option<Identity> {
        let recorded = match self.db.sharing_key() {
            Ok(k) => k,
            Err(e) => {
                if self.sharing.key != KeyState::Missing {
                    log::warn!("sharing: {e:#}");
                }
                self.sharing.key = KeyState::Missing;
                return None;
            }
        };
        let kept = secret(&self.config.sharing.identity_key).and_then(|t| Identity::read(t).ok());
        match (recorded, kept) {
            (Some(public), Some(me)) if me.public() == public => {
                self.sharing.key = KeyState::Ready;
                Some(me)
            }
            // Made, and Lodestar ended before it was noted.
            (None, Some(me)) => self.db.set_sharing_key(&me.public()).ok().map(|()| {
                self.sharing.key = KeyState::Ready;
                me
            }),
            (Some(_), _) => {
                self.sharing.key = KeyState::Missing;
                None
            }
            (None, None) => self.new_sharing_key(),
        }
    }

    /// Make a key (the player's click when the old one is lost, or the first start). PCs paired
    /// before know the old one, so they are forgotten.
    fn new_sharing_key(&mut self) -> Option<Identity> {
        let made = Identity::new_key().and_then(|text| Ok((Identity::read(&text)?, text)));
        let made = made.and_then(|(me, text)| {
            self.config.sharing.identity_key = Some(text);
            self.save_config();
            self.db.set_sharing_key(&me.public()).map(|()| me).map_err(|e| format!("{e:#}"))
        });
        self.sharing.key = if made.is_ok() { KeyState::Ready } else { KeyState::Failed };
        made.map_err(|e| log::warn!("sharing: no key: {e}")).ok()
    }

    /// "Make a new key": all paired PCs have to be paired again.
    pub(crate) fn replace_sharing_key(&mut self) {
        self.stop_sharing();
        self.new_sharing_key();
        self.reload_sharing();
        self.poll_sharing();
    }

    /// Share on network `n` too.
    pub(crate) fn share_on(&mut self, n: &Network) {
        self.sharing.here = None;
        let kept = new_announced_name().map_err(anyhow::Error::msg).and_then(|announced| {
            let (profile, gateway) = (n.profile.clone(), n.gateway.clone());
            self.db.share_on(&SharedNetwork { profile, gateway, name: n.name.clone(), announced })
        });
        if let Err(e) = kept {
            self.notify_error(format!("Couldn't keep the network: {e:#}"));
        }
        self.networks_changed();
    }

    pub(crate) fn stop_sharing_on(&mut self, n: &SharedNetwork) {
        if let Err(e) = self.db.stop_sharing_on(&n.profile, &n.gateway) {
            self.notify_error(format!("Couldn't remove the network: {e:#}"));
        }
        self.networks_changed();
    }

    fn networks_changed(&mut self) {
        self.reload_sharing();
        if let Some(s) = &self.sharing.service {
            s.set_networks(self.sharing.networks.clone());
        }
    }

    /// The player gave this PC another name for the others.
    pub(crate) fn sharing_name_changed(&mut self) {
        let name = self.sharing_name();
        if let Some(s) = &self.sharing.service {
            s.set_name(name);
        }
    }

    pub(crate) fn pair_a_pc(&mut self, side: Side) {
        if let Some(s) = &self.sharing.service {
            s.pair(side);
        }
    }

    pub(crate) fn stop_pairing(&mut self) {
        if let Some(s) = &self.sharing.service {
            s.stop_pairing();
        }
    }

    /// The player typed the address of the PC to pair with.
    pub(crate) fn pairing_address(&self, text: &str) -> Result<SocketAddr, String> {
        match self.sharing.status().map(|s| s.place) {
            Some(Place::On(n, _)) => typed_address(text, &n, PORT),
            _ => Err("Sharing isn't running now".into()),
        }
    }

    /// The player typed `code` for the PC at `at`.
    pub(crate) fn type_pairing_code(&mut self, at: SocketAddr, code: &str) -> Result<(), String> {
        let digits = digits_of(code).ok_or("The code has 6 digits")?;
        let s = self.sharing.service.as_ref().ok_or("Sharing isn't running now")?;
        s.type_code(at, digits);
        Ok(())
    }

    /// Remove a paired PC: it is cut off now, also while it is off itself.
    pub(crate) fn remove_paired_pc(&mut self, pc: &PairedPc) {
        if let Some(s) = &self.sharing.service {
            s.remove(pc.key);
        }
        self.sharing.exchanges.stop(Some(pc.id));
        self.sharing.copies.stop(Some(pc.id));
        if let Err(e) = self.db.remove_paired_pc(&pc.key) {
            self.notify_error(format!("Couldn't remove {}: {e:#}", pc.name));
        }
        self.note_those_being_added(pc.id);
        self.reload_sharing();
        // (Its hours went with it, or have the name they were kept under.)
        self.reload_library();
    }

    /// The command that lets the other PC in here, looked up on the side (None: not known yet, or
    /// no firewall Lodestar knows).
    pub(crate) fn firewall_command(&mut self) -> Option<String> {
        let Some(Status { place: Place::On(n, at), .. }) = self.sharing.status() else { return None };
        if home::loopback_only() {
            return None;
        }
        let ctx = self.ctx().clone();
        let look = self.sharing.firewall.get_or_insert_with(|| {
            let (found, network) = (Arc::new(OnceLock::new()), n.clone());
            let set = found.clone();
            std::thread::spawn(move || {
                let _ = set.set(firewall::running(&network));
                ctx.request_repaint();
            });
            found
        });
        Some(look.get()?.as_ref()?.command(&n, at.port()))
    }
}

/// The line about where sharing runs, and whether it is a warning.
pub fn place_line(st: &AppState) -> (String, bool) {
    match st.sharing.key {
        KeyState::Missing => {
            return (
                "Paused: your desktop's keyring didn't give back this PC's key. Unlock your keyring, or start it, and \
                 sharing goes on."
                    .into(),
                true,
            );
        }
        KeyState::Failed => return ("Lodestar couldn't make a key for this PC.".into(), true),
        KeyState::Waiting | KeyState::Ready => {}
    }
    match st.sharing.status().map(|s| s.place) {
        None | Some(Place::Starting) => ("Starting…".into(), false),
        Some(Place::On(n, _)) => (format!("On your network: {}", n.name), false),
        Some(Place::Elsewhere(n)) if st.sharing.networks.is_empty() => {
            (format!("Lodestar doesn't share on this network yet: {}", n.name), true)
        }
        Some(Place::Elsewhere(n)) => (format!("Paused: this PC is on another network now, {}", n.name), true),
        Some(Place::Nowhere(NoNetwork::Public)) => {
            ("Paused: this network isn't a home network, its addresses are open to the internet.".into(), true)
        }
        Some(Place::Nowhere(_)) => ("Paused: this PC isn't on a network.".into(), true),
        Some(Place::Failed(_, why)) => (format!("Lodestar can't be reached by other PCs: {why}"), true),
    }
}

/// The button that shares on the network this PC is on.
pub fn share_here(st: &AppState) -> &'static str {
    if st.sharing.networks.is_empty() { "Share on this network" } else { "Share on this network too" }
}

/// The line under a paired PC's name, and whether it is a warning.
pub fn pc_line(pc: &PairedPc, status: Option<&Status>) -> (String, bool) {
    let (here, seen) =
        (status.and_then(|s| s.pcs.get(&pc.key)), pc.seen.map(|t| format_last_played(Some(t)).to_lowercase()));
    let running = matches!(status, Some(Status { place: Place::On(..), .. }));
    match (here.map(|p| (p.connected, p.trouble)), seen) {
        (Some((true, _)), _) => ("Connected".into(), false),
        (Some((_, Some(Trouble::NotKnown))), _) => {
            (format!("{} no longer knows this PC. Remove it here, and pair the two again.", pc.name), true)
        }
        (Some((_, Some(Trouble::Version(true)))), _) => ("Update Lodestar on this PC to connect.".into(), true),
        (Some((_, Some(Trouble::Version(false)))), _) => (format!("Update Lodestar on {} to connect.", pc.name), true),
        (Some((_, None)), _) if running => ("Connecting…".into(), false),
        (_, Some(seen)) => (format!("Not connected. Last connected: {seen}"), false),
        (_, None) => ("Not connected yet".into(), false),
    }
}

/// What the pairing window says of `p`, and whether it is a warning.
pub fn pairing_line(p: &Pairing) -> (String, bool) {
    let said = |s: &str, warn| (s.to_string(), warn);
    let left = |n: u8| if n == 1 { "1 try is left".to_string() } else { format!("{n} tries are left") };
    match (&p.step, p.side) {
        (Step::Waiting, Side::Shows) => {
            said("On the other PC, choose Pair a PC, then Type a code, and type this one there.", false)
        }
        (Step::Waiting, Side::Types) if p.others.is_empty() => {
            said("Looking for the other PC. On it, choose Pair a PC, then Show a code.", false)
        }
        (Step::Waiting, Side::Types) => said("Type the code the other PC shows.", false),
        (Step::Trying, _) => said("Trying the code…", false),
        (Step::Wrong(n), Side::Shows) => (format!("A wrong code was typed on the other PC. {}.", left(*n)), true),
        (Step::Wrong(n), Side::Types) => (format!("That code is wrong. {}.", left(*n)), true),
        (Step::Over, _) => said("This code can't be used any more. Start again to get a new one.", true),
        (Step::NoAnswer, _) => said(
            "Can't reach the other PC. Is Lodestar open there, with a code showing? Are both on the same Wi-Fi or \
             router? A guest network keeps devices apart: use the normal one on both.",
            true,
        ),
        (Step::SameSide, _) => said("Both PCs do the same now. One has to show a code, the other to type it.", true),
        (Step::Version(true), _) => said("Update Lodestar on this PC, then pair again.", true),
        (Step::Version(false), _) => said("Update Lodestar on the other PC, then pair again.", true),
        (Step::Own, _) => said(COPY, true),
        (Step::Faked, _) => {
            said("That PC doesn't have the code it should show, so Lodestar didn't pair with it.", true)
        }
        (Step::Done(name), _) => (format!("Paired with {name}."), false),
    }
}

/// A PC is there, but it or a paired one can't be reached.
pub fn blocked(pcs: &[PairedPc], status: &Status) -> bool {
    let away =
        |pc: &PairedPc| status.pcs.get(&pc.key).is_some_and(|c| !c.connected && c.trouble == Some(Trouble::NoAnswer));
    let cant_pair = status.pairing.as_ref().is_some_and(|p| p.step == Step::NoAnswer && !p.others.is_empty());
    cant_pair || (status.others_seen > 0 && pcs.iter().any(away))
}

/// Said when another PC has this one's own key.
pub const COPY: &str = "Another PC here has the same key as this one. This may be a copy of the other PC: then make a \
                        new key on one of them.";

/// What "Experimental" means at its headings.
pub const EXPERIMENTAL_NOTE: &str = "Sharing between PCs is new and still being tried out. Keep a copy of your own of any \
                                     save you can't lose.";

/// Under "Make a new key".
pub const NEW_KEY_NOTE: &str = "All paired PCs have to be paired again.";

/// A PC is there that can't be reached: a firewall's doing, most likely.
pub const BLOCKED: &str = "Lodestar sees another PC here but can't connect to it. A firewall may block it: allow \
                           Lodestar on one of the two PCs.";

#[cfg(test)]
mod tests;
