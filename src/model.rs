//! Core data types shared by every module.
//!
//! CONTRACT: other modules depend on these types. Add fields/variants freely, but do not
//! rename or remove existing ones without updating every user.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

mod crop;
pub use crop::*;

pub type GameId = i64;

/// Where a game came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Source {
    Steam,
    Faugus,
    Heroic,
    Lutris,
    Bottles,
    Itch,
    /// `.desktop` entries with `Categories=Game` (native games, Flatpaks, AppImages …)
    Desktop,
    /// Added by hand in the UI.
    Manual,
    /// Epic Games Store (via Heroic / Legendary).
    Epic,
    /// GOG (via Heroic; gogdl keeps no library of its own).
    Gog,
    /// Amazon Games / Prime Gaming (via Heroic / nile).
    Amazon,
    /// Battle.net games installed in a Wine prefix.
    BattleNet,
    /// EA app games installed in a Wine prefix.
    Ea,
    /// Ubisoft Connect games installed in a Wine prefix.
    Ubisoft,
    /// Rockstar Games Launcher games installed in a Wine prefix.
    Rockstar,
    /// Riot Client games installed in a Wine prefix.
    Riot,
    /// HoYoPlay games installed in a Wine prefix.
    HoYoPlay,
    /// Minecraft instances (Prism Launcher, MultiMC, ATLauncher).
    Minecraft,
    /// Apps of paired Moonlight / Sunshine / Apollo streaming hosts.
    Moonlight,
    /// Games from an external add-on (`source_id` = `<addon id>:<game id>`).
    Addon,
    /// Emulated games: ROMs found in ROM folders, launched through an emulator
    /// (`source_id` = `<ROM folder id>/<path relative to that folder>`).
    Emulator,
    /// Games on the user's RomM server (`source_id` = RomM's ROM id); downloaded ones become
    /// emulated games (romm.rs).
    Romm,
    /// Games that a paired PC of the player's has and this one doesn't (`db::sharing::PairedPc::shows`); a copied one becomes
    /// a game of its own here.
    Paired,
}

impl Source {
    /// Store sources whose ids are permanent store ids and that can list owned-but-not-installed games.
    pub fn is_store(self) -> bool {
        matches!(self, Source::Steam | Source::Epic | Source::Gog | Source::Amazon | Source::Itch)
    }

    /// A store game the user owns (Steam app, Epic / GOG / Amazon / itch.io game, a Wine
    /// store launcher's game): when it drops out of a scan it was uninstalled, it never goes
    /// missing. Steam's non-Steam shortcuts are not owned (deleting one in Steam removes it).
    pub fn owned_entry(self, source_id: &str) -> bool {
        match self {
            Source::Steam => !source_id.starts_with("shortcut:"),
            Source::Epic | Source::Gog | Source::Amazon | Source::Itch => true,
            Source::BattleNet | Source::Ea | Source::Ubisoft | Source::Rockstar | Source::Riot | Source::HoYoPlay => {
                true
            }
            _ => false,
        }
    }

    /// The hint on a missing game's page: "No longer in Steam".
    pub fn missing_text(self) -> String {
        match self {
            Source::Desktop => "No longer in the app menu".into(),
            Source::Emulator => "No longer in its ROM folder".into(),
            Source::Addon => "No longer listed by its add-on".into(),
            Source::Moonlight => "No longer on the streaming host".into(),
            Source::Romm => "No longer on the RomM server".into(),
            Source::Paired => "No longer on your other PC".into(),
            Source::Minecraft => "No longer in the Minecraft launcher".into(),
            s => format!("No longer in {}", s.display()),
        }
    }

    pub const ALL: [Source; 23] = [
        Source::Steam,
        Source::Faugus,
        Source::Heroic,
        Source::Lutris,
        Source::Bottles,
        Source::Itch,
        Source::Desktop,
        Source::Manual,
        Source::Epic,
        Source::Gog,
        Source::Amazon,
        Source::BattleNet,
        Source::Ea,
        Source::Ubisoft,
        Source::Rockstar,
        Source::Riot,
        Source::HoYoPlay,
        Source::Minecraft,
        Source::Moonlight,
        Source::Addon,
        Source::Emulator,
        Source::Romm,
        Source::Paired,
    ];

    /// Stable key used in the database and config. Never change these strings.
    pub fn key(self) -> &'static str {
        match self {
            Source::Steam => "steam",
            Source::Faugus => "faugus",
            Source::Heroic => "heroic",
            Source::Lutris => "lutris",
            Source::Bottles => "bottles",
            Source::Itch => "itch",
            Source::Desktop => "desktop",
            Source::Manual => "manual",
            Source::Epic => "epic",
            Source::Gog => "gog",
            Source::Amazon => "amazon",
            Source::BattleNet => "battlenet",
            Source::Ea => "ea",
            Source::Ubisoft => "ubisoft",
            Source::Rockstar => "rockstar",
            Source::Riot => "riot",
            Source::HoYoPlay => "hoyoplay",
            Source::Minecraft => "minecraft",
            Source::Moonlight => "moonlight",
            Source::Addon => "addon",
            Source::Emulator => "emulator",
            Source::Romm => "romm",
            Source::Paired => "paired",
        }
    }

    pub fn from_key(s: &str) -> Option<Source> {
        Source::ALL.into_iter().find(|src| src.key() == s)
    }

    pub fn display(self) -> &'static str {
        match self {
            Source::Steam => "Steam",
            Source::Faugus => "Faugus",
            Source::Heroic => "Heroic",
            Source::Lutris => "Lutris",
            Source::Bottles => "Bottles",
            Source::Itch => "itch.io",
            Source::Desktop => "Shortcuts",
            Source::Manual => "Manual",
            Source::Epic => "Epic Games",
            Source::Gog => "GOG",
            Source::Amazon => "Amazon Games",
            Source::BattleNet => "Battle.net",
            Source::Ea => "EA app",
            Source::Ubisoft => "Ubisoft Connect",
            Source::Rockstar => "Rockstar",
            Source::Riot => "Riot Games",
            Source::HoYoPlay => "HoYoPlay",
            Source::Minecraft => "Minecraft",
            Source::Moonlight => "Moonlight",
            Source::Addon => "Add-on",
            Source::Emulator => "Emulators",
            Source::Romm => "RomM",
            Source::Paired => "Your other PCs",
        }
    }
}

/// How to start a game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchSpec {
    /// Run a program directly (no shell). `program` is looked up in PATH if not absolute.
    Command {
        program: String,
        args: Vec<String>,
        #[serde(default)]
        cwd: Option<PathBuf>,
        #[serde(default)]
        env: Vec<(String, String)>,
    },
    /// Open a URL / URI with the system handler (xdg-open), e.g. `heroic://launch/...`.
    Url(String),
    /// Steam game: launched through Steam (`steam://rungameid/<appid>`), tracked via the reaper process.
    Steam { appid: u32 },
}

/// Per-game launch customisation set by the user in Lodestar (never written back to Steam etc.).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaunchOverride {
    /// Steam-style launch options, e.g. `MANGOHUD=1 gamemoderun %command% -dx11`.
    /// `%command%` expands to the base command. Without `%command%` the text is appended as
    /// extra arguments. Leading `VAR=value` words become environment variables.
    pub options: String,
    /// Replace the source's launch command entirely (shell-like quoting, no shell is run).
    /// `options` are then applied around this command.
    pub command: Option<String>,
    /// Working directory for `command`.
    pub cwd: Option<PathBuf>,
}

impl LaunchOverride {
    pub fn is_empty(&self) -> bool {
        self.options.trim().is_empty()
            && self.command.as_deref().is_none_or(|c| c.trim().is_empty())
            && self.cwd.is_none()
    }
}

/// One launcher that has a game installed, when more than one has (an Epic game installed both in
/// Heroic and in Epic's own launcher). Edit → Installation picks which one Play uses
/// (`UserEdits::launch_via`); the scanner's own pick comes first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Install {
    /// Which launcher: `heroic`, `legendary` or `epic-launcher`; `itch` or `proton` ([`Install::PROTON`]).
    pub via: String,
    #[serde(default)]
    pub install_dir: Option<PathBuf>,
    pub launch: LaunchSpec,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    /// A Windows game of the itch app's, on the entry of the app itself ([`Install::ITCH`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub itch: Option<ItchGame>,
}

/// What the scan knows of a Windows game from itch besides how to start it: whether Lodestar may start it itself,
/// with Proton, and what the player may have to be asked first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItchGame {
    /// Why it is left to the itch app unless the player says otherwise; None: Lodestar starts it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub held: Option<ItchHeld>,
    /// Its programs, when several are equally good: the player says which.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<PathBuf>,
    /// How long it was played through the itch app, by that app's count.
    pub played_secs: u64,
    /// Which upload and build is installed: another one after an update.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub build: String,
}

/// Said wherever a game from itch is set to start without the itch app.
pub const ITCH_UPDATES: &str = "Updates come when you open the itch app.";

/// Said where the player can switch a game that has been played both ways.
pub const ITCH_SAVES: &str = "Saves made with Proton and with the itch app are kept apart. Only the first \
                              start on Automatic offers to copy them.";

/// Why a Windows game from itch stays with the itch app by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ItchHeld {
    /// The switch in Settings → Libraries → itch.io is off.
    Switch,
    NoProton,
    NoProgram,
    Several,
    /// It asks for the player's itch key.
    Key,
    Sandbox,
    /// The player gave it a launch command of their own in the itch app.
    Command,
}

