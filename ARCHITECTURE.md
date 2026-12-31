# Lodestar architecture

A map of the code for developers. It covers how the program is put together. **THEMES.md** explains the theme
format, and **CHANGELOG.md** describes what users see.

Lodestar is one Rust binary using egui/eframe with the glow (OpenGL) backend. Its only system library
dependencies are libc, libudev and libcap. Videos and sounds are handled by other programs running as separate
processes (`ffmpeg`, `pw-cat` / `pacat` / `aplay`), never by linked libraries. Nothing else is required at run
time.

## The big picture

```
                 ┌──────────────────────── UI thread (eframe) ─────────────────────────┐
  gamepad ──▶ input (pad thread) ──▶ Nav events ──▶ app::App::update (one frame)
  keyboard ─────────────────────────────────────▶        │
                                                          ├─ ui::desktop    (Playnite-style window)
                                                          └─ ui::controller (fullscreen, themed)
                                                                 │ reads AppState, calls its methods
                 └────────────────────────────────────────────────────────────────────┘
                                         │ channels (crossbeam), request_repaint()
        ┌──────────────┬─────────────────┼────────────────┬──────────────┬─────────────────┐
     scan::run_all   launch (spawn +   images (decode   art / metadata   theme jobs      media
     (one thread     track threads)    workers + disk   workers (HTTP,   (convert /      (ffmpeg,
     per source)                       thumbnails)      throttled)       import)         audio player)
        │                                                     │
        └────────────────────▶ db (SQLite library.db) ◀───────┘
```

* **One UI thread.** It draws a frame only when something changed: input, a finished background job (every
  worker calls `ctx.request_repaint()` when it posts a result), or a running animation. An idle window draws
  nothing (checked with `LODESTAR_IDLE_PROBE`).
* **Never block the UI thread.** Disk walks, HTTP, process spawning, image decoding and theme imports all run
  on named background threads (`thread::Builder::new().name(…)`). They report back over `crossbeam_channel`,
  and `AppState` polls those channels once per frame.
* **`AppState` (app.rs) is the only way to change anything.** The UIs read `st.library`, `st.config` and
  `st.images` and act only through `AppState` methods, which keep the database, the in-memory library and
  `config.toml` in step. The contract is written at the top of app.rs.

## Source map

The code is organised by area. Larger areas are modules made of several files. For a file split from a parent,
the module path is the parent's name followed by the part (for example `launch::track`).

