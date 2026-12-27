//! The app's side of secrets.rs: starting the keeper with what config.toml still holds, taking
//! in what it reads, handing it the settings when they are saved, and the words Settings uses
//! for where the keys are.

use crate::app::{AppState, Mode};
use crate::secrets::{self, Bus, Fallback, Keeper, MissingWhy, Place, Report};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

/// How long quitting waits for the secrets thread to store what it was handed.
const QUIT_WAIT: Duration = Duration::from_secs(2);

/// How long to wait at start for a desktop keyring that isn't there yet, or turns Lodestar away
/// while it starts (one started at login with Lodestar may come up a moment later).
const KEYRING_WAIT: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct SecretsState {
    keeper: Option<Keeper>,
    /// The keeper has said something: the start-up steps that need the keys have run.
    pub ready: bool,
    /// The store was read: saving the settings may store and remove keys from now on.
    loaded: bool,
    /// Where the keys go (None: not known yet).
    pub place: Option<Place>,
    /// The desktop is asking the user to unlock the keyring.
    waiting: bool,
    /// Waiting for a keyring that wasn't there at start, or turned Lodestar away, to come up.
    watching: bool,
    /// No session bus could be asked for a keyring.
    no_bus: bool,
    /// Keys the keyring should hold that it didn't give back, as last reported.
    pub(crate) missing: Option<secrets::Missing>,
    /// The banner about them was shown (once a session).
    missing_said: bool,
    /// How long to wait for a keyring that isn't there at start (None: [`KEYRING_WAIT`]).
    pub(crate) watch_for: Option<Duration>,
    /// The problems last reported (each is said once).
    problems: Vec<String>,
    /// What the store holds, as last reported.
    pub(crate) held: BTreeMap<String, String>,
    /// The scan on start waits for the first report.
    scan_when_ready: bool,
    /// Settings files that are links Lodestar can't keep private, in plain words.
    links: Vec<String>,
}

/// Where the keys may go: the session bus's keyring for the real profile. A test home
/// (`LODESTAR_HOME`) keeps them in its own keys file, so test runs never read or change the
/// desktop's keyring, unless `LODESTAR_TEST_KEYRING=1` (tests against a stand-in keyring on a
/// private session bus).
pub fn keyring_bus() -> Option<Bus> {
    let test_home = std::env::var_os("LODESTAR_HOME").is_some();
    (!test_home || std::env::var_os("LODESTAR_TEST_KEYRING").is_some_and(|v| v == "1")).then_some(Bus::Session)
}

/// The `application` attribute of Lodestar's keyring items; a test home's are its own.
fn application() -> String {
    match std::env::var_os("LODESTAR_HOME") {
        Some(home) => format!("lodestar-test:{}", home.to_string_lossy()),
        None => "lodestar".into(),
    }
}

/// How long to wait for a keyring that isn't there at start. A test home may set it
/// (`LODESTAR_KEYRING_WAIT_MS`), for headless pictures of what Settings says afterwards.
fn keyring_wait() -> Duration {
    let test_wait = std::env::var_os("LODESTAR_HOME")
        .and_then(|_| std::env::var("LODESTAR_KEYRING_WAIT_MS").ok())
        .and_then(|ms| ms.parse().ok());
    test_wait.map_or(KEYRING_WAIT, Duration::from_millis)
}