impl ItchHeld {
    /// It came up without the player doing anything about the game (an update of it, a drive that isn't there): one
    /// that was moved to Proton stays with it, as its saves are there.
    fn keeps_proton(self) -> bool {
        matches!(self, ItchHeld::Key | ItchHeld::NoProton | ItchHeld::NoProgram | ItchHeld::Several)
    }

    /// It was only about which program is the game, and the player has said that.
    pub fn answered(self, runs: &ItchProton) -> bool {
        matches!(self, ItchHeld::NoProgram | ItchHeld::Several) && runs.program.is_some()
    }

    /// Why, in Edit → Installation.
    pub fn why(self) -> &'static str {
        match self {
            ItchHeld::Switch => "Windows games start with the itch app (Settings → Libraries → itch.io).",
            ItchHeld::NoProton => {
                "No Proton found. Install one in Steam, or GE-Proton with ProtonUp-Qt, to start it without the itch app."
            }
            ItchHeld::NoProgram => {
                "Lodestar can't tell which program is the game. To start it with Proton, set Starts with to Proton in Edit → Installation and choose it."
            }
            ItchHeld::Several => {
                "It has several programs. Play asks which one is the game, then starts it with Proton."
            }
            ItchHeld::Key => "This game signs in through the itch app. With Proton that part may not work.",
            ItchHeld::Sandbox => "This game runs in the itch app's sandbox. With Proton it runs outside it.",
            ItchHeld::Command => "You gave this game a launch command in the itch app. Proton doesn't use it.",
        }
    }
}

/// How Lodestar itself starts a Windows game from itch, where the player set it by hand.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItchProton {
    /// The game's program.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<PathBuf>,
    /// The Proton build's folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proton: Option<PathBuf>,
    /// The Wine prefix. Kept from the first start on: a game that is renamed on itch.io keeps its saves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<PathBuf>,
    /// The player was asked about the saves it has with the itch app, or there was nothing to ask.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    /// The build (`ItchGame::build`) the player went back to the itch app with, as it ended in an error with Proton.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

impl ItchProton {
    pub fn is_default(&self) -> bool {
        *self == ItchProton::default()
    }

    /// What `launch` (the scan's, `addgame::windows_launch`) runs, with which Proton build and in which prefix.
    pub fn of(launch: &LaunchSpec) -> ItchProton {
        let LaunchSpec::Command { args, env, .. } = launch else { return ItchProton::default() };
        let get = |k: &str| env.iter().find(|(a, _)| a == k).map(|(_, v)| PathBuf::from(v));
        let run = args.first().is_some_and(|a| a == "run");
        ItchProton {
            program: args.get(usize::from(run)).map(PathBuf::from),
            proton: get("PROTONPATH"),
            prefix: get("WINEPREFIX"),
            asked: false,
            failed: None,
        }
    }

    /// `launch`, the scan's (`addgame::windows_launch`), with what is set here.
    pub fn over(&self, launch: &LaunchSpec) -> LaunchSpec {
        let mut l = launch.clone();
        let LaunchSpec::Command { program, args, cwd, env } = &mut l else { return l };
        let mut set = |keys: &[&str], to: &Path| {
            for (_, v) in env.iter_mut().filter(|(k, _)| keys.contains(&k.as_str())) {
                *v = to.to_string_lossy().into_owned();
            }
        };
        if let Some(p) = &self.prefix {
            set(&["WINEPREFIX", "STEAM_COMPAT_DATA_PATH"], p);
        }
        if let Some(p) = &self.proton {
            set(&["PROTONPATH"], p);
            // (Started by Proton's own script when umu isn't there.)
            if Path::new(program).file_name().is_some_and(|n| n == "proton") {
                *program = p.join("proton").to_string_lossy().into_owned();
            }
        }
        if let Some(p) = &self.program {
            let run = args.first().is_some_and(|a| a == "run");
            let now = p.to_string_lossy().into_owned();
            // (The arguments the game's manifest gives are for the program it names.)
            if args.get(usize::from(run)) != Some(&now) {
                args.truncate(usize::from(run));
                args.push(now);
            }
            *cwd = p.parent().map(Path::to_path_buf);
        }
        l
    }
}

impl Install {
    /// The itch app, and Lodestar itself with Proton, for a Windows game from itch.
    pub const ITCH: &str = "itch";
    pub const PROTON: &str = "proton";

    /// The one of a game's `installs` that Play goes through: the player's pick (`launch_via`) while it is there,
    /// else the scan's. A Windows game from itch that was moved to Proton stays with it ([`ItchHeld::keeps_proton`]),
    /// and one with several programs goes there once the player chose one.
    pub fn used<'a>(installs: &'a [Install], launch_via: Option<&str>, itch: &ItchProton) -> Option<&'a Install> {
        let of = |via: &str| installs.iter().find(|i| i.via == via);
        let held = installs.iter().find_map(|i| i.itch.as_ref()).and_then(|i| i.held);
        let stays = itch.asked && held.is_some_and(ItchHeld::keeps_proton);
        let chosen = held == Some(ItchHeld::Several) && itch.program.is_some();
        launch_via.and_then(of).or_else(|| of(Install::PROTON).filter(|_| stays || chosen)).or(installs.first())
    }

    /// The launcher's name for the UI.
    pub fn label(&self) -> &str {
        match self.via.as_str() {
            "heroic" => "Heroic",
            "legendary" => "Legendary",
            "epic-launcher" => "Epic Games Launcher",
            Install::ITCH => "itch app",
            Install::PROTON => "Proton",
            other => other,
        }
    }
}

/// Local artwork files. All optional; paths are absolute.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Art {
    /// Portrait box art (~2:3), e.g. Steam `library_600x900.jpg`.
    pub cover: Option<PathBuf>,
    /// Wide background / hero image, e.g. Steam `library_hero.jpg`.
    pub hero: Option<PathBuf>,
    /// Transparent title logo, e.g. Steam `logo.png`.
    pub logo: Option<PathBuf>,
    /// Small square icon.
    pub icon: Option<PathBuf>,
    /// Wide capsule/header (~460x215), e.g. Steam `header.jpg`.
    pub banner: Option<PathBuf>,
    /// The game's own clip or trailer, which themes can play in place of a picture
    /// (`{art.video}`): the user's, else a store clip downloaded for it when that is switched on
    /// (`art::video::is_store_clip`); no scanner sets it. Left out of the stored text while
    /// empty, so a library without videos is written as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<PathBuf>,
}

impl Art {
    /// Fill any empty slot from `other`.
    pub fn fill_from(&mut self, other: &Art) {
        fn f(a: &mut Option<PathBuf>, b: &Option<PathBuf>) {
            if a.is_none() {
                a.clone_from(b);
            }
        }
        f(&mut self.cover, &other.cover);
        f(&mut self.hero, &other.hero);
        f(&mut self.logo, &other.logo);
        f(&mut self.icon, &other.icon);
        f(&mut self.banner, &other.banner);
        f(&mut self.video, &other.video);
    }

    /// The picture behind the game's page: the background, else the banner, else the cover
    /// (what a `background_placement` crops).
    pub fn background(&self) -> Option<&PathBuf> {
        self.hero.as_ref().or(self.banner.as_ref()).or(self.cover.as_ref())
    }

    pub fn is_empty(&self) -> bool {
        self.cover.is_none()
            && self.hero.is_none()
            && self.logo.is_none()
            && self.icon.is_none()
            && self.banner.is_none()
            && self.video.is_none()
    }
}

/// How well a game plays with a controller (Steam's own classification).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ControllerSupport {
    Full,
    Partial,
    /// Explicitly no controller support (only ever set by the user).
    None,
}

impl ControllerSupport {
    pub fn label(self) -> &'static str {
        match self {
            ControllerSupport::Full => "Full controller support",
            ControllerSupport::Partial => "Partial controller support",
            ControllerSupport::None => "No controller support",
        }
    }
    /// Playable on the couch (full or partial support).
    pub fn is_playable(self) -> bool {
        matches!(self, ControllerSupport::Full | ControllerSupport::Partial)
    }
}

/// Steam Deck compatibility rating (a good hint for how well a game runs on Linux).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeckRating {
    Verified,
    Playable,
    Unsupported,
}

impl DeckRating {
    pub fn label(self) -> &'static str {
        match self {
            DeckRating::Verified => "Steam Deck Verified",
            DeckRating::Playable => "Steam Deck Playable",
            DeckRating::Unsupported => "Steam Deck Unsupported",
        }
    }
}

/// Where the player is with a game (user-set; shown, filtered and grouped on).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionStatus {
    NotPlayed,
    PlanToPlay,
    Playing,
    OnHold,
    Beaten,
    Completed,
    Abandoned,
}

impl CompletionStatus {
    pub const ALL: [CompletionStatus; 7] = [
        CompletionStatus::NotPlayed,
        CompletionStatus::PlanToPlay,
        CompletionStatus::Playing,
        CompletionStatus::OnHold,
        CompletionStatus::Beaten,
        CompletionStatus::Completed,
        CompletionStatus::Abandoned,
    ];
    pub fn label(self) -> &'static str {
        match self {
            CompletionStatus::NotPlayed => "Not played",
            CompletionStatus::PlanToPlay => "Plan to play",
            CompletionStatus::Playing => "Playing",
            CompletionStatus::OnHold => "On hold",
            CompletionStatus::Beaten => "Beaten",
            CompletionStatus::Completed => "Completed",
            CompletionStatus::Abandoned => "Abandoned",
        }
    }
}

