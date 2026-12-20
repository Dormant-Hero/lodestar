# Writing a Lodestar add-on

An add-on is a folder with an `addon.toml` and a program in any language. Lodestar never loads
add-on code into itself: it runs the program once per request, sends a JSON request on stdin and
reads one JSON reply from stdout. A broken or slow add-on can't crash or hang Lodestar. It is
killed when its time runs out.

The add-ons here are complete examples in plain POSIX `sh` with no dependencies:

- `example-library/`: a **library** add-on written for contract 1. It lists two demo games that
  only wait two seconds.
- `example-metadata/`: a **metadata** add-on written for contract 1. It answers `search` and
  `fetch` with fixed details.
- `example-full/`: a library and metadata add-on written for **contract 2**. Its games appear as
  their own library, "Demo Store", with its own icon, tags, links and an age rating. It answers
  `fetch` for its own games, claims a game Lutris may have installed (`same_as`) and adds two
  menu items (`actions`).

## Installing

In Lodestar, open Add-ons, choose **Install from folder…** (or a `.zip` of the folder), then
switch the add-on on. Lodestar copies the folder into `~/.local/share/lodestar/addons/<id>/`,
writes an `install.toml` next to the manifest saying where and when it was installed, and never
runs anything while installing. Library add-ons are asked for their games on the next library
scan.

`install.toml` is Lodestar's own file: don't ship one in your add-on (it is replaced).

Installing a `.zip` needs the `unzip` program. Without it, unpack the zip and choose the folder.
Files with the setuid or setgid bit are refused.

## Contracts

The **contract** is the version of the rules between Lodestar and the add-on. A manifest says
which contract it was written against; Lodestar compares and runs the add-on by that contract's
rules, or says why it can't.

- `contract = 1`, or no `contract` line at all: the shape described before Lodestar 0.18.10.
  **Contract 1 add-ons keep working unchanged.** Nothing in this guide takes anything away from
  them.
- `contract = 2`: everything below. New fields are optional, so a contract 2 add-on is a contract
  1 add-on with a few more lines.
- A higher number than this Lodestar speaks: the add-on is installed and shown on its card with
  "Needs a newer Lodestar", but it can't be switched on and is never run.

Lodestar tells the add-on which contract it is being run under in `LODESTAR_CONTRACT`. A Lodestar
older than 0.18.10 doesn't set it and treats every add-on as contract 1, so treat a missing
`LODESTAR_CONTRACT` as `1` and still answer sensibly: your games then show under the plain
"Add-on" label with Install and Uninstall buttons, and the contract 2 manifest fields are ignored.

## `addon.toml`

```toml
contract = 2               # the contract this add-on is written for; 1 when left out
id = "you.my-addon"        # a-z 0-9 - _ . (max 64). Also the folder name once installed.
name = "My Add-on"         # the add-on's own name (its card in Add-ons)
author = "You"
version = "1.0.0"
description = "One sentence for the add-ons list."
homepage = "https://…"     # optional: a link on the card
licence = "MIT"            # optional, text only
exec = "main.sh"           # relative to the add-on folder; must be executable (chmod +x)
timeout_secs = 30          # per request; 30 if left out, at most 600
capabilities = ["library"] # what it does: library, metadata, install (see below)
permissions = ["network"]  # what it needs, shown before the add-on is switched on
icon = "icon.svg"          # optional: a PNG or SVG inside the folder, at most 512 KB

[library]                  # optional, read with the library capability
label = "My Store"         # the source label of its games; the add-on's name when left out
fill_missing_by_name = true  # may Lodestar look its games up by title elsewhere? (default true)

[[actions]]                # optional, needs the actions capability: a menu item of its own
id = "open-page"           # sent back in the `action` request (letters, digits, '-', '_')
label = "Open on My Store" # the menu item's words
scope = "game"             # game: its games' menus; addon: its card in Add-ons

[[settings]]               # rendered by Lodestar on the add-on's settings page
key = "api_key"
label = "API key"
kind = "secret"            # text | secret | folder | toggle
default = ""
help = "Where to find it."
```

Capabilities:

- `library`: answers `list`; its games appear in the library under the add-on's label and icon.
- `metadata`: answers `search` and `fetch`.
- `install`: its games get Install and Uninstall buttons; answers `install` and `uninstall`.
- `actions`: adds its own menu items (`[[actions]]`); answers `action`. See "Menu items" below.

