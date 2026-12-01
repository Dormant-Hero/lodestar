//! The app's side of secrets.rs: starting the keeper with what config.toml still holds, taking
//! in what it reads, handing it the settings when they are saved, and the words Settings uses
//! for where the keys are.

use crate::app::AppState;
use crate::secrets::{self, Bus, Keeper, Place, Report};

#[derive(Default)]
pub struct SecretsState {
    keeper: Option<Keeper>,
    /// The keeper has said something: the start-up steps that need the keys have run.
    pub ready: bool,
    /// The store was read: saving the settings may store and remove keys from now on.
    loaded: bool,
    /// Where the keys are (None: not known yet, or a keyring Lodestar can't use).
    pub place: Option<Place>,
    /// The keyring is locked (Settings offers Unlock once the user said no).
    locked: bool,
    /// The last problem reported (each is said once).
    problem: Option<String>,
    /// The scan on start waits for the first report.
    scan_when_ready: bool,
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

impl AppState {
    /// Start the keeper (`bus` None: the keys file). `scan`: run the scan on start once it has
    /// read the keys.
    pub(crate) fn start_secrets(&mut self, bus: Option<Bus>, scan: bool) {
        // Add-on settings their manifests mark as secret leave the ordinary settings first.
        let fields: Vec<(String, String)> =
            crate::addons::secret_fields(self.addons.list()).map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let split = self.config.addons.split_secrets(fields.iter().map(|(a, b)| (a.as_str(), b.as_str())));
        for (name, v) in split {
            self.config.secrets_in_file.add(name, v);
        }
        let ctx = self.ctx().clone();
        self.secrets.keeper = Some(Keeper::start(secrets::Start {
            bus,
            config_dir: self.paths.config_dir.clone(),
            application: application(),
            from_config: self.config.secrets_in_file.values().clone(),
            wake: Box::new(move || ctx.request_repaint()),
        }));
        self.secrets.scan_when_ready = scan;
    }

    pub(crate) fn poll_secrets(&mut self) {
        let reports = self.secrets.keeper.as_ref().map(Keeper::reports).unwrap_or_default();
        for r in reports {
            self.secrets_report(r);
        }
    }

    fn secrets_report(&mut self, r: Report) {
        // Said once (saving the settings again while it lasts says nothing new).
        if let Some(p) = r.problem.as_ref().filter(|p| self.secrets.problem.as_ref() != Some(*p)) {
            self.notify_error(p.clone());
        }
        let first = !self.secrets.ready;
        if first {
            let locked = if r.locked { " (locked)" } else { "" };
            match &r.place {
                Some(Place::Keyring(name)) => {
                    log::info!(
                        "keys are kept in the desktop's keyring ({}){locked}",
                        name.as_deref().unwrap_or("Secret Service")
                    )
                }
                Some(Place::File(path)) => log::info!("keys are kept in {}", path.display()),
                None => log::info!("keys are used only until Lodestar closes"),
            }
        }
        self.secrets.place = r.place;
        self.secrets.locked = r.locked;
        self.secrets.problem = r.problem;
        self.secrets.ready = true;
        if let Some(values) = r.loaded {
            secrets::fill_config(&mut self.config, &values);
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
        if !r.moved.is_empty() {
            for name in &r.moved {
                self.config.secrets_in_file.moved(name);
            }
            let file = self.paths.config_file();
            match self.config.save(&file) {
                Ok(()) => {
                    log::info!("moved {} key(s) out of {}", r.moved.len(), file.display());
                    scrub_backup(&file, &r.moved);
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

    /// Hand every secret the settings hold to the keeper (it stores what changed).
    pub(crate) fn store_secrets(&self) {
        if let (Some(k), true) = (&self.secrets.keeper, self.secrets.loaded) {
            k.sync(secrets::in_config(&self.config));
        }
    }

    /// Settings → "Unlock": ask the desktop again to unlock the keyring.
    pub fn unlock_keyring(&mut self) {
        if let Some(k) = &self.secrets.keeper {
            k.unlock();
        }
    }

    /// Settings' line about where the keys are, and whether to offer Unlock.
    pub fn keys_place_text(&self) -> (String, bool) {
        let s = &self.secrets;
        if s.locked {
            let text = s.problem.clone().unwrap_or_else(|| "Waiting for your keyring to be unlocked…".into());
            return (text, s.problem.is_some());
        }
        let place = match &s.place {
            Some(Place::Keyring(Some(name))) => format!("Kept in your desktop's keyring ({name})"),
            Some(Place::Keyring(None)) => "Kept in your desktop's keyring".into(),
            Some(Place::File(_)) => {
                "Your desktop has no keyring, so the keys are kept in a private file only your account can read".into()
            }
            None if s.keeper.is_none() || !s.ready => "Reading your keys…".into(),
            None => "Keys are used only until Lodestar closes".into(),
        };
        match &s.problem {
            Some(p) => (format!("{place}. {p}"), false),
            None => (place, false),
        }
    }
}

/// `config` with the stored keys filled in, for command-line runs (`--scan`: add-ons' secret
/// settings), which have no window to wait in. Nothing is moved or written.
pub fn with_stored_keys(paths: &crate::config::Paths, config: &crate::config::Config) -> crate::config::Config {
    let mut c = config.clone();
    let keeper = Keeper::start(secrets::Start {
        bus: keyring_bus(),
        config_dir: paths.config_dir.clone(),
        application: application(),
        from_config: Default::default(),
        wake: Box::new(|| {}),
    });
    // A locked keyring asks first; the user's answer may take a while.
    while let Some(r) = keeper.wait(std::time::Duration::from_secs(300)) {
        if let Some(values) = r.loaded {
            secrets::fill_config(&mut c, &values);
            break;
        }
        if let Some(p) = r.problem {
            eprintln!("keys: {p}");
            break;
        }
    }
    c
}

/// `config.toml.bak` (kept when a config had invalid settings) without the moved secrets.
fn scrub_backup(config: &std::path::Path, moved: &[String]) {
    let bak = config.with_extension("toml.bak");
    let Ok(text) = std::fs::read_to_string(&bak) else { return };
    let kept = secrets::strip_from_text(&text, moved);
    if kept != text
        && let Err(e) = crate::fsutil::write_atomic_private(&bak, kept.as_bytes())
    {
        log::warn!("couldn't take the keys out of {}: {e}", bak.display());
    }
}