/// A named web link of a game (store page, wiki, ProtonDB …).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameLink {
    pub name: String,
    pub url: String,
}

/// How Lodestar decides a game launched by an action is still running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackingMode {
    /// The launched process tree / session / launch tag (Steam: its reaper).
    #[default]
    Default,
    /// Only the started process itself.
    Process,
    /// Any process whose executable or working directory is inside the game's install folder
    /// (launchers that hand off to the real game).
    Folder,
    /// Don't track (no playtime).
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    /// Run a program (`path` + `args`, shell-like quoting, no shell).
    #[default]
    Command,
    /// Open a URL / URI with the system handler.
    Url,
    /// Open a file with its default application.
    File,
    /// Emulated games: start the game's ROM with an emulator + profile (Playnite's emulator
    /// action): `args` are extra arguments placed by the profile's template, or the whole
    /// argument list with `replace_args`.
    Emulator,
}

/// A user-defined way to start something for a game ("Play", "Settings", "Launcher" …).
/// `path`, `args` and `cwd` may use `{InstallDir}`, `{Name}`, `{GameId}`, `{Prefix}`, `{Proton}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameAction {
    pub name: String,
    pub kind: ActionKind,
    pub path: String,
    pub args: String,
    pub cwd: Option<String>,
    pub tracking: TrackingMode,
    /// The Play button runs this action (instead of the source's own launch). With several
    /// Play actions, Play asks which one ("Choose what to play"; the first is the default).
    pub play: bool,
    /// Emulator actions: the emulator instance id (None = the game's emulator, automatic).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emulator: Option<String>,
    /// Emulator actions: the profile within `emulator` (None = its best one for the game).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Emulator actions: `args` replace the profile's arguments (`{Rom}` / `{rom}` is filled in,
    /// the ROM is added at the end when they don't name it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace_args: bool,
    /// Emulator actions: the emulator's switches for this action (absent = the game's / global).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub options: std::collections::BTreeMap<String, bool>,
    /// Emulator actions: which of the game's ROMs it starts (`GameRom::key`; None = the
    /// default ROM, the first of the list).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rom: Option<String>,
    /// Emulator actions: Play asks which profile of the emulator to use (Playnite's "Choose on
    /// startup"): one choice per profile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub choose_profile: bool,
    /// Emulator actions: Play asks which of the game's ROMs to start: one choice per ROM.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub choose_rom: bool,
}

/// One ROM of an emulated game (Edit → Installation → ROMs; Playnite's ROM list): "Pokemon
/// Blue" + "Pokemon Azul" in one entry, or a PS3 game's `EBOOT.BIN` + its online mode's
/// `o/MGO2.SELF`. The list is stored only once the user changes it; until then the game has one
/// ROM, the file(s) the scan found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameRom {
    /// What Play's chooser calls it ("" = the game's name for the scanned ROM, else the file's).
    pub name: String,
    /// "" = the file(s) the scan found (follows rescans; a multi-disc set is one ROM). Else a
    /// file or folder, `{InstallDir}/…` when it is inside the game's folder.
    pub path: String,
}

/// What one line of "Choose what to play" starts (also "Always use this", `UserEdits::play_default`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayChoice {
    /// The Play action (`edits.actions[i]`); None = the game's own launch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<usize>,
    /// The action's name when it was chosen (a remembered choice only applies to the same one).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub action_name: String,
    /// The emulator of the profile below (the action's own, or the one Automatic picked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emulator: Option<String>,
    /// The emulator profile ("Choose when playing").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The ROM (`GameRom::key`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rom: Option<String>,
    /// "Choose disc": the disc's file, stored like `UserEdits::start_file`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// Shell snippets run around a game session (run with `sh -c`, as the user).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameScripts {
    pub before_start: String,
    pub after_start: String,
    pub after_exit: String,
    /// Also run the global scripts from Settings.
    pub use_global: bool,
}

impl Default for GameScripts {
    fn default() -> Self {
        GameScripts {
            before_start: String::new(),
            after_start: String::new(),
            after_exit: String::new(),
            use_global: true,
        }
    }
}

/// Everything the user edited by hand in Edit Game Details. `None` / empty = use the source's
/// value. Stored as JSON (`edits_json`); applied over the source values when the game is loaded,
/// so rescans never overwrite edits.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserEdits {
    pub sort_name: Option<String>,
    pub platform: Option<String>,
    pub description: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genres: Option<Vec<String>>,
    /// Free-form features ("Single player", "Co-op", …).
    pub features: Option<Vec<String>>,
    /// `Some(CLEARED_YEAR)` = cleared by the user.
    pub release_year: Option<i32>,
    /// "YYYY-MM-DD" when the full date is known.
    pub release_date: Option<String>,
    pub series: Option<String>,
    pub age_rating: Option<String>,
    pub region: Option<String>,
    pub completion: Option<CompletionStatus>,
    /// 0..=100
    pub user_score: Option<u8>,
    /// `Some(CLEARED_SCORE)` = cleared by the user (also `community_score`).
    pub critic_score: Option<u8>,
    pub community_score: Option<u8>,
    pub version: Option<String>,
    /// Manual: a file path or URL.
    pub manual: Option<String>,
    pub notes: String,
    /// Game options: this game's overrides of the global defaults.
    /// Lenient: one invalid option (a newer build's enum value, a hand edit) drops only itself.
    #[serde(
        default,
        skip_serializing_if = "crate::game_options::GameOptions::is_default",
        deserialize_with = "crate::game_options::deserialize_lenient"
    )]
    pub game_options: crate::game_options::GameOptions,
    /// Deprecated: migrated into `game_options.hdr` on load (see [`UserEdits::migrate`]); kept so
    /// old `edits_json` rows (`"hdr":true`) still parse.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hdr: bool,
    pub install_dir: Option<PathBuf>,
    /// The player said in Edit that this is the game's folder. (Add Game notes a folder too: the program's.)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder_chosen: bool,
    pub installed: Option<bool>,
    pub install_size: Option<u64>,
    /// The launcher Play uses when several have the game (`Install::via`); None = the scanner's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_via: Option<String>,
    /// A Windows game from itch that Lodestar starts itself.
    #[serde(default, skip_serializing_if = "ItchProton::is_default")]
    pub itch: ItchProton,
    /// The user's own links (automatic ones come from `Game::auto_links`).
    pub links: Vec<GameLink>,
    pub hide_auto_links: bool,
    pub actions: Vec<GameAction>,
    pub scripts: GameScripts,
    /// Where the logo sits on the game page (dragged / resized by the user); None = automatic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_placement: Option<LogoPlacement>,
    /// The same on a game page a desktop theme draws, relative to that theme's header picture,
    /// so moving the logo on one layout never puts it somewhere odd on the other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub themed_logo_placement: Option<LogoPlacement>,
    /// The logo (or the name) is left off the game page (Arrange mode → Hide logo).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub logo_hidden: bool,
    /// Which part of the background shows (Arrange mode, panned / zoomed by the user); None =
    /// automatic. Used by every box the background fills (header, ambient, controller mode).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crop::deserialize_background_lenient"
    )]
    pub background_placement: Option<BackgroundPlacement>,
    /// Emulated games: the emulator instance id the user picked for this game (None = automatic).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emulator: Option<String>,
    /// Emulated games: the profile within `emulator` (None = the emulator's best one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emulator_profile: Option<String>,
    /// Emulated games: the emulator's switches for this game (absent = the console's / global).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub emulator_options: std::collections::BTreeMap<String, bool>,
    /// Emulated games: extra emulator arguments for this game (placed by the profile's template).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub emulator_args: String,
    /// Emulated games started through shadPS4's launcher: the version this game starts with, by
    /// its program (None = the emulator's choice).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emulator_version: Option<String>,
    /// Emulated games: the ROM list (empty = one ROM, the scanned one). The first is the default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roms: Vec<GameRom>,
    /// "Choose what to play" → "Always use this": Play starts this one without asking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_default: Option<PlayChoice>,
    /// Emulated games: the one of the scanned ROM's files Play starts, chosen by the user (Edit →
    /// Installation → "Start this file"), stored like a ROM path. None, or a file that isn't one
    /// of the game's any more: Lodestar picks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_file: Option<String>,
    /// The RetroAchievements game id the user set (Edit → Installation); shows as
    /// `Metadata::ra_game_id` and wins over the automatic match. Kept here so rescans never
    /// touch it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ra_game_id: Option<u32>,
    /// The store this game's description, genres and companies come from (Edit → General →
    /// Metadata from): asked by exact title when it doesn't know the game by id. None =
    /// automatic (its own store, then Settings → Metadata's list). Kept here so rescans never
    /// touch it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata_source: Option<crate::metadata::MetaSource>,
    /// Edit → Media → Video → "Show in controller themes": this game's own answer, over the
    /// player's choice for the theme. None = follow that choice. A value a newer Lodestar wrote
    /// reads as None.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "ThemeVideo::lenient")]
    pub theme_video: Option<ThemeVideo>,
}

