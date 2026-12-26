# Loading, ids and sharing

How Lodestar reads a theme folder, what happens to parts it can't read, and what a theme needs so it can be
shared safely. The keys themselves are described in [THEMES.md](../../THEMES.md), their short and full forms in
[keys.md](keys.md).

## A theme is a folder

A theme is one folder with `theme.toml` at its top; every other file it uses lies below it. A folder in the
themes folder that has no `theme.toml` is taken for a repository of several themes: each of its subfolders with
a `theme.toml` is a theme (`git clone` works for both layouts). Lodestar looks one level deep, never further.

- Hidden files and folders (`.git`, `.github` …) are never part of a theme.
- A link at the top of the themes folder is followed (a theme you develop elsewhere). A link inside a
  repository is not: it is listed as a theme that can't be read.
- `theme.toml` and the records Lodestar keeps beside it are read only when they are regular files inside the
  folder: never through a link that leads out of it, never a device or a pipe. `theme.toml` may be at most
  4 MB, and tables may nest at most 64 deep.

A folder that can't be read is listed in Add-ons with the reason ("no theme.toml here or in its subfolders",
"theme.toml is larger than 4 MB" …) and can be removed there.

## What can't be read is kept

A theme made by someone else, or for a newer Lodestar, always loads:

- A value of the wrong type (`gap = "wide"`) costs that value only: the element or section uses its default,
  the creator's Check page names the key and why, and saving writes the value back as it was until you change
  it in the creator.
- An element of a kind Lodestar doesn't know is not drawn, takes no room, and is saved exactly as it was.
- Keys Lodestar doesn't know are kept and saved. Inside an element's tables (a text style, grid `tiles`,
  `selected_glow`, `transitions`, a gradient, a rail entry) an unknown or wrong key costs that key only: the
  rest of the table is used. A rail entry without a `key` Lodestar can read sets the whole `entries` list
  aside. A glow without a colour it can read, and a gradient with something it can't read and no stops it
  can, are one value that can't be read, as a gradient in `[desktop]` or a view's background always is.
- A value of a variant, screen shape or console look that can't be read draws the theme's own value for that
  key, also inside a table. Inside a table it is saved as it was; a key of the element itself can take the
  theme's value once you change that element in that layer in the creator.
- On the desktop, each part view (`[desktop.views.<part>]`) is read on its own: a part that holds something
  Lodestar can't use falls back to Lodestar's own drawing for that region, and the rest of the theme is used. A
  key inside one of an element's tables costs only that key there too.

## Element ids

Variants, screen shapes and per-console looks change elements by their `id`:

```toml
[[games.elements]]
type = "text"
id = "title"            # letters, digits, _ and -; unique on its screen
name = "Game title"     # free text, the creator's label

[variants.Big.games.title]
style = { font_size = 0.06 }
```

An id is unique within its scope: a screen, a list's item template, or the children of a box that repeats over a
list (`repeat`). The children of a stack or any other box share their screen's scope, so moving an element into
a box keeps its address. The creator gives every element it
adds an id.

## The format marker

Files written by this Lodestar say `format = 3` in `[theme]`. A file without it, or with a lower number, was
written for an older Lodestar; it is upgraded when it is read, and the creator's next save writes the current
form. The upgrade gives every named element an id (patches that named elements use those ids) and writes each
older key in its current shape: [keys.md](keys.md) lists them. Where a table holds an older key beside the key it
became, the older one wins, since it was written over the other; the one exception is an element's corners,
where the value its kind drew is kept. `[desktop] play_fill` becomes the Play button's control look,
`[desktop.controls.play] normal.fill`.

A patch (`[variants.<name>.<view>] <id> = { … }`, and those of screen shapes and console looks) is upgraded
together with the element it changes, since it was written over that element's older keys: a patch's
`fallbacks` come after the element's `path`, its `wrap = true` goes with the element's `max_lines`.