One add-on may have several. Words Lodestar doesn't know are kept, ignored and shown greyed on
the card as "needs a newer Lodestar". A contract 2 manifest without `capabilities` is an error.

Contract 1 manifests use `kind = "library" | "metadata" | "generic"` instead, which still works:
`library` means `["library"]` with Install and Uninstall buttons always offered (contract 1 could
not say whether they work), `metadata` means `["metadata"]`, `generic` means nothing is asked.
When both `kind` and `capabilities` are present, `capabilities` wins.

`exec` and `icon` must stay inside the add-on folder, symlinks included. The icon is checked by
content, not by its name; an icon that fails its checks doesn't break the add-on, its card says
why it isn't shown. An installed add-on whose folder name doesn't match its id is shown with an
error and never run. Installing an add-on with an id that is already installed only works as an
update, which needs the same `name` and `author`. Otherwise, remove the old add-on first.

## What the user sees

Games from a library add-on show the add-on's label and icon wherever Lodestar names a game's
source: on the game's page, in the list's Source column, under the cover in the grid, in Group by
Source, in the Sources filter (one entry per add-on) and in controller mode. The label is kept
with each game, so games keep it if the add-on is removed. Settings → Libraries lists every
library add-on as its own row with its games' count and its own switch.

Before an add-on is switched on for the first time, Lodestar shows what it asks for and says
plainly that the add-on runs as the user and can do anything the user can; Lodestar can't limit
that. Permissions are words you choose. These get Lodestar's own wording: `network` ("Connects
to the internet"), `home` ("Reads files in your home folder"), `lutris` ("Reads Lutris's game
list"), `steam` ("Reads Steam's files"), `keyring` ("Stores its own passwords in your keyring").
Other words are shown as written. When an update changes the permissions or capabilities, the
add-on is switched off and asked about again, with the difference.

The last 64 KB of what the add-on writes to stderr is kept and shown with **View log** on its
card, so users can paste it when asking you for help.

## Requests

Lodestar runs `<exec> <command>` with the add-on folder as the working directory and these
environment variables:

| Variable | Value |
| --- | --- |
| `LODESTAR_ADDON_ID` | the add-on id |
| `LODESTAR_ADDON_DIR` | the add-on folder |
| `LODESTAR_ADDON_DATA` | a writable folder for your own files: caches, tokens, downloaded art. It is kept when the add-on is updated or removed. |
| `LODESTAR_ADDON_SETTINGS` | the settings as a JSON object of strings (`"true"` / `"false"` for toggles), with your defaults filled in |
| `LODESTAR_ADDON_COMMAND` | the command (same as `$1`) |
| `LODESTAR_VERSION` | Lodestar's version |
| `LODESTAR_CONTRACT` | the contract the add-on is run under (`1` or `2`); not set by Lodestar before 0.18.10 |

The add-on gets the user's environment apart from these; Lodestar's own `LODESTAR_*` variables
for test runs are kept out of it.

Reply with one JSON object on stdout. Write log messages to stderr. Any reply can be
`{"error": "message"}`, which Lodestar shows on the add-on's page. A non-zero exit status also
counts as a failure. Replies are limited to 8 MB.

### Library add-ons

`list` with request `{"include_uninstalled": bool}` returns:

```json
{"games": [{
  "id": "stable-id", "name": "Game", "installed": true,
  "install_dir": "/abs/path",
  "launch": {"program": "/usr/bin/foo", "args": ["--bar"], "cwd": "/abs", "env": {"K": "V"}},
  "cover": "art/cover.png", "hero": "/abs/hero.jpg", "logo": "file:///abs/logo.png", "icon": "...",
  "banner": "...",
  "playtime_secs": 3600, "last_played": 1767225600, "size_bytes": 123456789,
  "description": "...", "developer": "...", "publisher": "...", "genres": ["RPG"],
  "release_year": 2024, "platform": "linux",
  "tags": ["Cute", "Puzzle"], "release_date": "2024-03-05", "series": "...",
  "store_url": "https://…", "links": [{"label": "Forum", "url": "https://…"}],
  "extra": {"rj_code": "RJ01234"}, "age_rating": "PEGI 12", "can_install": true
}]}
```