/// What a controller theme's game background shows for one game (`UserEdits::theme_video`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeVideo {
    /// The game's own video first, whatever the choice for the theme.
    Video,
    /// Never a video of the game's, also in a theme that names `{art.video}` itself.
    Pictures,
}

impl ThemeVideo {
    fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<ThemeVideo>, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(ThemeVideo::deserialize(v).ok())
    }
}

/// A hand-placed logo on the game page, relative to the header image so it survives window
/// resizes: centre as a fraction of the header's width / height, height as a fraction of the
/// header's height (the width follows the logo's aspect ratio).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogoPlacement {
    pub cx: f32,
    pub cy: f32,
    pub h: f32,
}

impl LogoPlacement {
    /// Kept on screen and at a usable size whatever a hand-edited value says.
    pub fn clamped(self) -> LogoPlacement {
        let ok = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        LogoPlacement { cx: ok(self.cx, 0.0, 1.0, 0.5), cy: ok(self.cy, 0.0, 1.0, 0.5), h: ok(self.h, 0.05, 1.0, 0.3) }
    }
}

impl UserEdits {
    pub fn is_empty(&self) -> bool {
        *self == UserEdits::default()
    }

    /// Move the old `hdr: true` into `game_options.hdr` (On, unless the game already has its own
    /// HDR value). Idempotent; the next save persists the result.
    pub fn migrate(&mut self) {
        if self.hdr {
            if self.game_options.hdr == crate::game_options::Tri::Default {
                self.game_options.hdr = crate::game_options::Tri::On;
            }
            self.hdr = false;
        }
    }
}

/// What an emulated game is: its console, ROM files and identity. Stored as JSON (`emu_json`),
/// rewritten by every scan. The launch command is rebuilt from it at play time (so a different
/// emulator choice applies without a rescan).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmuRef {
    /// Playnite platform id ("sony_playstation2").
    pub platform: String,
    /// ROM folder id (config key, or "auto-<hash>" for auto-found roots).
    pub folder: String,
    /// What is launched by default: .m3u/.cue/.iso/.chd/.rvz/.nsp/… or a folder (Wii U, PS3).
    pub rom: PathBuf,
    /// The game's other files (bins, other discs): size, ROM list, alternative launch files.
    pub files: Vec<PathBuf>,
    /// Emulator instance id chosen at scan time ("" = none found).
    pub emulator: String,
    /// Profile id within `emulator`.
    pub profile: String,
    pub serial: Option<String>,
    /// Lower-case 8 hex digits.
    pub crc: Option<String>,
    /// No-Intro / Redump name from the hash database (the best libretro art key).
    pub dat_name: Option<String>,
    pub region: Option<String>,
    /// The param.sfo CATEGORY of a PS Vita archive (.vpk / .zip): "gd" a game, "gp" an update or
    /// the game with its update merged in, which Vita3K installs only over the game itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// The updates among `files`: listed with the game, never started by themselves.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub updates: Vec<PathBuf>,
    /// The DLC among `files`, likewise.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dlc: Vec<PathBuf>,
}

/// Descriptive metadata (from scanners or online lookup).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metadata {
    pub description: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub genres: Vec<String>,
    pub release_year: Option<i32>,
    /// From Steam's app data (`controller_support` / categories 28, 18) or the store.
    #[serde(default)]
    pub controller: Option<ControllerSupport>,
    #[serde(default)]
    pub deck: Option<DeckRating>,
    /// ProtonDB rating tier ("platinum", "gold", "silver", "bronze", "borked", "native", "pending").
    #[serde(default)]
    pub protondb: Option<String>,
    /// "YYYY-MM-DD" when the full date is known (IGDB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    /// IGDB themes ("Fantasy", "Horror" …).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<String>,
    /// Modes and perspectives ("Single player", "Co-operative", "Side view" …).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// 0..=100 (IGDB `aggregated_rating`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critic_score: Option<u8>,
    /// 0..=100 (IGDB `rating`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community_score: Option<u8>,
    /// The game's IGDB page, where the scores come from (the game page links it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub igdb_url: Option<String>,
    /// RetroAchievements game id the user set by hand (Edit → Installation), over the automatic
    /// match by ROM hash / name. Stored as `UserEdits::ra_game_id` (so rescans keep it) and
    /// applied here when the game loads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ra_game_id: Option<u32>,
    /// Series / franchise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    /// The English Wikipedia article `description` was taken from (its URL): the game page
    /// credits it ("From Wikipedia", CC BY-SA). Travels with `description` in every merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wikipedia: Option<String>,
    /// Fetched metadata only: what a lookup the user asked for (Edit → Download metadata…)
    /// found. It then wins over the scanner's own values (the user picked this game's data);
    /// background lookups only fill gaps.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub looked_up: bool,
    /// How many can play: "1", "1-4", "1+" (single player and multiplayer
    /// of unknown size), "2+". From Steam's categories or IGDB's game modes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub players: Option<String>,
    /// A store's own tags for the game (an add-on's `tags`): fetched data, never the user's Tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The game's page on its store (an add-on's `store_url`), shown with the game's links.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store_url: Option<String>,
    /// More pages about the game (an add-on's `links`), shown with the game's links.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<GameLink>,
    /// Store-specific values an add-on knows and Lodestar doesn't (an add-on's `extra`), for
    /// themes; nothing in Lodestar's own pages shows them.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub extra: std::collections::BTreeMap<String, String>,
    /// "PEGI 18", "ESRB M", "adult" … (an add-on's `age_rating`); the user's own one wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_rating: Option<String>,
    /// An add-on game the add-on can't install or uninstall (`can_install: false`), whatever
    /// the add-on can do for its other games.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_install: Option<bool>,
    /// How long the game takes to finish (IGDB's time to beat, or an add-on's `time_to_beat`).
    /// Read leniently: a value this build can't read drops only itself, never the rest of the
    /// game's metadata.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient_time_to_beat")]
    pub time_to_beat: Option<TimeToBeat>,
}

/// How long players take to finish a game, in seconds: IGDB's "time to beat" (its `hastily`,
/// `normally` and `completely`), or a metadata add-on's (`time_to_beat`, in hours).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeToBeat {
    /// The main story ("hastily" on IGDB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main: Option<u32>,
    /// The main story and the extras ("normally").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<u32>,
    /// Everything ("completely": completionist).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub complete: Option<u32>,
    /// Where the numbers come from ("IGDB", an add-on's name), credited on the game page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl TimeToBeat {
    /// The longest time accepted (10,000 hours): anything longer is a typo or a joke entry.
    pub const MAX_SECS: u32 = 10_000 * 3600;

    /// The three times with the ones out of range dropped (None when none is left).
    pub fn checked(main: Option<u64>, extra: Option<u64>, complete: Option<u64>) -> Option<TimeToBeat> {
        let ok = |s: Option<u64>| s.filter(|&s| s > 0 && s <= u64::from(Self::MAX_SECS)).map(|s| s as u32);
        let t = TimeToBeat { main: ok(main), extra: ok(extra), complete: ok(complete), source: None };
        t.typical().is_some().then_some(t)
    }

    /// The time the sort, the filter and the game page's quick fact go by: the main story, or
    /// the nearest one known when that is missing (main + extras, then completionist).
    pub fn typical(&self) -> Option<u32> {
        self.main.or(self.extra).or(self.complete)
    }

    /// `(label, seconds)` of each time known, in the order the game page lists them.
    pub fn rows(&self) -> Vec<(&'static str, u32)> {
        [("Main story", self.main), ("Main + extras", self.extra), ("Completionist", self.complete)]
            .into_iter()
            .filter_map(|(l, s)| Some((l, s?)))
            .collect()
    }
}

/// `Metadata::time_to_beat` as stored, or None when it can't be read (a newer build's shape):
/// `json_or_default` would otherwise drop the game's whole fetched metadata.
fn lenient_time_to_beat<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<TimeToBeat>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value::<TimeToBeat>(v).ok().filter(|t| t.typical().is_some()))
}

/// A time to beat as people read it: "45m" under an hour, half hours under ten hours
/// ("3h 30m"), whole hours after that ("12h").
pub fn format_time_to_beat(secs: u32) -> String {
    let secs = u64::from(secs);
    if secs < 3600 {
        let m = ((secs + 150) / 300 * 5).max(5);
        return if m >= 60 { "1h".into() } else { format!("{m}m") };
    }
    if secs < 10 * 3600 {
        let halves = (secs + 900) / 1800;
        let (h, half) = (halves / 2, halves % 2 == 1);
        return if half { format!("{h}h 30m") } else { format!("{h}h") };
    }
    format!("{}h", (secs + 1800) / 3600)
}

/// "1" / "1-4" / "1+" / "2+" from whether a game has a single-player mode, a multiplayer
/// mode, and the most players a mode allows (0 = unknown). None when nothing is known.
pub fn players_text(single: bool, multi: bool, max: u32) -> Option<String> {
    let lo = if single || !multi { 1 } else { 2 };
    match (single, multi) {
        (_, true) if max > lo => Some(format!("{lo}-{max}")),
        (true, true) => Some("1+".into()),
        (false, true) => Some("2+".into()),
        (true, false) => Some("1".into()),
        (false, false) if max > 0 => Some(if max == 1 { "1".into() } else { format!("1-{max}") }),
        (false, false) => None,
    }
}

