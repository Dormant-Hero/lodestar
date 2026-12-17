# Making themes for Lodestar

A controller theme decides how Lodestar's fullscreen controller mode looks: the screen where you pick a
collection, the list of games, and (optionally) a game's page. There are two ways to make one:

- **The theme creator** (menu → Theme creator, or Add-ons → Controller themes → Create theme…): start from any
  theme, change it while you watch, and share it as a `.zip`. See [docs/theme-creator.md](docs/theme-creator.md).
- **By hand**: a theme is one text file, `theme.toml`, plus any pictures, fonts and sounds next to it. This guide
  explains that file. Everything the creator does ends up in it, so you can switch between the two at any time.

A ready-to-copy example lives in [examples/themes/starter/theme.toml](examples/themes/starter/theme.toml).
Keys that take a short and a full form, and keys an older Lodestar spelt differently, are listed in
[docs/themes/keys.md](docs/themes/keys.md).

## Where themes live

```
~/.local/share/lodestar/themes/<theme-folder>/
    theme.toml          the theme
    images/…            pictures it uses (any names and folders you like)
    fonts/…             fonts it uses (.ttf / .otf)
    sounds/…, music/…   optional navigation sounds and background music
```

Lodestar finds every folder there with a `theme.toml` in it. Pick a theme in Settings → Visuals (controller
mode) or Settings → Appearance (desktop). Paths inside the file are relative to the theme's folder, and only files
inside it are used ([loading.md](docs/themes/loading.md#the-files-a-theme-uses)).

## The shape of a theme

```toml
[theme]            # name, author, version, description … (see "Sharing" below)
[palette]          # the theme's colours, also used by Lodestar's own menus over it
[fonts]            # font roles → files or built-in fonts

[[collections.elements]]   # the collection picker: one block per element
[[games.elements]]         # the game list of one collection
[[details.elements]]       # optional: a game's page (Lodestar draws its own if you leave it out)
[[home.elements]]          # optional: a start page with cover rows and a navigation rail
```

Each **view** is a list of **elements** drawn back to front by `z` (ties: file order). An element has a `type`, an
`id` (its address for variants, screen shapes and consoles: letters, digits, `_` and `-`, unique on its screen), a
`name` (free text, the creator's label for it), and a place on screen:

- `pos` and `size` are fractions of the screen: `pos = [0.05, 0.1]` is 5 % from the left, 10 % from the top. A size
  of `0` means "automatic" (keep the picture's shape, or fit the text).
- `origin` is the point of the element that sits at `pos`: `[0, 0]` top-left, `[0.5, 0.5]` centre, `[1, 1]`
  bottom-right.
- Text sizes (`font_size`) are fractions of the screen height, so a theme fits any resolution.

### Palette names

A colour or a length can name a `[palette]` entry instead of holding a value of its own, so the theme says once
what a colour is and everything that follows it changes together:

```toml
[palette]
accent = "#7b5cff"        # one of the eleven slots
glass  = "#ffffff14"      # a name of your own, holding a colour
gap    = 12               # or a number

[[games.elements]]
type = "text"
style = { color = "@accent" }        # that entry's colour
background = "@accent/40"            # the same colour, a quarter opaque
padding = "@gap"
```

`"@name"` is any of the eleven palette slots (`background`, `surface`, `surface_alt`, `text`, `text_dim`,
`accent`, `accent_text`, `selection`, `border`, `favorite`, `danger`) or a name of your own; `"@name/aa"` takes
its colour at the transparency `aa` (two hex digits, as in `#rrggbbaa`). Names of your own use letters, digits
and `_`, hold a colour or a number, and may not be one of the slots. A palette entry itself is always a value,
never another name.

Which keys take a name: every colour, and the lengths — `opacity`, `blur`, `padding`, `margin`,
`border_width`, `corner_radius`, `selected_border_width`, `selected_radius`, `font_size`, `line_spacing`,
`letter_spacing`, a stack's `gap` and `max_width`, a grid's and a rows' `spacing` and `row_spacing`, a text
list's `item_padding`, `selector_width` and `selector_offset`, a badges' `badge_gap`, a help bar's
`entry_spacing` and `label_spacing`, a box's `gap`, a shadow's `blur`, `spread` and `offset`, and a glow's
`blur`. Places, sizes and counts (`pos`, `size`, `origin`, `z`, `item_size`, `columns`, `visible_items`,
`max_lines`, `row_height`) hold their own numbers. The creator's Check page names an entry a theme asks for and
hasn't got.

The built-in themes are written this way, so a copy of one follows its palette.

### Element types

| `type` | What it draws |
| --- | --- |
| `image` | A picture from the theme folder or a value like `{art.cover}`; `path` may list several to try in order, the first a `"video:…"`; `fit`, `corner_radius` |
| `text` | Text with values in braces: `"{game.name} · {game.year}"` |
| `rect` | A filled box or panel (also a progress bar, see below) |
| `carousel` | A row or column of items that scrolls around the selection |
| `grid` | Rows and columns of items (`columns`), the selection grows if you like |
| `textlist` | A plain list of names, made for big libraries and letter jumps |
| `rows` | Cover rows, one per collection (home page) |
| `rail` | The navigation rail (Home, All games, Platforms …) |
| `stack` | Children that flow down or across, measured with the real fonts, so long names never overlap |
| `rating` | Stars from `{game.rating}` |
| `datetime` | A clock or a date |
| `helpbar` | The controller button hints, drawn in the style of the player's pad |

Lists (`carousel`, `grid`, `textlist`, `rows`) take `item_image`, `item_text`, item sizes and selection looks
(`selected_scale`, borders, glow, dimming of the others); `item_elements` lets you design each item yourself.

### Values

Text, pictures and conditions can use values in braces, filled in for the selected collection or game:

| Group | Values |
| --- | --- |
| Game | `game.name`, `game.description`, `game.developer`, `game.publisher`, `game.genre`, `game.year`, `game.platform`, `game.source`, `game.tags`, `game.size`, `game.letter` |
| Play | `game.playtimelabel` ("12h 30m played"), `game.lastplayedlabel`, `game.playcount`, `game.played`, `game.completion` |
| Ratings | `game.rating` (0–1), `game.score`, `game.criticscore`, `game.communityscore`, `game.scorelabel` |
| Badges | `game.favorite`, `game.installed`, `game.controllerlabel`, `game.decklabel`, `game.genrelist` (pills in `chips`) |
| Achievements | `game.achievements` ("12 / 40"), `game.achievementslabel`, `game.achievementspercent` (0–1, for bars) |
| Game art | `art.cover`, `art.hero`, `art.logo`, `art.icon`, `art.banner`, `art.video` (the game's own clip, see below), `game.backdrop` (the game's background, see below; picture paths only) |
| Collection | `collection.name`, `collection.key`, `collection.count`, `collection.countlabel` ("12 games") |
| Console art | `collection.art.card`, `collection.art.hero`, `collection.art.mark`, `collection.art.device`, and `game.consoleart.*` for the selected game's console |
| List | `list.index`, `list.count`, `list.countlabel` |
| System | `system.battery`, `system.charging`, `theme.dir` |

A value that isn't known is empty, so `"{game.year}"` simply shows nothing for a game without a year.
Names can change between versions, so pictures and conditions that must keep working are best keyed by
`game.sourcekey` or `collection.key`.

Which categories controller mode lists is partly the player's choice (Settings → Categories): a theme's
`rows` and collection lists leave out what the player hid and include what they added, so a theme should
look right with any number of collections.

### Videos

An `image` whose first `path` entry starts with `video:` plays that video in its box, silently, when
ffmpeg is installed and the player hasn't turned theme videos off. The entries after it are the
pictures shown while it waits or starts, after it has played its times, or instead of it.

- `"video:videos/intro.mp4"` plays a file of the theme's folder.
- `"video:{art.video}"` plays the game's own clip or trailer, which players add in Lodestar (Edit Game
  Details → Media → Video, or menu → Add videos…), or a short clip from its Steam store page when the
  player turned on store clips (Settings → Metadata; their own video always comes first). A game
  without one shows the pictures after it, so
  `path = ["video:{art.video}", "{art.hero}", "{art.cover}"]` looks as before for every game without a
  video. It plays for the selected game only: in a list's item pictures it never starts one per tile.
- Other values are filled in too, but then still name a file of the theme's folder:
  `"video:videos/{game.name}.mp4"` finds `videos/Portal 2.mp4` inside the theme, spelled exactly as the
  game's name.
- Several `video:` entries at the start are tried in order: `["video:{art.video}",
  "video:videos/default.mp4", "{art.hero}"]` plays the game's own video, else the theme's. A video
  file that can't be played gives way to the next one.

How it plays, on the same `image` (all optional; leaving them out plays at once, looping):

| Key | What it does |
| --- | --- |
| `video_delay = 1.5` | Seconds the picture shows first, each time a game is selected, before the video starts (0 to 15) |
| `video_fade = 1.0` | Seconds the video takes to fade in over the picture (0 to 8) |
| `video_plays = 2` | Times the video plays before the picture shows again; `0` loops (0 to 10) |

With a wait or a count the video starts over for each game; without either it carries on where it was.

### The game's background

A theme says once what "the game's background" is, and any picture shows it with
`path = "{game.backdrop}"`:

```toml
[backdrop]
order = ["hero", "banner", "cover"]            # tried in order: the first the game has shows
systems.snes = ["cover", "hero"]               # optional: the games of one console or store
systems.steam = ["banner", "hero"]
```

The pictures are `video` (the game's own video), `hero` (its background picture), `banner`, `cover`, `logo`,
`icon` and `console` (Lodestar's picture of its console). A console goes by its short name (`snes`, `ps2`) or
Lodestar's id (`sony_playstation2`), a store by its key (`steam`, `gog`). Without `[backdrop]` the order is
`hero`, `banner`, `cover`, `console`, with no video.

Players change what shows first for the whole theme (Settings → Appearance or controller Settings → Visuals →
Game background: the theme's choice, the game's video when it has one, the background picture or the cover),
and for one game (Edit Game Details → Media → Video: follow that choice, this game's video, or pictures only).
"Pictures only" also keeps a game's video out of a picture that names `video:{art.video}` itself. A picture
can list more entries after `{game.backdrop}`; they are tried after it. A picture with a video in it plays it
with the `video_delay`, `video_fade` and `video_plays` above. A video is never blurred, so a blurred picture
(`blur` above 0) shows the game's background as pictures only, whatever the player picks. While the game's own
video shows (after its wait, until it has played its times), blurred pictures naming `{game.backdrop}` fade
out, so the blurred still doesn't sit under the moving picture; they fade back when it stops or another game is
selected. A theme's own video (the same file for every game, also standing in for a game without one) leaves
them. Players can also
hide every blurred picture (controller Settings → Visuals → Blurred backgrounds), so a theme should still look
right without them.

### Showing things only sometimes

Any element can have `visible_if` or `hidden_if`:

```toml
visible_if = "{game.installed}"                      # shown when not empty
hidden_if  = "{art.logo}"                            # hide the title text when there is a logo
visible_if = "{game.achievementstotal} > 0 && {game.installed} == true"
visible_if = "({game.favorite} || {game.playcount} > 3) && {game.genres} contains RPG"
visible_if = "{game.sourcekey} in [steam, gog]"
```

Conditions compare with `==`, `!=`, `<`, `<=`, `>`, `>=`, test whether a list holds an item with `contains` and
whether a value is one of several with `in`, join parts with `&&` and `||`, and group them in brackets; `!` turns a
value or a group around. The rules, quoting included, are in [expressions.md](docs/themes/expressions.md).

### Progress bars

A `rect` whose `fill` is a 0–1 value is a bar: `color` covers that share, `track` the rest.

```toml
[[games.elements]]
type = "rect"
name = "achievement_bar"
fill = "{game.achievementspercent}"
color = "#4c8dff"
track = "#ffffff22"
pos = [0.05, 0.9]
size = [0.25, 0.006]
visible_if = "{game.achievements}"
```

### Movement

`transitions` animate an element when the selection moves or when it appears: scale, fade and slide, with easing.
Lodestar turns them off for players who chose reduced motion.

## Console artwork

Lodestar draws its own original artwork for every console, store and built-in collection: a portrait card, a
background, a name mark and the device on its own (`{collection.art.*}`). To use your own picture for a console,
add it per collection key:

```toml
[collection_art.sony_playstation2]
card = "images/ps2-card.png"
hero = "images/ps2-background.jpg"
```

The theme creator's **Console pictures** page fills these for you, and can take a whole folder of pictures named
after the usual short console names (`ps2.png`, `snes.png`, `megadrive.png` …).

## Choices for the player

All optional; the player picks them in Settings without touching the file.

- **Colour schemes**: `[color_schemes.<name>]` change palette colours; every key that names one follows it
  (see "Palette names"). A colour written out stays as it is.
- **Variants**: `[variants.<name>]` change elements by id, for example a "Grid" and a "Wheel" games screen. A
  variant can show elements the main layout keeps hidden (`visible = false`).
- **Screen shapes**: `[aspects."16:10"]` (Steam Deck), `"4:3"`, `"21:9"` adjust the layout for other screens and
  are chosen automatically.
- **Per console**: `[overrides.<collection key>]` change elements for one console or collection, such as a
  different background colour.

## Sharing

Fill in the sharing details in `[theme]` so your theme can be listed in a catalogue later:

```toml
[theme]
name = "Starter"
author = "Your name"
version = "1.0.0"
license = "CC-BY-4.0"         # or "All rights reserved" …
summary = "A console carousel, then a grid of covers."
tags = ["dark", "carousel"]
previews = ["previews/collections.png", "previews/games.png"]
```

Leave `id` out: the theme creator writes one when it first saves the theme, in the form
`<author>.<name>.<tag>` (`your-name.starter.k3v9qa`), and Lodestar keeps the player's choices for your theme
under it. You can write one by hand in that form too, with a tag of your own, so it is yours alone.

Then use **Export** in the theme creator to make a `.zip`; anyone with Lodestar adds it with **Add a theme .zip…**.
Only share pictures, fonts and music you made or may share, and credit other people's work in your description.

## Coming from another frontend?

The theme creator guide has a table that maps the ideas you know from other frontends (system views, game lists,
carousels, variants, colour schemes, screen-shape layouts) to Lodestar's:
[docs/theme-creator.md](docs/theme-creator.md#coming-from-another-frontend). Porting a theme you made yourself is
welcome; for anyone else's theme, ask its author first.