Themes made by the Playnite importer are upgraded before they are written, so they are in the current format
too.

## Identity

Choices Lodestar keeps for a theme are keyed by the theme's identity, which Lodestar decides for each folder
and keeps in its own data folder. A theme claims one with `[theme] id`:

```toml
[theme]
id = "marko.night-shelf.k3v9qa"   # <author>.<name>.<tag>, written once by the creator
```

- Use `a–z`, `0–9`, `.`, `_` and `-`, at most 96 characters. `lodestar.`, `playnite.` and `dir.` are Lodestar's
  own and can't be claimed.
- Write it once and never change it: renaming the theme, its folder or its repository keeps it.
- One identity belongs to one folder. A second folder claiming the same id (a fork, a second copy) is kept
  apart, and Add-ons says why. A theme without an id is known by its folder name.

## Sharing metadata

```toml
[theme]
name = "Night Shelf"
author = "Marko"
version = "1.0.0"                 # major.minor.patch
license = "CC-BY-4.0"
summary = "Big covers on a dark wall"
previews = ["previews/games.png"]
homepage = "https://example.org/night-shelf"
repository = "https://example.org/git/night-shelf"
port_of = ""                      # a port of someone else's design: the original's name and author
permission = ""                   # with port_of: where its author allowed it
```

Links must start with `https://` or `http://`; Lodestar opens them only when you click them.

## Safe by design

A theme is data: it has no scripts, plugins or commands, and nothing in it is run. Its `theme.toml` is read only
from inside its folder: a link out of it, a device and a file over 4 MB are refused.

### The files a theme uses

When a theme is opened, Lodestar lists its folder once: every regular file below it, by its path relative to the
folder. Hidden files and folders are left out, the list goes at most 32 folders deep and holds at most 10,000
files, out of at most 50,000 entries looked at (the Check page says when a folder has more), a linked folder is
never entered, and a linked file is taken only when it is a regular file inside the folder.

Every path a theme writes (pictures, videos, fonts, sounds, music, console pictures, banners) is a path in that
list, or it isn't used: an absolute path, `~`, `..`, a backslash or a drive letter never leads out of the folder.
`{theme.dir}/` in front names the folder itself. The one exception is a picture entry that is exactly one value
Lodestar stored, such as `{art.cover}`, `{collection.hero}` or `{collection.art.card}`: that file is used where
Lodestar keeps it. The creator's Check page names a path that leaves the folder, a file that is missing, and a
name that differs from the file's only in its capitals.

A console picture in `[collection_art]` is a file of the folder too, with no value in braces; a missing one shows
Lodestar's own artwork. `{theme.user_dir}/…` is kept for a later version and shows Lodestar's artwork for now.

### Limits

A value that would make drawing slow or huge is brought into its range when the theme loads; the Check page names
the key, the value and the range, and saving writes the new value. A number that isn't finite (`nan`, `inf`)
leaves its key at the default. The Check page lists the first 1,000 of these notes and says how many more there
are.