/// Players from game modes / feature names ("Single player", "Multiplayer", "Co-operative",
/// "Split screen" …, IGDB's and Steam's wording).
pub fn players_from_features(features: &[String]) -> Option<String> {
    let (single, multi) = player_modes(features);
    players_text(single, multi, 0)
}

/// (has a single-player mode, has a multiplayer mode) from game mode / feature names.
pub fn player_modes(features: &[String]) -> (bool, bool) {
    let mut single = false;
    let mut multi = false;
    for f in features {
        let l = f.to_ascii_lowercase();
        if l.contains("single") {
            single = true;
        } else if l.contains("multi")
            || l.contains("co-op")
            || l.contains("cooperative")
            || l.contains("co-operative")
            || l.contains("split screen")
            || l.contains("split-screen")
            || l.contains("pvp")
            || l.contains("battle royale")
            || l.contains("mmo")
        {
            multi = true;
        }
    }
    (single, multi)
}

/// Steam's store category ids (store and local app data) by what they say about how the game
/// plays. The rest (achievements, cloud saves, trading cards …) say nothing about that.
pub mod steam_category {
    /// Single-player.
    pub const SINGLE: u64 = 2;
    /// Multi-player, MMO, Cross-Platform Multiplayer, Online PvP, Shared/Split Screen PvP,
    /// LAN PvP, PvP.
    pub const MULTI: [u64; 7] = [1, 20, 27, 36, 37, 47, 49];
    /// Co-op, Online Co-op, Shared/Split Screen Co-op, LAN Co-op.
    pub const COOP: [u64; 4] = [9, 38, 39, 48];
    /// Shared/Split Screen, Shared/Split Screen PvP, Shared/Split Screen Co-op.
    pub const SPLIT_SCREEN: [u64; 3] = [24, 37, 39];
    /// MMO.
    pub const MMO: u64 = 20;
}

/// Players from Steam category ids: single-player, and any multiplayer, co-op or split screen
/// mode.
pub fn players_from_steam_categories(cats: &[u64]) -> Option<String> {
    use steam_category::*;
    let single = cats.contains(&SINGLE);
    let multi = cats.iter().any(|c| MULTI.contains(c) || COOP.contains(c) || SPLIT_SCREEN.contains(c));
    players_text(single, multi, 0)
}

/// The game modes Steam's category ids stand for, in IGDB's words (`Metadata::features` holds
/// IGDB's game modes for other games, and the Features facet groups by name).
pub fn features_from_steam_categories(cats: &[u64]) -> Vec<String> {
    use steam_category::*;
    let has = |ids: &[u64]| cats.iter().any(|c| ids.contains(c));
    [
        (cats.contains(&SINGLE), "Single player"),
        (has(&MULTI), "Multiplayer"),
        (has(&COOP), "Co-operative"),
        (has(&SPLIT_SCREEN), "Split screen"),
        (cats.contains(&MMO), "Massively Multiplayer Online (MMO)"),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, name)| name.to_string())
    .collect()
}

/// `UserEdits::release_year` of a year the user cleared (no real game is from year 0).
pub const CLEARED_YEAR: i32 = 0;
/// `UserEdits::critic_score` / `community_score` the user cleared (scores are 0..=100).
pub const CLEARED_SCORE: u8 = u8::MAX;

impl Metadata {
    /// What an explicit lookup stores over the metadata fetched before (`self`): everything
    /// `found` has, and nothing left from an earlier (maybe wrong) match — except the facts of
    /// a Steam app id (controller support, Steam Deck, ProtonDB), which aren't about the name
    /// looked up and stay until they are answered again.
    pub fn replaced_by(&self, found: &Metadata) -> Metadata {
        let mut m = found.clone();
        if m.controller.is_none() {
            m.controller = self.controller;
        }
        if m.deck.is_none() {
            m.deck = self.deck;
        }
        if m.protondb.is_none() {
            m.protondb.clone_from(&self.protondb);
        }
        m.looked_up = true;
        m
    }

    /// Drop every field `known` already has (so a merge that lets new values win only fills
    /// gaps).
    pub fn keep_only_missing(&mut self, known: &Metadata) {
        fn drop<T>(v: &mut Option<T>, k: &Option<T>) {
            if k.is_some() {
                *v = None;
            }
        }
        fn drop_list(v: &mut Vec<String>, k: &[String]) {
            if !k.is_empty() {
                v.clear();
            }
        }
        if known.description.is_some() {
            self.wikipedia = None;
        }
        drop(&mut self.description, &known.description);
        drop(&mut self.developer, &known.developer);
        drop(&mut self.publisher, &known.publisher);
        drop(&mut self.release_year, &known.release_year);
        drop(&mut self.release_date, &known.release_date);
        drop(&mut self.critic_score, &known.critic_score);
        drop(&mut self.community_score, &known.community_score);
        drop(&mut self.igdb_url, &known.igdb_url);
        drop(&mut self.series, &known.series);
        drop(&mut self.controller, &known.controller);
        drop(&mut self.deck, &known.deck);
        drop(&mut self.protondb, &known.protondb);
        drop(&mut self.players, &known.players);
        drop(&mut self.ra_game_id, &known.ra_game_id);
        drop_list(&mut self.genres, &known.genres);
        drop_list(&mut self.themes, &known.themes);
        drop_list(&mut self.features, &known.features);
        drop_list(&mut self.tags, &known.tags);
        drop(&mut self.store_url, &known.store_url);
        drop(&mut self.age_rating, &known.age_rating);
        drop(&mut self.time_to_beat, &known.time_to_beat);
        if !known.links.is_empty() {
            self.links.clear();
        }
        if !known.extra.is_empty() {
            self.extra.clear();
        }
    }

    pub fn fill_from(&mut self, other: &Metadata) {
        if self.controller.is_none() {
            self.controller = other.controller;
        }
        if self.deck.is_none() {
            self.deck = other.deck;
        }
        if self.protondb.is_none() {
            self.protondb.clone_from(&other.protondb);
        }
        if self.description.is_none() {
            self.description.clone_from(&other.description);
            // The credit belongs to whichever description is kept.
            self.wikipedia.clone_from(&other.wikipedia);
        }
        if self.developer.is_none() {
            self.developer.clone_from(&other.developer);
        }
        if self.publisher.is_none() {
            self.publisher.clone_from(&other.publisher);
        }
        if self.genres.is_empty() {
            self.genres.clone_from(&other.genres);
        }
        if self.release_year.is_none() {
            self.release_year = other.release_year;
        }
        if self.release_date.is_none() {
            self.release_date.clone_from(&other.release_date);
        }
        if self.themes.is_empty() {
            self.themes.clone_from(&other.themes);
        }
        if self.features.is_empty() {
            self.features.clone_from(&other.features);
        }
        if self.critic_score.is_none() {
            self.critic_score = other.critic_score;
        }
        if self.community_score.is_none() {
            self.community_score = other.community_score;
        }
        if self.igdb_url.is_none() {
            self.igdb_url.clone_from(&other.igdb_url);
        }
        if self.series.is_none() {
            self.series.clone_from(&other.series);
        }
        if self.players.is_none() {
            self.players.clone_from(&other.players);
        }
        if self.ra_game_id.is_none() {
            self.ra_game_id = other.ra_game_id;
        }
        if self.tags.is_empty() {
            self.tags.clone_from(&other.tags);
        }
        if self.store_url.is_none() {
            self.store_url.clone_from(&other.store_url);
        }
        if self.links.is_empty() {
            self.links.clone_from(&other.links);
        }
        if self.extra.is_empty() {
            self.extra.clone_from(&other.extra);
        }
        if self.age_rating.is_none() {
            self.age_rating.clone_from(&other.age_rating);
        }
        if self.can_install.is_none() {
            self.can_install = other.can_install;
        }
        // The three times belong together: one source's, never mixed with another's.
        if self.time_to_beat.is_none() {
            self.time_to_beat.clone_from(&other.time_to_beat);
        }
    }
}

/// What a scanner reports for one game. Merged into the DB by `(source, source_id)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScannedGame {
    pub source: Source,
    /// Stable id within the source (Steam appid, Faugus gameid, desktop file id …).
    pub source_id: String,
    pub name: String,
    pub installed: bool,
    pub install_dir: Option<PathBuf>,
    pub launch: Option<LaunchSpec>,
    pub art: Art,
    pub meta: Metadata,
    /// Playtime the source itself knows about (Steam, Lutris, Heroic). Replaces the stored value
    /// when it is larger.
    pub playtime_secs: Option<u64>,
    /// Unix seconds.
    pub last_played: Option<i64>,
    pub size_bytes: Option<u64>,
    /// "linux", "windows", … when known.
    pub platform: Option<String>,
    /// For desktop entries that are really shortcuts into another source
    /// (e.g. `steam steam://rungameid/123`): that source and its id, so the orchestrator
    /// can drop the duplicate and borrow its art.
    pub duplicate_of: Option<(Source, String)>,
    /// Launch options configured in the source launcher (Steam's per-game "Launch Options",
    /// Faugus launch_arguments …). Informational: shown read-only in the editor.
    pub source_launch_options: Option<String>,
    /// Emulated games (`Source::Emulator`): console, ROM files and identity.
    pub emu: Option<EmuRef>,
    /// Entries of other sources this game takes the place of (a RomM game once downloaded: the
    /// ROM found on disk replaces it): their library rows hand the user's data (favourite,
    /// tags, collections, playtime …) to this game's row and go (`Db::merge_scan`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub absorbs: Vec<(Source, String)>,
    /// Every launcher that has the game installed, when more than one has (see [`Install`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub installs: Vec<Install>,
    /// Add-on games: the add-on's own source label ("DLsite"), kept on the row so the label
    /// outlives the add-on (`addons::source_label`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_label: Option<String>,
    /// The store a launcher installed the game from and the game's id there (Lutris's
    /// `service` / `service_id`: "gog", "1207664663"), lowercase store name. What an add-on's
    /// claim may name instead of the launcher's own id (`scan::claims`). Not stored.
    #[serde(skip)]
    pub service: Option<(String, String)>,
    /// Add-on games: the game of another library this entry says it is (`same_as`). That
    /// game's row folds into this one after the scan (`scan::claims`). Not stored.
    #[serde(skip)]
    pub same_as: Option<SameAs>,
    /// Its store app is still loading it: not in the library as installed yet
    /// (`stores::settle_loading`). Stored as `Game::downloading`.
    #[serde(skip)]
    pub loading: crate::scan::wine_launchers::Loading,
}