impl AppState {
    /// Start the keeper (`bus` None: the keys file). `scan`: run the scan on start once it has
    /// read the keys.
    pub(crate) fn start_secrets(&mut self, bus: Option<Bus>, scan: bool) {
        // Add-on settings their manifests mark as secret leave the ordinary settings first.
        let fields: Vec<(String, String)> =
            crate::addons::secret_fields(self.addons.list()).map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let split = self.config.addons.split_secrets(fields.iter().map(|(a, b)| (a.as_str(), b.as_str())));
        let names = secrets::names(self.addons.list());
        for (name, v) in split {
            self.config.secrets_in_file.add(name, v);
        }
        // An older Lodestar left config.toml readable by everyone; made private also where the
        // folder is read-only and nothing gets saved.
        let config = self.paths.config_file();
        if let Err(e) = crate::fsutil::make_private(&config) {
            log::warn!("couldn't make {} private: {e}", config.display());
        }
        self.secrets.links = settings_links(&config, &names);
        for words in self.secrets.links.clone() {
            self.notify_long(words);
        }
        // config.toml keeps its keys until they have moved, so the copy needs none of them.
        if let Some(said) = scrub_backup(&config, &names) {
            self.config.keys_lost.old_copy_removed = true;
            self.config.keys_lost.names.extend(said.names);
            // Kept in config.toml at once, so Settings still asks after a restart.
            if let Err(e) = self.config.save(&config) {
                log::warn!("couldn't save settings: {e:#}");
            }
        }
        secrets::remove_leftovers(&self.paths.config_dir);
        let ctx = self.ctx().clone();
        self.secrets.keeper = Some(Keeper::start(secrets::Start {
            bus,
            config_dir: self.paths.config_dir.clone(),
            application: application(),
            from_config: self.config.secrets_in_file.values().clone(),
            recorded: self.config.keys_in_keyring.clone(),
            cleared: self.config.keys_cleared.clone(),
            dismissed: self.config.keys_dismissed.clone(),
            watch_for: self.secrets.watch_for.unwrap_or_else(keyring_wait),
            own_file: self.config.private_file_only,
            wake: Box::new(move || ctx.request_repaint()),
        }));
        self.secrets.scan_when_ready = scan;
    }

    /// Reports the keeper sent that the app hasn't taken yet (tests).
    #[cfg(test)]
    pub(crate) fn secrets_reports_waiting(&self) -> usize {
        self.secrets.keeper.as_ref().map_or(0, Keeper::reports_waiting)
    }

    pub(crate) fn poll_secrets(&mut self) {
        // One at a time (see `Keeper::next_report`).
        while let Some(r) = self.secrets.keeper.as_ref().and_then(Keeper::next_report) {
            self.secrets_report(r);
        }
    }

    pub(crate) fn secrets_report(&mut self, r: Report) {
        // Each said once (saving the settings again while it lasts says nothing new).
        let new: Vec<String> = r.problems.iter().filter(|p| !self.secrets.problems.contains(p)).cloned().collect();
        for p in new {
            self.notify_error(p);
        }
        if let Some(n) = &r.notice {
            self.notify_long(n.clone());
        }
        let first = !self.secrets.ready;
        if first {
            let waiting = match (r.waiting, r.watching) {
                (true, _) => " (asking to unlock it)",
                (_, true) => " (waiting for the desktop's keyring to come up)",
                _ => "",
            };
            match &r.place {
                Some(Place::Keyring(name)) => {
                    log::info!(
                        "keys are kept in the desktop's keyring ({}){waiting}",
                        name.as_deref().unwrap_or("Secret Service")
                    )
                }
                Some(Place::File(path)) => log::info!("keys are kept in {}", path.display()),
                Some(Place::FileForNow { path, why }) => {
                    log::info!("keys are kept in {} for now (the keyring: {why:?}){waiting}", path.display())
                }
                Some(Place::OwnFile(path)) => log::info!("keys are kept in {}, as the user chose", path.display()),
                None => log::info!("keys are used only until Lodestar closes"),
            }
        }
        if r.missing != self.secrets.missing
            && let Some(missing) = &r.missing
        {
            log::warn!("the desktop's keyring didn't give back {} key(s) ({:?})", missing.names.len(), missing.why);
        }
        self.secrets.place = r.place;
        self.secrets.waiting = r.waiting;
        self.secrets.watching = r.watching;
        self.secrets.no_bus = r.no_bus;
        self.secrets.missing = r.missing;
        self.secrets.problems = r.problems;
        self.secrets.ready = true;
        if let Some(held) = r.holds {
            self.secrets.held = held;
        }
        if r.loaded {
            secrets::fill_config(&mut self.config, &self.secrets.held);
            let late = self.secrets.loaded || !first;
            self.secrets.loaded = true;
            // The parts that keep their own copy of the keys.
            self.metadata.set_config(&self.config.metadata);
            self.metadata.set_addons(&self.addons, &self.config.addons);
            self.art.set_config(&self.config.metadata);
            // A key typed before the store was read goes in now.
            self.store_secrets();
            if late {
                // Unlocked after the start: what waited for the keys runs now.
                self.refresh_steam_owned();
                self.queue_metadata();
            }
        }
        // Lost keys the store had after all aren't asked for.
        let found = r.loaded && self.forget_typed_lost_keys();
        let kept = self.note_keys_kept(&r.moved, r.in_keyring, r.cleared);
        // With the names it holds noted. A keyring that asks to be unlocked hasn't been read yet:
        // it may not be the one the keys were saved in.
        let place = self.secrets.place.clone();
        let noted = self.note_place(place.as_ref(), self.secrets.missing.is_some() || self.secrets.waiting);
        if !self.secrets.missing_said
            && let Some(banner) = self.keyring_missing_banner()
        {
            self.secrets.missing_said = true;
            self.notify_long(banner);
        }
        if kept || found || noted {
            let file = self.paths.config_file();
            match self.config.save(&file) {
                Ok(()) => {
                    if !r.moved.is_empty() {
                        log::info!("moved {} key(s) out of {}", r.moved.len(), file.display());
                    }
                }
                Err(e) => self.notify_error(format!("Couldn't save settings: {e:#}")),
            }
        }
        if first {
            self.refresh_steam_owned();
            if std::mem::take(&mut self.secrets.scan_when_ready) {
                self.rescan();
            }
        }
    }