| Key | Range |
|---|---|
| carousel `items_around` | 0 to 50 a side |
| carousel `visible_items` | 1 to 50 |
| grid `columns` | 1 to 50 |
| rows `max_rows`, `row_items`, `rows` | 1 to 50, 1 to 200, at most 50 rows |
| badges `lines`, `per_line`, `slots` | 1 to 20, 1 to 50, at most 32 badges |
| text list `row_height` | at least 0.005 |
| text `max_lines` | 1 to 500 |
| `font_size` | 0.002 to 0.5 of the screen; 1 to 400 points in a desktop part |
| `line_spacing`, `letter_spacing` | 0.3 to 10, -1 to 10 |
| `blur`, `shadow.blur`, `shadow.spread`, `selected_glow.blur` | 0 to 0.1 of the screen; 0 to 100 points |
| `selected_scale` | 0.05 to 8 |
| a gradient's `stops` | at most 64 |
| box `row_sizes`, `column_sizes` | at most 256 entries |
| `[desktop]` `background_image_layers`, `background_image_masks` | at most 16 each |
| elements | at most 5,000 a view (nested ones counted), 50,000 a theme |
| one text | at most 64 KB; `visible_if`, `hidden_if`, `active_if` and a state's `when` at most 4 KB (a longer one isn't read) |
| an element's `states` | at most 16 |
| a desktop part's `vars` | at most 64 |
| font files of a theme | at most 40 MB each, 60 files and 100 MB together, counted in the order `regular`, `bold`, `title`, then the other names (the rest draw in the theme's `regular` font, or the default font for a path) |

A desktop part holds as much as the game it shows gives it, so some limits count what is drawn rather than what is
in the file:

| What | At most |
|---|---|
| copies a repeated box lays out | 500 |
| elements of a part, its copies counted | 5,000 |
| different looks that states give a part's elements in one frame, all tiles together | 6,000; past them an element is drawn without its states |
| looks for the pointer (hover and press) made ahead in a part, its copies counted | 1,000, fewer when their texts or lists are very long; past them each is made the first time it is needed ([desktop.md](desktop.md), "States") |
| what a part reads and draws: its texts, conditions and lists, and its gradients, tiled pictures, badges and stars, once for every copy | about 4 MB, with a text it shows counted 16 times (so 250 KB of text to show) |
| what all the tiles, all the list rows or all the group headers in the window read and draw together | about 16 MB |
| letters all the desktop parts in the window draw in one frame, a letter counted once for every font and size it shows in | about 3,500 at sizes for reading (14,000 in Japanese or Chinese), fewer of large ones or in a font with large ones |

A part with too many elements, too much to read or draw or too many letters is cut off, at the same place in every
frame: what comes after isn't drawn. When tiles together have too much, the last ones stay empty. The creator's Check
page says which part is cut off, at which element and by which limit, for the game the preview shows and for a window
full of tiles. It also notes a part whose looks for the pointer aren't all made ahead, though nothing of that part is
left out. Players see no message.

A theme's own font can be too slow to draw: its rules can take seconds over one text, or turn one letter into
thousands. One that costs a desktop part too much time in one frame, or some in every frame, isn't used in desktop
parts any more until the theme's fonts are loaded again: Lodestar's own font is drawn in its place. The Check page
names the font. Ordinary fonts, large Chinese and Japanese ones included, stay below what is too much, also while
the games are scrolled or the size of the interface changes. The exception is Nastaliq, the style Urdu is written in.
Its fonts take several times as long as others, and one may be left out when a 4K window full of small tiles with
many texts is scrolled, or on a slow computer one with tiles of the usual size.

The controller screens are looked after when the theme is loaded instead: some letters and words are tried in each
of its font files, and a file that takes far more than any real font does isn't used there. Lodestar's own font is
drawn in its place, and the Check page names the file. None of the thousands of ordinary fonts tried takes that
much, Nastaliq included.

A part takes out the pictures whose stand-in got no room, and is laid out again, at most 8 times over
([boxes.md](boxes.md)); pictures still short of room after that stay where they are.

A number a key takes from a `[palette]` entry is held to that key's range too, and the Check page says which
entry it came from. The patches of variants, screen shapes and console looks are held to the ranges of the kind they are drawn as,
and the elements a patch brings count for the screen it reaches, beside that screen's own. A gradient's stops
and a number that isn't finite are held wherever they stand in the file, a view's background, `[desktop]` (its
background layers and masks too) and the control looks included.
Elements nest at most 31 deep, and brackets in a condition (`visible_if`, `hidden_if`, `active_if`, `when`) at
most 32. While drawing, text is
at most 512 pixels tall, a tiled picture draws at most 16,384 tiles (past them the tiles grow), and a drawing
(SVG) is made at most 8,192 pixels a side and 64 MB.