- Only `id` and `name` are required. Keep `id` the same across scans, because Lodestar keys the
  game's playtime, tags and edits on it. The game's identity is `<addon id>:<id>`; the label and
  icon can change at any time without touching the games.
- `launch` can be `{"program", "args", "cwd", "env"}` or `{"url": "scheme://…"}`. A program
  with a `/` that isn't absolute (`./run.sh`) is resolved against the add-on folder. A bare
  name is looked up in `PATH`.
- If a game has no `launch`, Play runs your program as the game:
  `<exec> launch <id>`, with `LODESTAR_ADDON_LAUNCH=1` and nothing on stdin. Start the game with
  `exec` so Lodestar can track it and count playtime. Secret settings aren't passed in this
  mode, so keep what you need in `LODESTAR_ADDON_DATA`.
- Art paths can be absolute, `file://`, or relative to the add-on folder, and only files that
  exist are used. A library scan never downloads anything, so http(s) art URLs are ignored. To
  show your art, download it into `LODESTAR_ADDON_DATA` during `list` and return those paths.
  Otherwise Lodestar's own art lookup fills in missing art by name.
- If one library add-on fails, the other add-ons' games still update. If every enabled library
  add-on fails, the add-on games keep their previous state.
- Fields Lodestar 0.18.10 added (all optional; a Lodestar that doesn't know them ignores them):
  - `tags`: your store's tags, at most 64 of at most 64 characters. They show on the game page
    as "Store tags" and never change the user's own Tags.
  - `release_date`: `"YYYY-MM-DD"`, or `"YYYY-MM"` when you only know the month (that gives the
    year). `release_year` is worked out from it when you don't send one.
  - `series`: the series or franchise.
  - `store_url`: the game's page on your store, shown as "<your label> page" with the game's
    links. `links`: up to 8 more, as `{"label", "url"}`. Web addresses only.
  - `extra`: up to 32 values of at most 200 characters under keys of `a-z`, `0-9` and `_` (at
    most 32 characters), for things Lodestar has no field for (a product code, a circle's
    name). Themes can show them; Lodestar's own pages don't.
  - `age_rating`: `"PEGI 18"`, `"ESRB M"`, `"adult"` … shown on the game page unless the user
    set their own.
  - `can_install`: `false` hides Install and Uninstall for this one game (one the store no
    longer offers), even with the `install` capability.
  - Reserved, not read yet: `description_rich`, `players`, `rating`. Don't use these names for
    anything else.
- `time_to_beat` (optional, any contract; a Lodestar that doesn't know it ignores it): how long the
  game takes to finish, in hours, for example
  `"time_to_beat": {"main": 12.5, "extra": 20, "complete": 41, "source": "HowLongToBeat"}`.
  `main` is the main story, `extra` the main story and the extras, `complete` everything. Send the
  ones you know; numbers in strings (`"12.5"`) are read too, and a time of 0, below 0 or over
  10,000 hours is left out. `source` (at most 40 characters) is credited on the game page; without
  it the times are credited to your add-on's name. They show on the game page and in controller
  mode, and the library can be sorted and filtered by them. The three times are kept together:
  the first source with any of them gives all three. For your own games, yours come first (as
  your other fields do); for other games, the user's IGDB times come first when they have IGDB set
  up, and yours fill in where IGDB has none whenever Lodestar asks your add-on (see Metadata
  add-ons below).
- `same_as` (contract 2): the game is one another library already lists, for example a game of
  your store that the user installed through Lutris. Lodestar then shows it once, as your game:
  - `{"source": "lutris", "id": "42"}` names that library's own id of the game (Lutris's game
    id), or
  - `{"source": "lutris", "service": "dlsite", "id": "RJ01234567"}` names the store Lutris
    installed it from and the game's id there (Lutris's `service` and `service_id`), so you don't
    need to read Lutris's files.

  `source` is one of Lodestar's library keys: `steam`, `lutris`, `heroic`,
  `gog`, `epic`, `faugus`, `bottles`, `itch`, `desktop` and so on; another add-on's games can't be
  claimed. The other library's entry leaves the library and what the user gave it (favourite,
  playtime, tags, collections) moves to your game once. While that library has the game
  installed, your game starts through it unless your entry has its own `launch`; its install
  folder and any art your entry lacks are used too. If two games claim the same one, the first
  keeps it. While that library can't be read, your game stays as it was; when the user switches
  that library off, the claim ends. If your entry has its own `launch` and the user also starts
  the game from the other library directly, only the larger of the two libraries' playtimes is
  kept. When your add-on is
  switched off or stops claiming the game, the other library's entry comes back with the next
  scan, next to your game, which keeps what the user gave it.