    /// The stored keys were read (all that the store gave back).
    pub(crate) fn keys_read(&self) -> bool {
        self.secrets.loaded
    }

    /// Hand every secret the settings hold to the keeper (it stores what changed).
    pub(crate) fn store_secrets(&mut self) {
        let Some(k) = &self.secrets.keeper else { return };
        if self.secrets.loaded {
            k.sync(secrets::in_config(&self.config));
            return;
        }
        // Not read yet. While the desktop asks to unlock the keyring, a changed key goes in once
        // it has the answer; when the keys couldn't be read at all, it can't be kept: said once.
        let lost = self.secrets.ready && !self.secrets.waiting && !self.unsaved_keys().is_empty();
        if lost && !self.secrets.problems.iter().any(|p| p == secrets::NOT_KEPT) {
            self.notify_error(secrets::NOT_KEPT);
            self.secrets.problems.push(secrets::NOT_KEPT.into());
        }
    }

    /// Quitting: give the secrets thread a moment to store what it was handed. A key it hasn't
    /// stored by then (the desktop still asking to unlock the keyring, say) goes to the keys file,
    /// which the next start moves into the keyring: a key never leaves with the process.
    pub(crate) fn finish_secrets(&mut self) {
        let Some(k) = self.secrets.keeper.take() else { return };
        let (finished, reports) = k.finish(QUIT_WAIT);
        let mut changed = false;
        for r in reports {
            if let Some(held) = r.holds {
                self.secrets.held = held;
            }
            changed |= self.note_keys_kept(&r.moved, r.in_keyring, r.cleared);
        }
        if changed && let Err(e) = self.config.save(&self.paths.config_file()) {
            log::warn!("couldn't save settings: {e:#}");
        }
        let left = self.unsaved_keys();
        if left.is_empty() {
            return;
        }
        if !finished {
            log::info!("quitting while the keyring is still busy");
        }
        match secrets::keep_for_later(&self.paths.config_dir, &left) {
            Ok(()) => log::info!("{} key(s) not stored yet wait in the keys file for the next start", left.len()),
            Err(e) => log::warn!("{} key(s) couldn't be kept: {e:#}", left.len()),
        }
    }

