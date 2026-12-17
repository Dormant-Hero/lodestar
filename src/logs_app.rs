//! The app side of Lodestar's logs (logs.rs): the Detailed logging switch and "Save logs", from
//! either mode (Settings → General → Troubleshooting and About on the desktop, Settings →
//! Lodestar in controller mode).

use crate::app::{AppState, Mode};
use crate::logs::report;
use crossbeam_channel::{Receiver, bounded};
use std::path::PathBuf;

/// How the last save went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saved {
    Done(PathBuf),
    Failed(String),
}

/// Per-session state (`AppState::logs`).
#[derive(Default)]
pub struct LogsState {
    /// A save in progress (None from the thread: the Save dialog was cancelled).
    rx: Option<Receiver<Option<Saved>>>,
    /// The last save that finished.
    pub last: Option<Saved>,
    /// Something changed for the screens showing it (controller mode rebuilds its menu).
    changed: bool,
}

impl LogsState {
    pub fn saving(&self) -> bool {
        self.rx.is_some()
    }
    /// Did a save finish (or start) since the last call?
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }
}

impl AppState {
    /// Is detailed logging on now? Until when (unix seconds)?
    pub fn detailed_logging(&self) -> Option<i64> {
        let t = &self.config.troubleshooting;
        t.detailed_on(crate::logs::now()).then_some(t.detailed_logging_until).flatten()
    }

    /// Switch detailed logging on (for a week) or off, at once.
    pub fn set_detailed_logging(&mut self, on: bool) {
        self.config.troubleshooting.set_detailed(on, crate::logs::now());
        crate::logs::set_detailed(self.config.troubleshooting.detailed_logging_until);
        self.save_config();
    }

    /// What the report is made of (taken here, on the UI thread).
    pub fn logs_input(&self) -> report::Input {
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        for g in &self.library.games {
            *counts.entry(g.source.key().to_string()).or_default() += 1;
        }
        let addons = self
            .addons
            .list()
            .iter()
            .map(|a| {
                let on = self.config.addons.enabled.contains(&a.manifest.id);
                format!("{} {} ({})", a.manifest.id, a.manifest.version, if on { "on" } else { "off" })
            })
            .collect();
        let mut secrets: Vec<String> = crate::secrets::in_config(&self.config).into_values().collect();
        secrets.extend(self.config.secrets_in_file.values().values().cloned());
        secrets.extend(self.config.achievements.secrets());
        // Keys the store holds that this config doesn't (yet): an older log may name them.
        secrets.extend(self.secrets.held.values().cloned());
        // Lodestar's own environment, only the values of variables named like credentials: a
        // game's command line can take them in as `$NAME`, and the log shows it expanded.
        secrets.extend(std::env::vars().filter(|(k, v)| crate::logs::mask::credential_var(k, v)).map(|(_, v)| v));
        report::Input {
            config: self.config.clone(),
            secrets,
            mode: match self.mode {
                Mode::Desktop => "desktop",
                Mode::Controller => "controller",
            },
            desktop_theme: self.desktop_theme.file.theme.name.clone(),
            controller_theme: self.controller_theme.file.theme.name.clone(),
            counts: counts.into_iter().collect(),
            addons,
            logs_dir: self.paths.cache_dir.join("logs"),
            home: Some(self.paths.home.clone()),
            now: crate::logs::now(),
            offset: crate::logs::utc_offset(),
            env_accounts: ["SteamUser", "SteamAppUser"]
                .into_iter()
                .filter_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()).map(|v| (k.to_string(), v)))
                .collect(),
        }
    }

    /// Save the logs report. `ask`: the Save dialog first (desktop), starting in Downloads;
    /// else straight into Downloads (controller mode, where a file dialog can't be used with a
    /// pad). Screenshot runs never open a dialog.
    pub fn save_logs(&mut self, ask: bool) {
        if self.logs.saving() {
            return;
        }
        let input = self.logs_input();
        let dir = report::default_dir(input.home.as_deref());
        let name = report::file_name(input.now, input.offset);
        let ask = ask && !self.no_launch;
        let (tx, rx) = bounded(1);
        let ctx = self.ctx().clone();
        let spawned = std::thread::Builder::new().name("lodestar-save-logs".into()).spawn(move || {
            let dest = if ask {
                let mut dlg = rfd::FileDialog::new()
                    .set_title("Save logs")
                    .set_file_name(&name)
                    .add_filter("Text file", &["txt"]);
                if let Some(d) = &dir {
                    dlg = dlg.set_directory(d);
                }
                dlg.save_file()
            } else {
                dir.map(|d| d.join(&name))
            };
            let r = match dest {
                Some(dest) => Some(match report::save(&input, &dest) {
                    Ok(p) => Saved::Done(p),
                    Err(e) => Saved::Failed(e),
                }),
                None if ask => None,
                None => Some(Saved::Failed("No folder to save the logs in (no Downloads or home folder).".into())),
            };
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => {
                self.logs.rx = Some(rx);
                self.logs.changed = true;
            }
            Err(e) => self.notify_error(format!("Couldn't save the logs: {e}")),
        }
    }

    /// Pick up a finished save (every frame).
    pub(crate) fn poll_logs(&mut self) {
        let Some(rx) = &self.logs.rx else { return };
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(crossbeam_channel::TryRecvError::Empty) => return,
            // The thread ended without a word (it panicked).
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                Some(Saved::Failed("Couldn't save the logs: something went wrong while making them.".into()))
            }
        };
        self.logs.rx = None;
        self.logs.changed = true;
        match &r {
            Some(Saved::Done(p)) => {
                let shown = self.tilde(p);
                self.notify(format!("Logs saved: {shown}"));
            }
            Some(Saved::Failed(e)) => self.notify_error(e.clone()),
            None => {}
        }
        if r.is_some() {
            self.logs.last = r;
        }
    }

    /// `p` with the home folder as `~`.
    pub fn tilde(&self, p: &std::path::Path) -> String {
        crate::scan::winprefix::tilde(p, &self.paths.home)
    }
}

/// "24 Dec, 15:30": when detailed logging switches itself off (local time).
pub fn until_words(until: i64) -> String {
    let s = crate::logs::stamp(until * 1000, crate::logs::utc_offset());
    let (date, time) = s.split_once(' ').unwrap_or((&s, ""));
    let mut parts = date.split('-').skip(1);
    let month: usize = parts.next().and_then(|m| m.parse().ok()).unwrap_or(1);
    let day: u32 = parts.next().and_then(|d| d.parse().ok()).unwrap_or(1);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{day} {}, {}", MONTHS[(month.clamp(1, 12)) - 1], time.get(..5).unwrap_or(""))
}