| Area | Modules | What it does |
|---|---|---|
| Entry point | `main`, `cli` | `main` starts the GUI; `cli` handles every command-line option (`--help`, `--scan`, theme import, headless test runs) |
| App core | `app`, `*_app` | `AppState`, the frame loop, polling background work; `edit_app`, `art_app`, `romm_app` … are the `AppState` methods for one area each |
| Data model | `model`, `library`, `library_collections`, `db`, `search`, `names`, `history` | `Game`, `GameId`, `Source`, metadata; the in-memory library with its collections and filtered views; the SQLite store; the play history (one record per play session, its start, awake length and how it ended: kept when the launch monitor reports the game's end, `AppState::record_session`, and moved with a row that folds into another); fuzzy search; the order of names (accents folded, numbers by value) |
| Configuration | `config`, `config_menu_button` | `~/.config/lodestar/config.toml` (serde, lenient: an invalid value drops only itself; private to the user) and the standard paths (`Paths`, `LODESTAR_HOME`) |
| Keys and passwords | `secrets::*`, `secrets_app` | API keys, tokens and passwords, never in config.toml: the desktop's keyring through the Secret Service API (`secrets::service`, zbus), else a private `secrets.toml` (`secrets::file`); one thread (`secrets::worker`) does every call, moves keys out of older config files and keeps the store in step with the settings; a config.toml that can't be read as settings gives no key, and isn't copied when it mentions one (`secrets::mentions`; an older Lodestar's copy of one that does is removed at start); a keyring that isn't on the bus at start, or turns Lodestar away while it starts, is waited for up to a minute (one that doesn't answer at all is set aside for the run) (`service::watch`, `NameOwnerChanged`) and read when it comes up; keys `Config::keys_in_keyring` names that the keyring doesn't give back are never taken for deleted: Settings names the keyring (`Config::wallet_program`) and says what Lodestar saw (`secrets::Missing`), with "Try the keyring again", "Dismiss" (stops asking, `Config::keys_dismissed`; the names stay recorded) and "Keep keys in Lodestar's own file" (`Config::private_file_only`, and a `secrets.chosen` file next to the keys file that a config.toml read as defaults can't undo; `Place::OwnFile`); in memory the values stay in `Config`'s fields |
| Finding games | `scan::*`, `steam_names*` | One scanner per library (Steam, Heroic with Epic's own launcher, Lutris, Bottles, Faugus, itch, Minecraft, Moonlight, Wine-prefix stores, desktop entries, ROM folders, RomM, add-ons); `steam_names` looks up, in the background, the names of Steam games Steam's files don't name and the owned-games list (user's Web API key), which the Steam scanner reads from the cache; `steam_owned` marks not-installed Steam games played here that left the account's library (an ended subscription), whose Install opens Steam |
| Emulation | `emulation::*`, `scan::emulation*` | Consoles, built-in emulator definitions, detecting emulators, BIOS / firmware, several ROMs per game, the ROM hash database |
| Launching | `launch::*`, `client_launch`, `game_options*` | Resolving a game into a command, spawning it (each game, store client and opened program in a systemd user scope of its own and without Lodestar's own environment variables, the AppImage's included, `launch::scope`), tracking the session through `/proc`, pausing it (Pause game: SIGSTOP / SIGCONT to what Stop signals, play time left out, a watchdog shell continuing it if Lodestar dies, `launch::pause`), keeping store clients out of sight (`launch::hygiene`), Steam's known harmless windows from the moment they open while its logs say what it does (`launch::steam::quiet`, a script in KWin or the X11 window list; the rules in `launch::steam::windows`), Epic's own launcher started bare and hidden before its game's link is sent (`launch::epic`, the `--epic-launch` helper), Heroic started without its window, which opens when the game doesn't come (`launch::heroic`), waiting for a launcher that is still closing and asking Steam once more when it went away (`launch::steam::closing`, `launch::track`), itch's Windows games with Proton (`launch::itch`; the question before the first such start and the way back after an error: `itch_app::ask`), scripts; game options turn switches into environment variables and wrappers |
| The stores' own apps | `stores`, `stores_app`, `store_app` | One list of the store apps on this computer (Steam, Heroic, Epic, itch; Battle.net, EA, Ubisoft … in their Windows folders) and what opens each: Windows ones through the `--client-launch open` helper, which brings up the one that runs and never leaves it Lodestar's to close (`stores`, `--store-apps` prints it). Games installed or removed there are noticed by the kernel's notices about the registry and Battle.net's list, then one local scan (`stores::watch`); a game that still loads waits outside the library (`stores::hold_loading`). The windows' list and opening one (`stores_app`): ☰ → Store apps, the top bar's menu of them (off the bar until put there), a source's right-click menu, a search that finds nothing and Settings → Libraries (`ui::desktop::store_apps`), Menu → Store apps in controller mode (`ui::controller::store_apps`). Install / Uninstall / Store page of a game: `store_app` |
| Artwork and metadata | `art*`, `metadata*`, `igdb`, `images*` | Artwork sources and the artwork engine, online metadata (Steam, IGDB, SteamGridDB, Wikipedia, ProtonDB; the metadata source list and exact-title matching in `metadata::sources` / `metadata::worker`), the opt-in rich store descriptions (`metadata::rich`: store HTML to a small escaped Markdown subset with a per-store https host allow-list; their pictures and clips in a size-capped cache, `metadata::rich::media`; drawn by `ui::desktop::rich`), and the image cache (decode workers, disk thumbnails, GPU texture LRU). An SVG from outside (covers, logos, themes, picked files, add-ons' own icons) is drawn, and checked before it is kept, by `lodestar --draw-svg`, a process of its own with memory and time limits (`images::child` on `limited`), because a few hundred bytes of SVG can exhaust the memory or the stack; only the pictures Lodestar writes itself (console art, add-ons' cards, and the consoles' outlines in `<cache>/platform-icons`; `console_art::is_own_file`) are drawn in the app. A game's own video (`Art.video`, user-set only) is brought in by `art::video` (type sniffed, hard link into `art/user/<id>/` when on the same drive, else a copy), matched to games by file name in `art::video_match`, imported on a background thread by `video_app`, and added from Edit Game Details → Media → Video (`ui::desktop::artwork::video_tab`) or the Add videos screen (`ui::desktop::add_videos`); themes play it with `video:{art.video}`. libretro's name lists come from GitHub's API (60 requests an hour per address); once that limit is reached, `art::worker::more` looks for the ROM's exact No-Intro / Redump names on the image host instead, and a game none of them fits is asked again later (`Fail::Later`) |
| First start | `welcome_app`, `ui::desktop::welcome_ui`, `ui::controller::welcome` | The one-time welcome step of a fresh install (no config file, no library): recommends a SteamGridDB key, checks it, and holds the first online lookups until it is answered; the desktop dialog and the controller card draw it |
| Achievements | `achievements::*`, `ui::achievements` | `Hub`: game pages' answers (one worker; Steam from the client's files, RetroAchievements' Web API) and the library's counts (`summary`: a niced background pass over the whole library, page answers, `summary.json`); the UI reads `Hub::counts()` |
| Achievements | `achievements::*` | Steam achievements from the Steam client's files, RetroAchievements from its public Web API (the user's username + Web API key), a worker (`Hub`) with per-game answers and library counts; emulators' RetroAchievements sign-in is only read, never written |
| Gamer card | `achievements::card`, `ui::gamer_card`, `ui::desktop::{card_page,card_choices}`, `ui::controller::{card,card_choice}` | Level and per-game tiers from earned achievements weighted by rarity (`card`: scoring, one `Record` per game, `card.json`); records come from game-page answers and a niced pass (`card::collect`) that starts only once the card was first opened, reading Steam's and the emulators' own files and fetching missing rarity slowly (cached a month); styles are SVG art rasterised with resvg (`assets/gamer-card/`) under a painted layout (`gamer_card::paint`); the level emblem, tier badges, rarity marks and controller chip come from the icon set the player picks (`gamer_card::icons`, `CardConfig::icons`): stars and gems drawn as meshes, a built-in SVG set in `assets/gamer-card/icons/` coloured per tier or level, or the player's own folder of pictures under `<data>/gamer-card-icons/` loaded through the image cache, any missing picture falling back to the star or gem; the choosers' small pictures of the built-in sets and looks are drawn on a thread of their own (`gamer_card::previews`); the desktop top bar can show the level (`CardConfig::bar_chip`, off by default) |
| Themes | `theme::model`, `theme::render::*`, `theme::layout` | The Lodestar theme format (`theme.toml`: elements, looks, text styles and the value types keys share, such as sides, corners and picture chains, in `model::{element, look, text, value}`; older files rewritten by `model::upgrade` as they load; the ranges values are held to, `model::limits`; what loading tells the author, `model::notes`; which keys a based table set itself, `model::based`), where a key that names a `[palette]` entry gets its value (`theme::fill`, which also answers `ThemeFile::references`), a theme's folder and the index of the files it may use (`theme::paths`), the renderer that draws a theme's views with data bindings (conditions and bindings compiled once, when a view is prepared, `theme::render::expr`; values looked up by namespace, one file per namespace, `theme::render::bind`; for desktop parts, box layout, point lengths, paint order and slots, `theme::render::{boxes, points, plan}`), the game's background a theme names once (`[backdrop]`, `model::backdrop`), put in place of `{game.backdrop}` for each game with the player's choice for the theme and the game's own answer over it (`theme::render::backdrop`; the choice is kept per theme identity in `config::controller`, its words in `ui::game_background`, its rows in `ui::desktop::settings::your_choices` and the controller's Visuals tab), a picture's video with its wait, fade-in and play count (`theme::render::video`, each element keeping its own clock), and the box layout engine (WPF's measure / arrange rules) |
| Theme creator | `ui::desktop::theme_creator::*`, `theme::model::{write, schemes}` | The visual theme editor (own window): start / templates, live preview with drag and resize, inspector, theme pages, undo, autosave, .zip export / import; the tidy `theme.toml` writer and colour schemes |
| Console artwork | `theme::console_art`, `tools/gen-console-art.py` | Lodestar's own picture set for every console, store and built-in collection (card, wide background, wordmark, device): SVGs drawn by the generator into `assets/consoles/`, embedded compressed, written once to the cache, reached by themes through `{collection.art.*}` / `{game.consoleart.*}` |
| Theme import | `theme::playnite::*`, `theme::catalog::*` | Playnite theme importer (XAML → resource tree → look → layout / view compiler), Playnite's community theme list (browse, install, updates) |
| Media | `media::*` | Theme videos (one `ffmpeg` process per video), navigation sounds and music (a pure-Rust mixer feeding one player process), the selected game's video sound (opt-in: the same `ffmpeg` writes it on a second pipe, `media::video::sound` hands it to the mixer in step with the pictures; controller mode decides when it is heard, `ui::controller::video_sound`), Lodestar's own music folder (`media::music`: songs copied in by Add music, `ui::desktop::add_music`, and what Automatic plays with each controller theme, and songs chosen per game, category or everywhere; the app side in `music_app`, where controller mode is for them in `ui::controller::music_place`), install hints for missing programs |
| Input | `input`, `input::pad`, `input::gate`, `input::style` | Gamepad → `Nav` events, the menu-button combination, the focus gate (see "Controller safety rule") and desktop mode's stricter rule, button glyph style, F11 between desktop and controller mode (`input::take_mode_key`, `app::window::mode_key`) |
| Desktop UI | `ui::desktop::*` | Top bar, explorer sidebar, grid / list / details views, dialogs, Settings, Add-ons, editors; `ui::desktop::pad` turns controller presses into the keys, menu keys and focus moves the library, menus and dialogs already answer |
| Controller UI | `ui::controller::*` | Collections → Games → Details through the theme renderer, side menus, on-screen keyboard, the in-game menu |
| App icon | `icon` (`custom`, `child`, `menu`, `kde`, `wayland`), `app_icon_app`, `ui::desktop::settings::app_icon` | The built-in icons (`icon::BUILTINS`: a line and its SVGs in `assets/app-icons/` add one) or the player's own picture, kept as a square PNG in the data folder (`custom`: an SVG is drawn only from what it holds itself; `child`: the picture is read by `lodestar --read-app-icon`, a process with memory and time limits, as a small file can crash or fill any reader); used for the window and tray at once (on Wayland, where winit has no window icons, `wayland` hands the main window's to a desktop with xdg_toplevel_icon_v1, as KDE Plasma, over winit's own connection; the separate windows, which eframe doesn't give out, and other desktops show the app menu entry's), and for the app menu's `lodestar` icon in the user's icon theme only when every file there is Lodestar's own (`menu`: drawn like one of its icons, or in the list of hashes it keeps of what it wrote; `kde`: Plasma is told on the session bus, no other desktop is; when it doesn't show the icon in use at a start, as after an update or a change that was cut off, `app_icon_app::update_menu_icon` puts that right before the window opens; `icon::RETIRED` keeps icons no longer offered for that) |
| Desktop integration | `tray`, `tray_app`, `winctl`, `launch::winhide*`, `instance`, `main_window`, `autostart`, `autostart_app`, `app_menu`, `app_menu_app` | Tray icon (StatusNotifierItem over D-Bus), hiding windows, one instance per library, remembering the window's size and position, starting at login (an XDG autostart entry), an AppImage's entry in the app menu (`app_menu`: written and removed only by the player's click, marked `X-Lodestar-AppImage`, never added when another entry has Lodestar; its icons are `icon::menu`'s; a start points it at an AppImage that was moved) |
| Screens | `screens::*`, `screens_app`, `ui::screen_windows`, `ui::desktop::settings::display` | KDE Plasma 6 only (greyed out elsewhere), all optional: the connected screens named and numbered as KDE's Display Configuration does (EDID, KWin's output config, winit's monitors), the screen desktop mode, controller mode and games open on (the Screen game option; a long-lived KWin session script sends the game's windows, loaded and replaced on a thread of its own; it asks Lodestar over D-Bus whether a new process is the game's, `screens::feed`, so it stays loaded for the whole game), black covers on the other screens, all of them or only the ones ticked (`ScreensConfig::blackout_covers`, kept by screen identity; `screens::covers` decides every pass; the session script, loaded whenever covers may come, keeps them out of the taskbar and Alt+Tab, hands the focus back when KWin gives it to one, uncovers any screen with a game window, and hides them when another program is in front or Lodestar stops renaming them every second), Identify screens |
| Updates | `update`, `update_app`, `ui::desktop::update_ui`, `ui::controller::update` | Lodestar's own updates: a daily check of GitHub's latest release (background thread, off in screenshot runs), and for the AppImage the checked download (size, SHA-256, AppImage magic, only this repository's release files) that replaces the file, the version it replaced kept beside it as `<name>.<version>.old` until the next update (Settings → General can go back to it: one rename), and the restart (`exec` of the new AppImage) |
| Save backups | `saves::*`, `saves_app` | Off until switched on. Where a game keeps its saves (`saves::find`: Ludusavi's save-location list, `saves::manifest`, fetched at most weekly with an ETag into a compact cache; its paths filled in inside the game's Wine / Proton prefix or at home; the player's own folders), the walk that never follows a link (`saves::walk`), one zip per backup with an index of every file's SHA-256, written as `.part`, read back, then renamed (`saves::archive`), the backup folder's layout and limits (`saves::store`), when saves are backed up and how long backups are kept, for all games or one (`saves::rules`; `saves_app::schedule` counts plays, runs the daily and weekly ones, and every few minutes asks which saves changed: `saves::changes`, by sizes and times only, kept in `save-backups/seen.json`; a backup due after a play while the backup folder was away, `saves::away`, is kept in `save-backups/schedule.json` and caught up on when it is back), where the folders of a backup are now (`saves::aim`: from their portable names and the game's current prefix, install folder and home, or why it can't be told), and restoring (`saves::restore`: everything checked first, an undo backup, files staged and read back, a journal, each file swapped in by rename without replacing, rollback on any failure, and recovery at start after a crash); emulated games' saves (`saves::emu`: what each emulator saves and where is a file of its own, listed in `emu::saver`: RetroArch's settings and override files read as it reads them, `emu::retroarch`, each core's folder name and save endings, `emu::cores`, and `emu::guard`, the last check that keeps ROMs, BIOS files and keys out of every backup and restore; memory cards that many games save on are items of their own, backed up whole: `emu::card`, PCSX2's found by `emu::pcsx2` and their lists of saves read by `emu::ps2card`, or by `emu::foldercard` for a card that is a folder, `saves_app::cards` the `AppState` side; restored whole, or one game alone: `worker::one_game` has the card's emulator (`emu::card::alone`) make a new card in memory of the one here and the backup's (`put` in `ps2card`, `ps1card` for DuckStation's and `gccard` for Dolphin's), its `proof`, which shares no code with that, check every other game's bytes, and `saves::restore` swap it in; `worker::one_game::folder` does the same for a card that is a folder, whose other files it never writes); one thread (`saves::worker`) does all of it in turn; `saves_app` is the `AppState` side and the after-play call from `game_exited`. The Save backups page (`ui/desktop/backups.rs`, controller `ui/controller/backups.rs`) lists every game's backups, what each holds (`saves::contents`, from the zip's index only, nothing unpacked) and restores the latest of several games one after the other (`saves_app::Batch`). One backup is removed only when the player says so: `saves_app::remove` has the one question every list asks and what it says of the backup, `worker::remove` checks that the file is still the one that was listed and that no interrupted restore needs it. When the backup folder is changed, `saves_app::moving` asks whether the earlier backups go there too and `worker::moving` moves them: all are copied and read back first, then the old ones go, each only while its copy is there; a note in `save-backups/moving-backups.json` lets it go on after a crash and holds the limits back until then. Learning where a game saves (`saves::learn`, `saves_app::learn`; off, nothing switches it on yet): for a game whose saves aren't found, which files changed while it was played (`learn::look`: names, sizes and dates only, no file opened, no link followed) go to one function of rules (`learn::learn`), which gives folders, each clear, waiting for a second play or unsure. Kept in `save-backups/learned.json`: folders, never files' names. A Lutris number that went to another game: `saves::number` tells what is under it apart by the launcher's name in each backup, `store::Split` files a game's own backups under its own id wherever they are, and `saves_app::numbers` asks the player about the rest. |
| Sharing between PCs | `sharing::*`, `sharing_app`, `db::sharing` | Off until switched on; nothing listens or is sent before that. This Lodestar's own key (`sharing::identity`; its private half is kept by `secrets`, its public half in the library database, so a locked keyring pauses sharing and never makes a new key), the encrypted connection between two PCs that know each other's keys (`sharing::link`: TLS 1.3 with raw public keys; `sharing::wire`: the size-limited messages on it), pairing with a six-digit code (`sharing::pair`: SPAKE2, bound to the connection; three tries, three minutes), which network the PC is on (`sharing::home`: NetworkManager, else the kernel's tables; IPv4 home addresses only), finding the other PCs there (`sharing::find`: mDNS), the words for a firewall (`sharing::firewall`, read only) and what runs while it is on (`sharing::service`: one keeper thread, a thread per connection in `service::links`, the pairing window in `service::pairing`, games and saves asked for and sent in `service::saves`). Which game of the other PC is which here: `sharing::games`. Saves are packed, checked, compared and put in their place by the save backups' own thread (`saves::worker::pcs`, `saves::received`; who is newer: `saves::received::note`); `sharing_app::saves` leads one game after the other through it and asks the player. "Sync with …" (`sharing_app::saves::card`, `ui::desktop::sync_ui`) is the same up to the comparing, then shows who is ahead and changes nothing by itself. Without a click, for PCs with that switched on: `sharing_app::by_itself` tells the other PC after a play and acts on what it tells, `sharing_app::before_play` holds a start while the other PCs are asked for newer saves (its question is in `ui/desktop/before_play_ui.rs` and `ui/controller/before_play.rs`). Games are copied by `sharing::copy` (`give`: which files of a game may leave a PC; for a PC game `folder`: which folder it is, `pc`: what of it stays, `logins`: what may hold a login; `list`: what is taken from another one; `take`: into a hidden folder and then in their place; `journal`: the notes that let a cut-off copy go on; `run`: from start to end), over `service::games`. `sharing_app::games` gives them, to PCs the player allowed (`sharing_pcs.gives`, for PC games `gives_pc` too: `sharing_app::games::pc`); `sharing_app::copies` gets them, one at a time and never while a game runs (`copies::pc`: how a PC game is started here, and its way into the library); `sharing_app::games_page` says what can be done with each game of the other PC, for `ui/desktop/shared_games.rs` and `ui/controller/shared_games.rs`. The games that only another PC has are entries of the library (`Source::Paired`): `sharing_app::games::ahead` finds out at rest which of this PC's games can be copied, so that only those are offered; `sharing_app::in_library` asks the other PCs for their lists (kept by `sharing::lists`), `sharing::entries` says which of their games are here already, and `db::paired` lists the rest after each scan, sets aside what the player gave an entry whose PC goes, and hands it to the game once that is here; `in_library::ask` is the button and the question before a copy (`ui/desktop/copy_ask.rs`), `in_library::arrived` what follows it. Favourites, collections and the like are the same on both PCs where both have that on (`sharing_pcs.in_step`): `sharing::values` says which of two values stays, `db::steps` keeps when each was changed (found by comparing the library with what is known, not told at each change), takes in what another PC has (`steps::take`) and undoes what came first (`steps::undo`), `sharing::in_step` makes the list a PC tells and finds the games of one it hears, `sharing_app::in_step` asks once a minute and leads it. The play time of the other PCs is kept apart (`db::played`, `Game::elsewhere`): `Game::total_secs` and the like are what is shown and sorted by, `playtime_secs` stays what this PC counted. `sharing_app` is the `AppState` side and has the words both modes show; the pages are `ui/desktop/settings/sharing.rs` and `ui/controller/sharing.rs`, the buttons on a game's page `ui/desktop/shared_saves.rs`. Tests and screenshot runs stay on loopback (`home::loopback_only`; `LODESTAR_SHARING_NET=1` in a test home lifts that, only for a network namespace of its own). |
| Other sources | `cloud*`, `romm*`, `addons::*` | Cloud gaming entries, the user's RomM server, external add-ons (one process per call, JSON on stdin / stdout, never loaded in-process) |

Tests sit next to the code: either `#[cfg(test)] mod tests` at the end of a file, or a sibling `*_tests.rs`
file for large suites. Test fixtures live in `tests/fixtures/`.

## Key flows

**Start-up.** `main` (with `cli`) reads the options and the config, then opens `library.db`. It shows the library from the
database immediately, then runs `scan::run_all` in the background. Each scanner returns `ScannedGame`s. `db`
merges them with what the user edited (a user edit always wins over the scanner), and `AppState` swaps in the
new `Library`. Scanner rules are written at the top of `scan/mod.rs`: never panic, never go online, and return
`Err` only when a launcher's data exists but can't be read, so the previous state of that source is kept.

**Launching a game.** `launch::resolve(&Game)` is pure: it applies the user's launch options to the source's
command and returns what would run, which is also what the editor previews. `Launcher::launch` spawns the
command on its own thread and returns at once. `launch::track` follows the game's processes through `/proc`, and
`launch::hygiene` minimises or closes the store client that started it. Events reach the UI through
`Launcher::poll`.

**Drawing a controller theme.** A `Theme` is plain data (`theme::model`): three views, each a list of
positioned elements whose strings carry bindings such as `{game.name}` and `{art.cover}`. `theme::render`
compiles the bindings and conditions once, when a view is prepared, resolves them for the current selection
and draws the elements. Images go through `images` and are loaded in advance for neighbouring items
(`render::prefetch`). The Playnite importer never draws anything: it translates Playnite XAML into this same
format, so all themes share one renderer.

**Importing a Playnite theme.** The importer works in stages:

* `source` opens the theme folder or `.pthm` package.
* `xaml` and `tree` lay its files over Playnite's own default theme.
* `extract` produces a `PlayniteLook` (colours, fonts, brushes).
* For fullscreen themes, `compile` translates the Main and GameDetails views, measuring them with `theme::layout`
  (WPF measure / arrange) on Playnite's 1920 × 1080 screen. If that isn't possible, `fill` lays the look onto a Lodestar layout.
* `report` explains in plain words what came across.

The import runs on the `theme-job` thread.

## Controller safety rule

While a game runs and no Lodestar window is focused, only the menu button gets through, and only to open the
menu. When a Lodestar window is focused, only the in-game menu's own buttons get through. A hidden or minimised
window never counts as focused, and an unknown focus state fails safe. Desktop mode is stricter: the controller
moves around the library only while a Lodestar window is reported focused, nothing is running, launching or just
ended, and a look for running games taken since the last game ended saw nothing (`gate::desktop_pad`, applied
after the safety rule's filter; background input doesn't apply). The rule lives in `input/gate.rs`, the
combination detection in `input/pad.rs`. Both have regression tests that must keep passing. Change them only
together with those tests.

## Conventions

* **Errors.** `anyhow::Result` at the edges (I/O, processes, network) with `.context(…)` saying what was being
  done. Typed enums where a caller branches on the kind of failure. Every user-visible failure becomes plain
  words in the UI, never a panic. Expected absences, such as a launcher that isn't installed, are `Ok(empty)`,
  not errors.
* **Threads.** Named threads, channels back to the UI thread, `request_repaint()` after posting. Shared state
  uses `parking_lot` locks held briefly. Never hold a lock across I/O on the UI thread.
* **Files.** Files Lodestar keeps (config, caches, shortcuts) are written with `fsutil::write_atomic` (temporary
  file, fsync, rename); the library itself is SQLite in WAL mode.
  Removing a theme or add-on checks that the path is inside Lodestar's own folder first.
* **Database migrations stay additive.** A new schema version adds columns; it never drops, renames or retypes
  one, and adds no `NOT NULL` column without a default. New tables and triggers are fine (`Db::init` creates them
  `IF NOT EXISTS`). Going back to an earlier Lodestar after an update has to keep reading the library.
* **No new system libraries.** `ldd target/release/lodestar` must list only libudev, libgcc_s, libm, libc,
  libcap and the loader. Pure-Rust crates are fine. After a dependency change, run
  `python3 -I tools/gen-third-party-notices.py`.
* **Wording.** UI text is plain English for players, with no jargon, and offers a way forward wherever something
  is missing.

## Building and testing

```bash
cargo build --release
cargo test --release            # unit and integration tests, about 10 s
cargo clippy --release --all-targets   # kept at zero warnings
```

The GUI can be checked headless without opening anything on the desktop:

```bash
LODESTAR_HOME=/tmp/test-home ./target/release/lodestar --no-scan --screenshot /tmp/shot.png
```

The binary re-executes itself under `xvfb-run`, so no window appears on screen. Useful extras:

* `--controller --inject right*3,accept` drives controller mode.
* `LODESTAR_DESKTOP_OPEN=settings` opens a dialog first, and `LODESTAR_DESKTOP_KEYS=click:x:y,text:abc` sends
  pointer and keyboard events. In desktop mode it also sends controller presses (`pad:down*3,pad:a`) through
  the pad's rule, in a made-up situation (`game:up`, `focus:off`, `seen:on`, `wait:1500`).
* `LODESTAR_FRAME_STATS=1`, `LODESTAR_LATENCY_PROBE=1` and `LODESTAR_IDLE_PROBE=5` measure performance.
* `LODESTAR_DUMP_VIEW=/tmp/view.txt` also writes the shown games as text (order, the sort's values, filters,
  selection, first visible row), for order checks without reading the picture.

`lodestar --help` lists the rest. `LODESTAR_HOME` keeps the config, library and caches in one folder, so a test
never touches a real setup.

Packaging: `./install.sh` installs into `~/.local`, and `./packaging/make-appimage.sh` builds an AppImage with
update information (`gh-releases-zsync`) and its `.zsync`. Both install the AppStream metadata
(`packaging/io.github.Dormant_Hero.Lodestar.metainfo.xml`).