    /// Note in the settings what the keeper says it keeps: keys that left config.toml, the names
    /// in the keyring, and the cleared keys a copy of may still be there. True when the settings
    /// changed (to be saved).
    fn note_keys_kept(
        &mut self,
        moved: &[String],
        in_keyring: Option<BTreeSet<String>>,
        cleared: Option<BTreeSet<String>>,
    ) -> bool {
        for name in moved {
            self.config.secrets_in_file.moved(name);
        }
        let mut changed = !moved.is_empty();
        // A cleared key leaves the list once no copy is left in the keyring (not typed again):
        // its record goes too, also when the report has none (the keyring stopped answering
        // later in the same read), so it is never called missing.
        let gone: Vec<String> = (cleared.iter())
            .flat_map(|now| self.config.keys_cleared.iter().filter(move |n| !now.contains(*n)))
            .filter(|n| !self.secrets.held.contains_key(*n))
            .cloned()
            .collect();
        for (now, kept) in [(in_keyring, &mut self.config.keys_in_keyring), (cleared, &mut self.config.keys_cleared)] {
            if let Some(n) = now.filter(|n| n != kept) {
                *kept = n;
                changed = true;
            }
        }
        for name in gone {
            changed |= self.config.keys_in_keyring.remove(&name);
        }
        // A dismissed key is asked for again once it is back (typed, or given back) and then
        // missing, and forgotten with its record.
        let (dismissed, recorded, held) =
            (&mut self.config.keys_dismissed, &self.config.keys_in_keyring, &self.secrets.held);
        let before = dismissed.len();
        dismissed.retain(|n| recorded.contains(n) && !held.contains_key(n));
        changed | (dismissed.len() != before)
    }

    /// Note in the settings what the keeper says of the keyring: its everyday name while it
    /// holds Lodestar's keys, to say it when it is gone, and whether the user keeps keys in the
    /// keys file. True when the settings changed (to be saved). While keys saved in the keyring
    /// are missing, or it wasn't read yet (`keep_name`), what is saved of the one they were saved
    /// in stays as it is, no name too (another keyring program may answer now, without them).
    pub(crate) fn note_place(&mut self, place: Option<&Place>, keep_name: bool) -> bool {
        let mut changed = false;
        if let Some(Place::Keyring(name)) = place
            && !keep_name
        {
            // One Lodestar has no name for leaves none: the one used before isn't in use now.
            // Nor does one that holds none of Lodestar's keys: nothing was kept there to miss.
            let word =
                name.as_deref().and_then(secrets::provider_word).filter(|_| !self.config.keys_in_keyring.is_empty());
            if self.config.wallet_program.as_deref() != word {
                self.config.wallet_program = word.map(String::from);
                changed = true;
            }
        }
        // From the keeper's answer, not the button: a keys file that couldn't take the keys
        // leaves them in the keyring, and the choice unmade.
        if let Some(p) = place {
            let own = matches!(p, Place::OwnFile(_));
            changed |= std::mem::replace(&mut self.config.private_file_only, own) != own;
        }
        changed
    }

    /// Keys the settings hold that neither the store nor config.toml has.
    fn unsaved_keys(&self) -> BTreeMap<String, String> {
        let in_file = self.config.secrets_in_file.values();
        secrets::in_config(&self.config)
            .into_iter()
            .filter(|(n, v)| in_file.get(n) != Some(v) && self.secrets.held.get(n) != Some(v))
            .collect()
    }

    /// Settings' button under the keys' line: unlock the keyring, or try it again.
    pub fn use_keyring(&mut self) {
        if let Some(k) = &self.secrets.keeper {
            k.use_keyring();
        }
    }

    /// Settings' "Keep keys in Lodestar's own file": from now on keys go to the private keys
    /// file (what the keyring gave back is copied there; its own copies stay).
    pub(crate) fn keep_keys_in_file(&mut self) {
        if let Some(k) = &self.secrets.keeper {
            k.keep_in_file();
        }
    }

    /// Settings' "Dismiss" under the keys the keyring didn't give back: stop asking for them.
    /// They stay recorded: any copy in the keyring stays, is read again if the keyring gives it
    /// back, and is removed if the user clears the key later.
    pub(crate) fn dismiss_keyring_missing(&mut self) {
        // The ones the notice names (a key typed again since isn't asked for anyway).
        let Some((names, _)) = self.keys_not_given_back() else { return };
        let names: BTreeSet<String> = names.into_iter().collect();
        self.config.keys_dismissed.extend(names.iter().cloned());
        self.secrets.missing = None;
        if let Some(k) = &self.secrets.keeper {
            k.forget_missing(names);
        }
        self.save_config();
    }

    /// The keyring the keys were saved in and the other one answering now, when both are known
    /// by name and differ.
    fn other_keyring(&self) -> Option<(&'static str, &str)> {
        let Some(Place::Keyring(Some(now))) = &self.secrets.place else { return None };
        let saved = self.config.wallet_program.as_deref()?;
        let word = secrets::provider_word(now)?;
        (word != saved).then_some((secrets::provider_named(saved)?, now.as_str()))
    }