The other library commands:

- `launch` `{"id"}` returns `{"launch": {...}}` or `{"handled": true}` when you started it yourself.
- `install` / `uninstall` `{"id"}` return `{"ok": true}` or `{"error": "…"}`. Hand over to the
  store's own client; never delete game files without asking the user. Under contract 2 these
  are only asked, and the buttons only shown, with the `install` capability.

### Metadata add-ons

- `search` `{"name", "year"}` returns `{"results": [{"id", "name", "year"}]}`.
- `fetch` `{"id", "name"}` returns the same fields as a `list` entry: `description`, `developer`,
  `publisher`, `genres`, `release_year`, the fields Lodestar 0.18.10 added, plus art (`cover`,
  `hero`, `logo`, `icon`, `banner`). Art can be paths or http(s) URLs.

For games of other sources, Lodestar takes the `search` result whose name matches the game's
(ignoring case and punctuation; the year decides between several). Without such a result the game
is left alone. Lodestar asks metadata add-ons for games the built-in sources (Steam store,
SteamGridDB) left without a description or art.

**Your own games.** An add-on with both `library` and `metadata` is asked about its own games
first, before any built-in source, with `fetch` and `{"id": <your game id>, "name", "own": true}`:
`own` says the id is the one your `list` gave, not one from your `search` results. Your answer
fills what the game's `list` entry left empty; the built-in sources only fill what is still
missing after that. With `fill_missing_by_name = false` in `[library]`, nothing else looks your
games up by their title (useful when titles are codes or in another language). Put everything
you can into `list` (a scan never goes online, and `list` values win over what is fetched later)
and use `fetch` for what costs a request.

What your `fetch` answer means to Lodestar:

- `{}` (or no field it knows): you know nothing about the game. It counts as looked up; Lodestar
  asks again only when the user chooses Download metadata….
- `{"error": "…"}`: you couldn't answer right now. When other sources may look the game up by
  title, they fill in and you aren't asked about it again until Download metadata…. With
  `fill_missing_by_name = false` nothing else may, so you are asked again after the next start or
  scan; answer `{}` for a game you will never know, so you aren't asked about it every time.
- Running out of `timeout_secs`: asked again in a later session. After three time-outs in a row
  your add-on is left alone for ten minutes.

### Menu items (the `actions` capability)

Each `[[actions]]` in `addon.toml` is a menu item. One with `scope = "game"` shows after
Lodestar's own items in the right-click menu and the controller's game menu of your own games;
one with `scope = "addon"` is a button on your card in Add-ons ("Sign in again"). They only show
while your add-on is switched on. Clicking one runs `action` with `{"id": <action id>, "game":
<your game id>}` (no `"game"` for an `addon` item), and you answer with one of:

- `{"ok": true}`: done, nothing to show.
- `{"open_url": "https://…"}`: Lodestar opens the page in the browser. Only https addresses
  are opened; anything else is shown as an error.
- `{"message": "…"}`: shown as a short notice under your add-on's name.
- `{"error": "…"}`: shown as an error.

At most 20 items; a scope other than `game` or `addon` is kept for a later Lodestar and not
shown. Without the `actions` capability, `[[actions]]` is an error.

## Testing by hand

```sh
cd example-library
printf '{}' | LODESTAR_ADDON_SETTINGS='{"prefix":"Demo"}' ./main.sh list
printf '{"name":"Celeste"}' | ../example-metadata/main.sh search
printf '{}' | LODESTAR_CONTRACT=2 ../example-full/main.sh list
printf '{"id":"store-two","own":true}' | LODESTAR_CONTRACT=2 ../example-full/main.sh fetch
printf '{"id":"open-page","game":"store-one"}' | LODESTAR_CONTRACT=2 ../example-full/main.sh action
```