/// An add-on game's claim on a game another library lists: `"same_as": {"source", "id",
/// "service"?}` of its `list` entry (contract 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SameAs {
    /// The other library.
    pub source: Source,
    /// That library's id of the game; with `service`, the game's id in that store.
    pub id: String,
    /// The store the other library installed the game from ("dlsite"): `id` is matched
    /// against [`ScannedGame::service`] then.
    pub service: Option<String>,
    /// The entry had a `launch` of its own (else the claimed game's launch is used).
    pub own_launch: bool,
}

/// A shortcut a scan leaves out because it starts another library's game (a `.desktop` file that
/// runs a Steam, Heroic, Lutris or Faugus game, a Steam shortcut to a Faugus game). A library row
/// the shortcut has from an earlier scan folds into that game's row
/// (`Db::merge_scan_with_shortcuts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DroppedShortcut {
    /// The shortcut's own source and id.
    pub shortcut: (Source, String),
    /// The game it starts. A Heroic target may be stored as Epic, GOG or Amazon.
    pub target: (Source, String),
}

impl ScannedGame {
    pub fn new(source: Source, source_id: impl Into<String>, name: impl Into<String>) -> Self {
        ScannedGame {
            source,
            source_id: source_id.into(),
            name: name.into(),
            installed: true,
            install_dir: None,
            launch: None,
            art: Art::default(),
            meta: Metadata::default(),
            playtime_secs: None,
            last_played: None,
            size_bytes: None,
            platform: None,
            duplicate_of: None,
            source_launch_options: None,
            emu: None,
            absorbs: vec![],
            installs: vec![],
            source_label: None,
            service: None,
            same_as: None,
            loading: Default::default(),
        }
    }
}

/// What a PC counted of a game.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counted {
    pub secs: u64,
    #[serde(default)]
    pub count: u32,
    #[serde(default)]
    pub last: Option<i64>,
    /// [`Game::counter`].
    #[serde(default)]
    pub counter: Option<String>,
    /// When the game came into that library.
    #[serde(default)]
    pub added: i64,
}

/// … another PC of the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnPc {
    pub pc: String,
    pub counted: Counted,
    /// So much of it was counted before one library was made from the other: this PC has it too.
    pub same_secs: u64,
    pub same_count: u32,
}

impl OnPc {
    /// Its hours, without those.
    pub fn secs(&self) -> u64 {
        self.counted.secs.saturating_sub(self.same_secs)
    }
}

/// A game in the library (DB row + user data).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Game {
    pub id: GameId,
    pub source: Source,
    pub source_id: String,
    /// Name as reported by the source.
    pub name: String,
    /// Name the user set; overrides `name` everywhere when present.
    pub user_name: Option<String>,
    /// Lowercased, leading articles removed; used for sorting and letter jumps.
    pub sort_name: String,
    pub installed: bool,
    pub install_dir: Option<PathBuf>,
    pub launch: Option<LaunchSpec>,
    pub art: Art,
    pub meta: Metadata,
    pub playtime_secs: u64,
    pub last_played: Option<i64>,
    pub play_count: u32,
    /// What the player's other PCs counted, where the libraries are kept in step. The three above are this PC's.
    #[serde(skip)]
    pub elsewhere: Vec<OnPc>,
    /// Unix seconds when first seen.
    pub added: i64,
    /// Unix seconds of the last change to the game's data (edits, favourite, hidden, tags,
    /// artwork, metadata); None = not changed since it was added (or before 0.9).
    pub modified: Option<i64>,
    pub size_bytes: Option<u64>,
    pub platform: Option<String>,
    pub favorite: bool,
    pub hidden: bool,
    pub tags: Vec<String>,
    /// 0..=5
    pub user_rating: Option<u8>,
    /// User launch customisation (None = launch as the source does).
    pub launch_override: Option<LaunchOverride>,
    /// See `ScannedGame::source_launch_options`.
    pub source_launch_options: Option<String>,
    /// The user's own controller-support setting; overrides `meta.controller`.
    pub controller_override: Option<ControllerSupport>,
    /// Hand edits (already applied to `meta`, `platform`, `install_dir`, `installed`,
    /// `size_bytes`, `sort_name` when loaded; kept here so the editor knows what is overridden).
    pub edits: UserEdits,
    /// Values as the source / online lookup gave them, before `edits` (for "reset to source").
    pub source_meta: Metadata,
    /// Emulated games: console, ROM files and identity (see [`EmuRef`]).
    pub emu: Option<EmuRef>,
    /// Every launcher that has the game installed, when more than one has (see [`Install`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub installs: Vec<Install>,
    /// The game vanished from a library that scanned fine (None = it is there).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<Missing>,
    /// Add-on games: the add-on's source label as scanned (see `ScannedGame::source_label`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_label: Option<String>,
    /// Its store app is loading it for the first time, or stopped halfway: not installed, and never
    /// added so far (`stores::settle_loading`).
    #[serde(default)]
    pub downloading: bool,
}

/// A game no longer in the library it came from (e.g. a non-Steam shortcut deleted in Steam).
/// Kept because it has the user's data (playtime, favourite, tags …) until the user removes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    /// Unix seconds of the scan that first didn't find it.
    pub since: i64,
    /// The user chose Keep (Settings → Libraries → Missing games): no longer listed there.
    pub kept: bool,
}