    /// The keyring the keys were saved in, by name, when the one answering now has none Lodestar
    /// knows (it may be the same program, or another).
    fn saved_in_while_unnamed(&self) -> Option<&'static str> {
        let Some(Place::Keyring(None)) = &self.secrets.place else { return None };
        secrets::provider_named(self.config.wallet_program.as_deref()?)
    }

    /// The keys the keyring didn't give back that the settings still lack (one typed again
    /// since isn't asked for), and what Lodestar saw.
    fn keys_not_given_back(&self) -> Option<(Vec<String>, MissingWhy)> {
        let missing = self.secrets.missing.as_ref()?;
        let now = secrets::in_config(&self.config);
        let names: Vec<String> =
            missing.names.iter().filter(|n| !now.contains_key(*n) && *n != secrets::SHARING_KEY).cloned().collect();
        (!names.is_empty()).then_some((names, missing.why))
    }

    /// "Your desktop's keyring (KDE Wallet)": by the name of the one in use, or, when none is,
    /// of the one Lodestar used last.
    fn keyring_named(&self) -> String {
        let name = match &self.secrets.place {
            Some(Place::Keyring(name)) => name.as_deref(),
            _ => self.config.wallet_program.as_deref().and_then(secrets::provider_named),
        };
        match name {
            Some(name) => format!("Your desktop's keyring ({name})"),
            None => "Your desktop's keyring".into(),
        }
    }

    /// Settings' notice about keys the keyring should hold that it didn't give back: that this
    /// is the keyring's trouble, not Lodestar's, what Lodestar saw (never a guess at the cause),
    /// and what the user can check.
    pub(crate) fn keyring_missing_text(&self) -> Option<String> {
        let (names, why) = self.keys_not_given_back()?;
        let said: Vec<String> = names.iter().map(|n| format!("{} ({})", secrets::said(n), typed_where(n))).collect();
        let (they, them) = if names.len() == 1 { ("It", "it") } else { ("They", "them") };
        if why == MissingWhy::WithoutThem
            && let Some((saved, now)) = self.other_keyring()
        {
            // Not this keyring's trouble: what Lodestar saw, and where the keys may be.
            return Some(format!(
                "Lodestar saved {} in {saved}, but the keyring running now is {now}, which doesn't have {them}. \
                 {they} may still be in {saved}. You can start {saved} instead, or look for {them} there. If you \
                 choose to keep keys in Lodestar's own file instead, you'll need to type {them} again.",
                crate::emulation::bios::join_and(&said),
            ));
        }
        if why == MissingWhy::WithoutThem
            && let Some(saved) = self.saved_in_while_unnamed()
        {
            // Said as seen: whether the one answering is that program isn't known.
            return Some(format!(
                "Lodestar saved {} in {saved}. The keyring running now responded, but without {them}. This is a \
                 problem with the keyring, not with Lodestar. {they} may still be in {saved}: you can look for {them} \
                 in its own program. If you choose to keep keys in Lodestar's own file instead, you'll need to type \
                 {them} again.",
                crate::emulation::bios::join_and(&said),
            ));
        }
        let mut text = vec![
            format!(
                "{} didn't give back {}, which Lodestar saved there",
                self.keyring_named(),
                crate::emulation::bios::join_and(&said)
            ),
            format!("This is a problem with the keyring, not with Lodestar. {they} may still be in the keyring"),
        ];
        match why {
            MissingWhy::NeverCame => text.extend([
                "No keyring was running when Lodestar started, and none started in the minute after".into(),
                "You can check that the keyring program is running and is set to start when you log in".into(),
            ]),
            MissingWhy::NotThere => text.extend([
                "No keyring was running when Lodestar looked for it".into(),
                "You can check that the keyring program is running and is set to start when you log in".into(),
            ]),
            MissingWhy::NoAnswer => text.extend([
                format!("The keyring didn't respond when Lodestar asked for {them}"),
                "You can check that the keyring program is running and is set to start when you log in".into(),
            ]),
            MissingWhy::WithoutThem => text.extend([
                format!("The keyring responded, but without {them}"),
                format!("You can look for {them} in the keyring's own program"),
            ]),
        }
        text.push(format!(
            "If you choose to keep keys in Lodestar's own file instead, you'll need to type {them} again"
        ));
        Some(text.join(". ") + ".")
    }

    /// The banner shown once a session when the keyring didn't give keys back.
    pub(crate) fn keyring_missing_banner(&self) -> Option<String> {
        let (_, why) = self.keys_not_given_back()?;
        // Controller mode has no such page.
        let more = match self.mode {
            Mode::Desktop => "Settings, Metadata says more",
            Mode::Controller => "In desktop mode, Settings, Metadata says more",
        };
        if why == MissingWhy::WithoutThem
            && let Some((saved, now)) = self.other_keyring()
        {
            return Some(format!(
                "The keyring running now ({now}) doesn't have keys Lodestar saved in {saved}. {more}"
            ));
        }
        if why == MissingWhy::WithoutThem
            && let Some(saved) = self.saved_in_while_unnamed()
        {
            return Some(format!(
                "The keyring running now responded without keys Lodestar saved in {saved}. This is a problem with the \
                 keyring, not with Lodestar: they may still be in {saved}. {more}"
            ));
        }
        Some(format!(
            "{} didn't give back keys Lodestar saved there. This is a problem with the keyring, not with Lodestar: \
             the keys may still be in it. {more}",
            self.keyring_named()
        ))
    }

    /// Settings' line about where the keys are, and the button to offer with it.
    pub fn keys_place_text(&self) -> (String, Option<&'static str>) {
        let s = &self.secrets;
        if s.waiting {
            return ("Waiting for your answer in your desktop's keyring dialog…".into(), None);
        }
        // Lodestar kept keys in it before (dismissed ones too): it is missing, not absent from
        // this desktop. Not when no session bus could be asked: nothing would answer there.
        let had_keyring = !self.config.keys_in_keyring.is_empty() && !s.no_bus;
        let (place, button) = match &s.place {
            Some(Place::File(_)) if s.watching && had_keyring => (
                "Waiting for your desktop's keyring to start. Meanwhile, keys you change are kept in a private file \
                 only your account can read"
                    .into(),
                None,
            ),
            Some(Place::FileForNow { why: Fallback::Failed, .. }) if s.watching && had_keyring => (
                "Waiting for your desktop's keyring to respond. Meanwhile, keys you change are kept in a private \
                 file only your account can read"
                    .into(),
                None,
            ),
            Some(Place::Keyring(Some(name))) => (format!("Kept in your desktop's keyring ({name})"), None),
            Some(Place::Keyring(None)) => ("Kept in your desktop's keyring".into(), None),
            Some(Place::File(_)) if had_keyring => (
                "Your desktop's keyring isn't running, so keys you change are kept for now in a private file only \
                 your account can read"
                    .into(),
                Some("Try the keyring again"),
            ),
            Some(Place::File(_)) => (
                "Your desktop has no keyring, so the keys are kept in a private file only your account can read".into(),
                None,
            ),
            Some(Place::OwnFile(_)) => (
                "Kept in Lodestar's own private file, as you chose. Only your account can read it".into(),
                Some("Use the desktop's keyring"),
            ),
            Some(Place::FileForNow { why: Fallback::Locked, .. }) => (
                "Your keyring stayed locked: keys saved there can't be used until you unlock it, and new ones are \
                 kept for now in a private file only your account can read"
                    .into(),
                Some("Unlock keyring"),
            ),
            Some(Place::FileForNow { why: Fallback::NotSetUp, .. }) => (
                "Your desktop's keyring isn't set up, so the keys are kept in a private file only your account can \
                 read"
                    .into(),
                Some("Set up keyring"),
            ),
            Some(Place::FileForNow { why: Fallback::Failed, .. }) => (
                "Your desktop's keyring didn't respond, so the keys are kept for now in a private file only your \
                 account can read"
                    .into(),
                Some("Try the keyring again"),
            ),
            None if s.keeper.is_none() || !s.ready => ("Reading your keys…".into(), None),
            None => ("Keys are used only until Lodestar closes".into(), None),
        };
        // The notice about keys the keyring didn't give back has its own buttons.
        let button = button.filter(|_| self.keys_not_given_back().is_none());
        let lost = self.keys_lost_text();
        match s.problems.iter().chain(&s.links).chain(&lost).map(String::as_str).collect::<Vec<_>>().as_slice() {
            [] => (place, button),
            said => (format!("{place}. {}", said.join(". ")), button),
        }
    }
}

