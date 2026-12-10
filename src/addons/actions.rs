//! The `actions` capability (contract 2): menu items an add-on declares in its manifest,
//! `[[actions]] id, label, scope`. Game actions ("Open on DLsite") show after Lodestar's own
//! items in the right-click menu and the controller's game menu of the add-on's own games;
//! add-on actions ("Sign in again") on its card. Only while the add-on is installed, works and
//! is switched on.
//!
//! Clicking one asks the add-on `action {"id": "<action id>", "game": "<game id>"}` (no "game"
//! for an add-on action) on a worker thread. It answers `{"ok": true}`, `{"open_url": "https://…"}`
//! (Lodestar opens it in the browser; any other kind of address is refused) or
//! `{"message": "…"}` (shown as a short notice); `{"error": "…"}` is shown as an error.
//!
//! CONTRACT: `game_items(mgr, cfg, game)`, `addon_items(info, cfg)`, `parse_reply(reply)`,
//! `AddonManager::run_action`; on the app: `addon_game_actions(id)`, `run_addon_action(item)`
//! (its answer arrives through the app's background messages, `addon_action_done`).

use super::{ActionDecl, AddonInfo, AddonManager, is_enabled, manifest::CAP_ACTIONS, split_source_id};
use crate::config::AddonsConfig;
use crate::model::{Game, GameId, Source};
use serde_json::Value;

/// Longest notice an add-on's `message` is shown with.
const MAX_MESSAGE: usize = 300;

/// One of an add-on's menu items, ready to show and run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuItem {
    pub addon: String,
    /// The action's id.
    pub id: String,
    pub label: String,
    /// The add-on's own id of the game (game actions).
    pub game: Option<String>,
}

/// The actions of `info` with `scope`, when the add-on has the capability, works and is on.
fn declared<'a>(info: &'a AddonInfo, cfg: &AddonsConfig, scope: &'a str) -> impl Iterator<Item = &'a ActionDecl> {
    let m = &info.manifest;
    let on = m.has(CAP_ACTIONS) && info.is_usable() && is_enabled(&m.id, cfg);
    m.actions.iter().filter(move |a| on && a.scope == scope)
}

/// The game actions of add-on game `g`: its own add-on's, nobody else's.
pub fn game_items(mgr: &AddonManager, cfg: &AddonsConfig, g: &Game) -> Vec<MenuItem> {
    if g.source != Source::Addon {
        return vec![];
    }
    let Some((addon, game)) = split_source_id(&g.source_id) else { return vec![] };
    let Some(info) = mgr.get(addon) else { return vec![] };
    declared(info, cfg, ActionDecl::GAME)
        .map(|a| MenuItem {
            addon: addon.to_string(),
            id: a.id.clone(),
            label: a.label.clone(),
            game: Some(game.to_string()),
        })
        .collect()
}

/// The add-on actions of `info` (its card).
pub fn addon_items(info: &AddonInfo, cfg: &AddonsConfig) -> Vec<MenuItem> {
    declared(info, cfg, ActionDecl::ADDON)
        .map(|a| MenuItem { addon: info.manifest.id.clone(), id: a.id.clone(), label: a.label.clone(), game: None })
        .collect()
}

/// What an add-on answered to `action`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// An https address to open in the browser.
    pub open_url: Option<String>,
    /// A notice to show.
    pub message: Option<String>,
}

/// Read an `action` reply: `{"ok": true}`, `{"open_url": "https://…"}` and / or
/// `{"message": "…"}`. `{"ok": false}` and an address that isn't https are errors.
pub fn parse_reply(v: &Value) -> anyhow::Result<Outcome> {
    if v.get("ok").and_then(Value::as_bool) == Some(false) {
        anyhow::bail!("the add-on said it didn't work");
    }
    let mut out = Outcome::default();
    if let Some(u) = v.get("open_url") {
        let u = u.as_str().map(str::trim).unwrap_or("");
        let https = u.len() > 8
            && u.len() <= 2000
            && u.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))
            && !u.chars().any(|c| c.is_whitespace() || c.is_control());
        if !https {
            anyhow::bail!("the add-on asked to open an address that isn't an https web page");
        }
        out.open_url = Some(u.to_string());
    }
    if let Some(m) = v.get("message").and_then(Value::as_str) {
        let shown: String = m
            .chars()
            .map(|c| if c.is_whitespace() { ' ' } else { c })
            .filter(|c| !super::manifest::hidden_char(*c))
            .collect();
        let one_line: String = shown.split_whitespace().collect::<Vec<_>>().join(" ");
        if !one_line.is_empty() {
            out.message = Some(super::run::clip(&one_line, MAX_MESSAGE));
        }
    }
    Ok(out)
}

impl AddonManager {
    /// Ask the add-on to run its menu item `item` (`action {"id", "game"?}`). Only an action
    /// the add-on declares, with a game exactly when it is a game action. Blocks up to the
    /// add-on's timeout: worker thread only.
    pub fn run_action(&self, item: &MenuItem, cfg: &AddonsConfig) -> anyhow::Result<Outcome> {
        let info = self.get(&item.addon).ok_or_else(|| anyhow::anyhow!("add-on \"{}\" isn't installed", item.addon))?;
        let scope = if item.game.is_some() { ActionDecl::GAME } else { ActionDecl::ADDON };
        if !declared(info, cfg, scope).any(|a| a.id == item.id) {
            anyhow::bail!("{} has no menu item \"{}\" (any more)", info.manifest.name, item.id);
        }
        let mut request = serde_json::json!({ "id": item.id });
        if let Some(game) = &item.game {
            request["game"] = Value::String(game.clone());
        }
        let reply = self.call(&item.addon, "action", request, cfg)?;
        parse_reply(&reply).map_err(|e| anyhow::anyhow!("{}: {e}", info.manifest.name))
    }
}

/// A finished menu item, on its way to the UI thread.
#[derive(Debug)]
pub struct Done {
    item: MenuItem,
    /// The add-on's name.
    name: String,
    result: Result<Outcome, String>,
}

impl crate::app::AppState {
    /// The add-on menu items of game `id` (none for other games, or while its add-on is off).
    pub fn addon_game_actions(&self, id: GameId) -> Vec<MenuItem> {
        self.library.get(id).map(|g| game_items(&self.addons, &self.config.addons, g)).unwrap_or_default()
    }

    /// Run an add-on's menu item in the background; [`Self::addon_action_done`] shows the answer.
    pub fn run_addon_action(&mut self, item: MenuItem) {
        let manager = self.addons.clone();
        let cfg = self.config.addons.clone();
        let send = self.addon_action_sender();
        let name = manager.get(&item.addon).map(|a| a.manifest.name.clone()).unwrap_or_else(|| item.addon.clone());
        let spawned = std::thread::Builder::new().name("addon-action".into()).spawn(move || {
            let result = manager.run_action(&item, &cfg).map_err(|e| format!("{e:#}"));
            send(Done { item, name, result });
        });
        if let Err(e) = spawned {
            self.notify_error(format!("Couldn't ask the add-on: {e}"));
        }
    }

    /// Show what a finished menu item answered: open the address, show the notice or the error.
    pub(crate) fn addon_action_done(&mut self, done: Done) {
        let Done { item, name, result } = done;
        match result {
            Ok(out) => {
                if let Some(url) = out.open_url {
                    self.open_url(&url);
                }
                if let Some(m) = out.message {
                    self.notify(format!("{name}: {m}"));
                }
            }
            Err(e) => self.notify_error(format!("Couldn't do “{}”: {e}", item.label)),
        }
    }
}

#[cfg(test)]
mod tests;