impl Game {
    /// Who else counts its hours, for all PCs of the player: Steam, or a launcher that may share its count online
    /// (Heroic does for GOG, Lutris with an account, an add-on perhaps). None: only this PC.
    pub fn counter(&self) -> Option<&'static str> {
        match self.source {
            Source::Steam => (!self.source_id.starts_with("shortcut:")).then_some("steam"),
            Source::Epic | Source::Gog | Source::Amazon | Source::Lutris | Source::Addon => Some(self.source.key()),
            _ => None,
        }
    }

    /// The play time on all PCs. Where they share one count it is the largest.
    pub fn total_secs(&self) -> u64 {
        // (Of a shared count nothing is left out: it goes on for both.)
        if self.elsewhere.is_empty() {
            return self.playtime_secs;
        }
        let (mut sum, mut shared) = (0u64, vec![]);
        let mut add = |counter: Option<&str>, secs: u64| match counter {
            None => sum = sum.saturating_add(secs),
            Some(c) => match shared.iter_mut().find(|(of, _)| of == c) {
                Some((_, most)) => *most = secs.max(*most),
                None => shared.push((c.to_string(), secs)),
            },
        };
        add(self.counter(), self.playtime_secs);
        for e in &self.elsewhere {
            let counter = e.counted.counter.as_deref();
            let shared = counter.is_some() && counter == self.counter();
            add(counter, if shared { e.counted.secs } else { e.secs() });
        }
        shared.iter().fold(sum, |all, (_, secs)| all.saturating_add(*secs))
    }

    /// How often it was started from Lodestar, on all PCs.
    pub fn total_count(&self) -> u32 {
        let there = self.elsewhere.iter().map(|e| e.counted.count.saturating_sub(e.same_count));
        there.fold(self.play_count, u32::saturating_add)
    }

    /// When it was last played, on any PC.
    pub fn last_played_anywhere(&self) -> Option<i64> {
        self.elsewhere.iter().map(|e| e.counted.last).fold(self.last_played, Option::max)
    }

    /// … for the lists of what to go on with: one that isn't installed here only by its plays here.
    pub fn recently_played(&self) -> Option<i64> {
        if self.installed { self.last_played_anywhere() } else { self.last_played }
    }

    /// The hours of each PC, this one first, where others count besides it. (Of a count they share there is no telling
    /// which are whose.)
    pub fn hours_of_each(&self) -> Option<String> {
        let own =
            |e: &&OnPc| e.secs() > 0 && (e.counted.counter.is_none() || e.counted.counter.as_deref() != self.counter());
        let there: Vec<_> = self.elsewhere.iter().filter(own).collect();
        if there.is_empty() {
            return None;
        }
        let mut by_pc: Vec<(&str, u64)> = vec![];
        for e in there {
            // (Once, also a PC that was removed and has another key now.)
            match by_pc.iter_mut().find(|p| p.0 == e.pc) {
                Some(p) => p.1 = p.1.saturating_add(e.secs()),
                None => by_pc.push((&e.pc, e.secs())),
            }
        }
        let mut each = vec![format!("{} here", format_playtime(self.playtime_secs))];
        each.extend(by_pc.iter().map(|(pc, secs)| format!("{} on {pc}", format_playtime(*secs))));
        Some(each.join(", "))
    }

    /// What the scan knows of a Windows game from itch.
    pub fn itch_game(&self) -> Option<&ItchGame> {
        self.installs.iter().find_map(|i| i.itch.as_ref())
    }

    /// What starts a game that has several ways ([`Game::installs`]): "Automatic (Proton)", "itch app".
    pub fn starts_with(&self) -> String {
        let chosen = self.edits.launch_via.as_ref().is_some_and(|v| self.installs.iter().any(|i| i.via == *v));
        match self.install_used() {
            Some(i) if chosen => i.label().to_string(),
            Some(i) => format!("Automatic ({})", i.label()),
            None => "Automatic".into(),
        }
    }

    fn install_used(&self) -> Option<&Install> {
        Install::used(&self.installs, self.edits.launch_via.as_deref(), &self.edits.itch)
    }

    /// A game from itch whose saves so far are where the itch app runs it: it was never started with Proton, or the
    /// app is what starts it now. Also while it isn't installed.
    pub fn itch_saves_by_app(&self) -> bool {
        let via = self.edits.launch_via.as_deref();
        let by_proton = if self.installs.is_empty() {
            self.edits.itch.prefix.is_some()
        } else {
            self.itch_with_proton() && (self.edits.itch.asked || via == Some(Install::PROTON))
        };
        self.source == Source::Itch && (via == Some(Install::ITCH) || !by_proton)
    }

    /// What there is to know about that choice for a Windows game from itch.
    pub fn starts_with_note(&self) -> Option<&'static str> {
        let itch = self.itch_game()?;
        let held = itch.held.filter(|h| !(self.itch_with_proton() && h.answered(&self.edits.itch)));
        match held {
            Some(h) if self.edits.launch_via.as_deref() != Some(Install::ITCH) => Some(h.why()),
            _ if self.itch_with_proton() => Some(ITCH_UPDATES),
            _ => None,
        }
    }

    /// The ways the player can switch to: not Proton while nobody knows the game's program, or with no build of it
    /// here (unless it is chosen already).
    pub fn launch_vias(&self) -> Vec<&str> {
        let works = match self.itch_game().and_then(|i| i.held) {
            Some(ItchHeld::NoProgram) => self.edits.itch.program.is_some(),
            Some(ItchHeld::NoProton) => self.edits.launch_via.as_deref() == Some(Install::PROTON),
            _ => true,
        };
        self.installs.iter().map(|i| i.via.as_str()).filter(|v| *v != Install::PROTON || works).collect()
    }

    /// A Windows game from itch that Lodestar starts itself, with Proton.
    pub fn itch_with_proton(&self) -> bool {
        self.install_used().is_some_and(|i| i.via == Install::PROTON)
    }

    /// An empty game (the starting point of Add Game → Manually…).
    pub fn blank(name: &str) -> Game {
        Game {
            id: 0,
            source: Source::Manual,
            source_id: String::new(),
            name: name.to_string(),
            user_name: None,
            sort_name: sort_key(name),
            installed: true,
            install_dir: None,
            launch: None,
            art: Art::default(),
            meta: Metadata::default(),
            playtime_secs: 0,
            last_played: None,
            play_count: 0,
            elsewhere: vec![],
            added: 0,
            modified: None,
            size_bytes: None,
            platform: None,
            favorite: false,
            hidden: false,
            tags: vec![],
            user_rating: None,
            launch_override: None,
            source_launch_options: None,
            controller_override: None,
            edits: UserEdits::default(),
            source_meta: Metadata::default(),
            emu: None,
            installs: vec![],
            missing: None,
            source_label: None,
            downloading: false,
        }
    }

    pub fn display_name(&self) -> &str {
        self.user_name.as_deref().unwrap_or(&self.name)
    }

    /// Apply `edits` over the source values (keeps the source values in `source_meta`).
    pub fn with_edits_applied(mut self) -> Game {
        self.source_meta = self.meta.clone();
        // The launcher the user picked, while it still has the game.
        let used = self.install_used().filter(|i| Some(*i) != self.installs.first()).cloned();
        let e = &self.edits;
        let m = &mut self.meta;
        fn over<T: Clone>(slot: &mut Option<T>, v: &Option<T>) {
            if v.is_some() {
                slot.clone_from(v);
            }
        }
        if e.description.is_some() {
            // The user's own text isn't Wikipedia's.
            m.wikipedia = None;
        }
        over(&mut m.description, &e.description);
        over(&mut m.developer, &e.developer);
        over(&mut m.publisher, &e.publisher);
        over(&mut m.release_year, &e.release_year);
        over(&mut m.release_date, &e.release_date);
        over(&mut m.series, &e.series);
        over(&mut m.critic_score, &e.critic_score);
        over(&mut m.community_score, &e.community_score);
        over(&mut m.ra_game_id, &e.ra_game_id.filter(|i| *i > 0));
        if let Some(f) = &e.features {
            m.features.clone_from(f);
        }
        if let Some(g) = &e.genres {
            m.genres.clone_from(g);
        }
        over(&mut self.platform, &e.platform);
        // A year / score the user cleared shows as empty too (like the text fields below).
        if m.release_year == Some(CLEARED_YEAR) {
            m.release_year = None;
        }
        for s in [&mut m.critic_score, &mut m.community_score] {
            if *s == Some(CLEARED_SCORE) {
                *s = None;
            }
        }
        // A field the user cleared (`Some("")`) shows as empty, whatever the source has.
        for slot in [
            &mut m.description,
            &mut m.developer,
            &mut m.publisher,
            &mut m.release_date,
            &mut m.series,
            &mut self.platform,
        ] {
            if slot.as_deref().is_some_and(|v| v.trim().is_empty()) {
                *slot = None;
            }
        }
        if let Some(i) = used {
            self.launch = Some(i.launch);
            self.install_dir = i.install_dir;
            if i.size_bytes.is_some() {
                self.size_bytes = i.size_bytes;
            }
        }
        if let Some(i) =
            self.installs.iter().find(|i| i.via == Install::PROTON && self.launch.as_ref() == Some(&i.launch))
        {
            self.launch = Some(e.itch.over(&i.launch));
        }
        if e.install_dir.is_some() {
            self.install_dir.clone_from(&e.install_dir);
        }
        if let Some(i) = e.installed {
            self.installed = i;
        }
        if e.install_size.is_some() {
            self.size_bytes = e.install_size;
        }
        if let Some(s) = e.sort_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            self.sort_name = sort_key(s);
        }
        self
    }

    /// The action the Play button runs, when the user defined one.
    pub fn play_action(&self) -> Option<&GameAction> {
        self.edits.actions.iter().find(|a| a.play)
    }

    /// When it was added. None: never, as with what only another PC has.
    pub fn added_here(&self) -> Option<i64> {
        Some(self.added).filter(|t| *t > 0)
    }

    /// Steam app id for store games (not shortcuts).
    pub fn steam_appid(&self) -> Option<u32> {
        if self.source != Source::Steam {
            return None;
        }
        self.source_id.parse().ok()
    }

    /// Links Lodestar knows by itself (Steam store, SteamDB, ProtonDB, PCGamingWiki for Steam games).
    pub fn auto_links(&self) -> Vec<GameLink> {
        // A store's own page and links (add-on games): first, they are the game's own.
        let mut v = crate::addons::metadata::store_links(self);
        let Some(id) = self.steam_appid() else { return v };
        let l = |n: &str, u: String| GameLink { name: n.into(), url: u };
        v.extend([
            l("Steam", format!("https://store.steampowered.com/app/{id}")),
            l("ProtonDB", format!("https://www.protondb.com/app/{id}")),
            l("PCGamingWiki", format!("https://pcgamingwiki.com/api/appid.php?appid={id}")),
            l("SteamDB", format!("https://steamdb.info/app/{id}/")),
        ]);
        v
    }

    /// All links to show: automatic (unless hidden) then the user's own.
    pub fn links(&self) -> Vec<GameLink> {
        let mut v = if self.edits.hide_auto_links { vec![] } else { self.auto_links() };
        v.extend(self.edits.links.iter().cloned());
        v
    }

    /// The user's score in stars (1..=5): the star rating, else the 0–100 score from Edit Game
    /// Details (1–20 → ★, 21–40 → ★★ … 81–100 → ★★★★★). None: not rated.
    pub fn user_stars(&self) -> Option<u8> {
        if let Some(r) = self.user_rating.filter(|&r| r > 0) {
            return Some(r.min(5));
        }
        self.edits.user_score.map(|s| s.min(100).div_ceil(20).max(1))
    }

    /// The user's completion status (None = not set).
    pub fn completion(&self) -> Option<CompletionStatus> {
        self.edits.completion
    }

    /// Controller support to show: the user's setting, else what the source says.
    pub fn controller(&self) -> Option<ControllerSupport> {
        self.controller_override.or(self.meta.controller)
    }
}