impl AppState {
    /// What Settings still asks for after a config.toml (or an old copy of it) that couldn't be
    /// read: the keys it named that the settings lack (neither in the store nor typed again
    /// since). Nothing once every key it named is back.
    fn keys_still_lost(&self) -> secrets::KeysLost {
        let lost = &self.config.keys_lost;
        let now = secrets::in_config(&self.config);
        let names: BTreeSet<String> =
            lost.names.iter().filter(|n| !now.contains_key(*n) && *n != secrets::SHARING_KEY).cloned().collect();
        if !lost.names.is_empty() && names.is_empty() {
            return secrets::KeysLost::default();
        }
        secrets::KeysLost { names, ..lost.clone() }
    }

    /// Stop asking for the lost keys the settings have again (typed, or found in the store); true
    /// when that changed the settings. Only once the store was read, which may hold them.
    pub(crate) fn forget_typed_lost_keys(&mut self) -> bool {
        if !self.secrets.loaded {
            return false;
        }
        let still = self.keys_still_lost();
        let changed = still != self.config.keys_lost;
        self.config.keys_lost = still;
        changed
    }

    /// Settings' "Dismiss" under the lost keys' line.
    pub(crate) fn dismiss_lost_keys(&mut self) {
        self.config.keys_lost = Default::default();
        self.save_config();
    }

    /// Settings' words about a config.toml that couldn't be read and mentioned keys, or an old
    /// copy of one: that no copy of it was kept (or the old copy was removed), and each key it
    /// named with where to type it again, until it is typed (or the user dismisses it).
    pub(crate) fn keys_lost_text(&self) -> Option<String> {
        if !self.secrets.loaded {
            return None;
        }
        let still = self.keys_still_lost();
        let lost: Vec<String> =
            still.names.iter().map(|n| format!("{} ({})", secrets::said(n), typed_where(n))).collect();
        still.tells_of_a_file().then(|| secrets::lost_words(&still, &lost))
    }
}

/// Where in Lodestar key `name` is typed.
fn typed_where(name: &str) -> &'static str {
    match secrets::KNOWN.iter().find(|k| k.name == name).map(|k| k.path[0]) {
        Some("metadata") => "Settings, Metadata",
        Some("achievements") => "Settings, Achievements",
        Some("romm") => "Settings, Libraries, RomM",
        _ => "Add-ons window",
    }
}

/// `config` with the stored keys filled in, for command-line runs (`--scan`: add-ons' secret
/// settings), which have no window to wait in. Keys config.toml still holds stay there (the next
/// window start moves them) and config.toml isn't written; a keys file the keyring can take now
/// moves into it, as at any start.
pub fn with_stored_keys(paths: &crate::config::Paths, config: &crate::config::Config) -> crate::config::Config {
    let mut c = config.clone();
    let keeper = Keeper::start(secrets::Start {
        bus: keyring_bus(),
        config_dir: paths.config_dir.clone(),
        application: application(),
        from_config: Default::default(),
        recorded: config.keys_in_keyring.clone(),
        cleared: config.keys_cleared.clone(),
        dismissed: config.keys_dismissed.clone(),
        // A command-line run doesn't wait for a keyring to start.
        watch_for: Duration::ZERO,
        own_file: config.private_file_only,
        wake: Box::new(|| {}),
    });
    // A locked keyring asks first; the user's answer may take a while.
    while let Some(r) = keeper.wait(std::time::Duration::from_secs(300)) {
        for p in &r.problems {
            eprintln!("keys: {p}");
        }
        if r.loaded {
            secrets::fill_config(&mut c, &r.holds.unwrap_or_default());
        }
        if !r.waiting {
            break;
        }
    }
    c
}