/// Compute a sort key: lowercase, strip leading "the "/"a "/"an ", strip non-alphanumerics at start.
pub fn sort_key(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    let stripped = ["the ", "a ", "an "].iter().find_map(|p| lower.strip_prefix(p)).unwrap_or(&lower);
    stripped.trim_start_matches(|c: char| !c.is_alphanumeric()).to_string()
}

/// Compare strings with digit runs as numbers ("GE-Proton10-9" < "GE-Proton10-26").
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn chunks(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = vec![];
        for c in s.chars() {
            let d = c.is_ascii_digit();
            match out.last_mut() {
                Some((ld, t)) if *ld == d => t.push(c),
                _ => out.push((d, c.to_string())),
            }
        }
        out
    }
    let (ca, cb) = (chunks(a), chunks(b));
    for (x, y) in ca.iter().zip(cb.iter()) {
        let o = match (x.0, y.0) {
            (true, true) => {
                let (xa, ya) = (x.1.trim_start_matches('0'), y.1.trim_start_matches('0'));
                xa.len().cmp(&ya.len()).then_with(|| xa.cmp(ya))
            }
            _ => x.1.cmp(&y.1),
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    ca.len().cmp(&cb.len())
}

/// Format seconds as "12h 30m" / "45m" / "Never played".
pub fn format_playtime(secs: u64) -> String {
    if secs == 0 {
        return "Never played".into();
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m")
    } else {
        "<1m".into()
    }
}

/// Unix seconds now.
pub fn now_unix() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// "Today", "Yesterday", "3 days ago", "12 Mar 2025" …
pub fn format_last_played(ts: Option<i64>) -> String {
    let Some(ts) = ts else { return "Never".into() };
    let now = now_unix();
    let days = (now - ts).max(0) / 86400;
    match days {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=13 => format!("{days} days ago"),
        14..=59 => format!("{} weeks ago", days / 7),
        _ => {
            let (y, m, d) = civil_from_days(ts.div_euclid(86400));
            const MONTHS: [&str; 12] =
                ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            format!("{d} {} {y}", MONTHS[(m - 1) as usize])
        }
    }
}

/// (year, month 1-12, day 1-31) -> days since 1970-01-01; the inverse of [`civil_from_days`].
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Days since 1970-01-01 -> (year, month 1-12, day 1-31). Howard Hinnant's algorithm.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_to_beat_reads_as_people_do() {
        let h = 3600;
        assert_eq!(format_time_to_beat(40 * 60), "40m");
        assert_eq!(format_time_to_beat(60), "5m");
        assert_eq!(format_time_to_beat(3500), "1h");
        assert_eq!(format_time_to_beat(3 * h + 20 * 60), "3h 30m");
        assert_eq!(format_time_to_beat(3 * h + 10 * 60), "3h");
        assert_eq!(format_time_to_beat(12 * h + 29 * 60), "12h");
        assert_eq!(format_time_to_beat(12 * h + 31 * 60), "13h");
    }

    #[test]
    fn time_to_beat_rows_list_the_known_times_in_order() {
        let t = TimeToBeat { main: Some(5), complete: Some(9), extra: None, source: None };
        assert_eq!(t.rows(), [("Main story", 5), ("Completionist", 9)]);
    }

    /// The three times are one source's, kept or filled as a whole, and a stored shape this
    /// build can't read drops only itself.
    #[test]
    fn time_to_beat_merges_whole_and_reads_leniently() {
        // Out of range times are dropped; nothing left is no time at all.
        let h = 3600u32;
        assert_eq!(TimeToBeat::checked(Some(0), None, Some(u64::MAX)), None);
        let t = TimeToBeat::checked(None, Some(u64::from(20 * h)), Some(u64::from(41 * h))).unwrap();
        assert_eq!((t.main, t.extra, t.complete), (None, Some(20 * h), Some(41 * h)));
        assert_eq!(t.typical(), Some(20 * h), "no main story: the next one known");
        let igdb = TimeToBeat { main: Some(7200), source: Some("IGDB".into()), ..Default::default() };
        let addon =
            TimeToBeat { main: Some(3600), extra: Some(9000), source: Some("HLTB".into()), ..Default::default() };
        let mut m = Metadata { time_to_beat: Some(addon.clone()), ..Default::default() };
        m.fill_from(&Metadata { time_to_beat: Some(igdb.clone()), ..Default::default() });
        assert_eq!(m.time_to_beat, Some(addon.clone()), "the first source keeps all three");
        let mut found = Metadata { time_to_beat: Some(igdb.clone()), ..Default::default() };
        found.keep_only_missing(&m);
        assert_eq!(found.time_to_beat, None);
        let back: Metadata = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
        let odd: Metadata =
            serde_json::from_str(r#"{"description":"kept","genres":[],"time_to_beat":{"main":"soon"}}"#).unwrap();
        assert_eq!((odd.description.as_deref(), odd.time_to_beat), (Some("kept"), None));
        let empty: Metadata = serde_json::from_str(r#"{"genres":[],"time_to_beat":{"source":"IGDB"}}"#).unwrap();
        assert_eq!(empty.time_to_beat, None);
        assert!(!serde_json::to_string(&Metadata::default()).unwrap().contains("time_to_beat"));
    }

    #[test]
    fn sort_keys() {
        assert_eq!(sort_key("The Witcher 3"), "witcher 3");
        assert_eq!(sort_key("  ELDEN RING"), "elden ring");
        assert_eq!(sort_key("\"Hello\" World"), "hello\" world");
        assert_eq!(sort_key("A Plague Tale"), "plague tale");
    }

    #[test]
    fn civil() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
        for day in [-800_000, -1, 0, 59, 60, 20_000, 20_804, 2_000_000] {
            let (y, m, d) = civil_from_days(day);
            assert_eq!(days_from_civil(y, m, d), day);
        }
    }

    #[test]
    fn a_cleared_field_stays_empty() {
        // Clearing Developer / Description in Edit must not bring the source's text back: a
        // cleared field is saved as Some("") and shows as empty.
        let mut g = Game::blank("X");
        g.meta.developer = Some("Source Dev".into());
        g.meta.description = Some("From the store".into());
        g.meta.genres = vec!["Action".into()];
        g.edits.developer = Some(String::new());
        g.edits.description = Some("  ".into());
        g.edits.genres = Some(vec![]);
        let g = g.with_edits_applied();
        assert_eq!(g.meta.developer, None);
        assert_eq!(g.meta.description, None);
        assert!(g.meta.genres.is_empty());
        // The source's values are still known (Reset to the source brings them back).
        assert_eq!(g.source_meta.developer.as_deref(), Some("Source Dev"));
    }

    #[test]
    fn source_keys_roundtrip() {
        for s in Source::ALL {
            assert_eq!(Source::from_key(s.key()), Some(s));
        }
    }

    #[test]
    fn a_video_is_stored_with_the_art_and_older_text_still_reads() {
        // A library without videos is written exactly as before.
        let pics = Art { cover: Some("/c.png".into()), ..Default::default() };
        assert!(!serde_json::to_string(&pics).unwrap().contains("video"));
        let with = Art { video: Some("/v.mp4".into()), ..pics.clone() };
        let json = serde_json::to_string(&with).unwrap();
        assert_eq!(serde_json::from_str::<Art>(&json).unwrap(), with);
        // An older Lodestar's Art (no video field) still reads the text.
        #[derive(Deserialize)]
        struct Older {
            cover: Option<PathBuf>,
        }
        assert_eq!(serde_json::from_str::<Older>(&json).unwrap().cover, Some("/c.png".into()));
        // The user's video wins over another one, and fills an empty slot.
        let mut user = Art::default();
        user.fill_from(&with);
        assert_eq!(user.video, with.video);
        assert!(!Art { video: Some("/v.mp4".into()), ..Default::default() }.is_empty());
    }

    #[test]
    fn a_games_theme_video_answer_in_edits_json() {
        assert!(!serde_json::to_string(&UserEdits::default()).unwrap().contains("theme_video"));
        let e = UserEdits { theme_video: Some(ThemeVideo::Pictures), ..Default::default() };
        let json = serde_json::to_string(&e).unwrap();
        assert!(json.contains(r#""theme_video":"pictures""#), "{json}");
        assert_eq!(serde_json::from_str::<UserEdits>(&json).unwrap(), e);
        assert!(!e.is_empty());
        // A value Lodestar doesn't know follows the theme; the other edits survive.
        let e: UserEdits = serde_json::from_str(r#"{"notes":"hi","theme_video":"trailer"}"#).unwrap();
        assert_eq!((e.theme_video, e.notes.as_str()), (None, "hi"));
    }

    #[test]
    fn background_placement_in_edits_json() {
        // Not written while automatic (old rows stay the same).
        assert!(!serde_json::to_string(&UserEdits::default()).unwrap().contains("background"));
        let e = UserEdits {
            background_placement: Some(BackgroundPlacement { x: 0.25, y: 0.75, zoom: 2.0 }),
            ..Default::default()
        };
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<UserEdits>(&json).unwrap(), e);
        assert!(!e.is_empty());
        // A broken value drops only itself, the other edits survive.
        let e: UserEdits = serde_json::from_str(
            r#"{"notes":"hi","background_placement":"top","logo_placement":{"cx":0.5,"cy":0.5,"h":0.3}}"#,
        )
        .unwrap();
        assert_eq!(e.background_placement, None);
        assert_eq!(e.notes, "hi");
        assert!(e.logo_placement.is_some());
    }
}