/// `config.toml.bak` (kept when a config had invalid settings) without any of Lodestar's keys
/// (`names`: its own, and the add-on settings that are secret), and private to the user.
/// Done at every start: an older Lodestar copied config.toml there as it was, keys and all, and
/// readable by every account. A copy that is valid TOML loses the keys at their places first.
/// When what is left still mentions any key ([`secrets::mentions`]: a misspelt section, an
/// add-on that is gone, a copy that isn't valid TOML and can't be read for its keys), the copy
/// is removed, and what it said is returned for Settings to ask for the keys it named; without,
/// it is kept private.
pub(crate) fn scrub_backup(config: &Path, names: &[String]) -> Option<secrets::Mentions> {
    let bak = config.with_extension("toml.bak");
    let bytes = std::fs::read(&bak).ok()?;
    // Private first, so a copy that can't be cleaned (or rewritten) is at least not left open.
    if let Err(e) = crate::fsutil::make_private(&bak) {
        log::warn!("couldn't make {} private: {e}", bak.display());
    }
    // Read as config.toml is: a stray byte that isn't UTF-8 doesn't keep the keys in.
    let text = String::from_utf8_lossy(&bytes);
    let without = secrets::without_keys(&text, names);
    let said = secrets::mentions(without.as_deref().unwrap_or(&text), names);
    if !said.any {
        if let Some(kept) = without
            && let Err(e) = crate::fsutil::write_private_keeping_link(&bak, kept.as_bytes())
        {
            log::warn!("couldn't take the keys out of {}: {e}", bak.display());
        }
        return None;
    }
    // A link to a file of the user's own goes with the file it leads to; any other link only
    // by itself (the file it leads to isn't Lodestar's to remove, and Settings says so).
    let gone = match crate::fsutil::link_at(&bak) {
        crate::fsutil::Link::Own(target) => std::fs::remove_file(target).and_then(|()| std::fs::remove_file(&bak)),
        _ => std::fs::remove_file(&bak),
    };
    if let Err(e) = gone {
        log::warn!("couldn't remove {}: {e}", bak.display());
        return None;
    }
    let lost: Vec<String> = said.names.iter().cloned().collect();
    let removed = secrets::KeysLost { old_copy_removed: true, ..Default::default() };
    log::warn!("{}: {}", bak.display(), secrets::lost_words(&removed, &lost));
    Some(said)
}

/// config.toml and its copy when they are links (dotfiles) or have another name (hard links).
/// A link to a file of the user's own is saved through, and its folder cleared of what a crash
/// left there. When one that holds keys (`names`) is any other link, or has another name, the
/// keys stay in the file that link or name leads to, since saving gives Lodestar a file of its
/// own: said in plain words, so the user can remove them there.
fn settings_links(config: &Path, names: &[String]) -> Vec<String> {
    use crate::fsutil::Link;
    let mut said = vec![];
    for file in [config.to_path_buf(), config.with_extension("toml.bak")] {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let holds_keys = || std::fs::read(&file).is_ok_and(|b| secrets::holds_any(&String::from_utf8_lossy(&b), names));
        match crate::fsutil::link_at(&file) {
            Link::None => {}
            Link::Own(target) => {
                log::info!("{name} is a link to {}: saved through it", target.display());
                if let (Some(dir), Some(target_name)) = (target.parent(), target.file_name()) {
                    crate::fsutil::remove_stale_temp_files(dir, &[&target_name.to_string_lossy()]);
                }
            }
            Link::Other(target) if holds_keys() => {
                log::warn!(
                    "{name} is a link to {}, which Lodestar can't save to; its keys stay there",
                    target.display()
                );
                said.push(format!(
                    "Your {name} is a link to {}, which Lodestar can't save to. Keys saved in that file before \
                     are still in it, so remove them there by hand. From its next save, Lodestar keeps a private \
                     {name} of its own in place of the link",
                    target.display()
                ));
                continue;
            }
            Link::Other(target) => {
                log::info!(
                    "{name} is a link to {}, which Lodestar can't save to: a save replaces the link",
                    target.display()
                );
                continue;
            }
        }
        if crate::fsutil::has_other_names(&file) && holds_keys() {
            log::warn!("{name} has another name (a hard link); its keys stay under that name");
            said.push(format!(
                "Your {name} is also saved under another name (a hard link). Keys saved in it before stay in \
                 the file under that other name, so remove them there by hand"
            ));
        }
    }
    said
}
