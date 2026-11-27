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
- Keys Lodestar doesn't know are kept and saved.
- On the desktop, each part view (`[desktop.views.<part>]`) is read on its own: a part that holds something
  Lodestar can't use falls back to Lodestar's own drawing for that region, and the rest of the theme is used.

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

Only the main tables of elements are upgraded: a patch (`[variants.<name>.<view>] <id> = { … }`) is merged into
its element as written, so an older key inside one is named on the Check page there.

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
from inside its folder: a link out of it, a device and a file over 4 MB are refused. The fonts, sounds, music and
background picture it names must be paths inside its folder, without `..`. (Element pictures can still name an
absolute path; they are only ever shown.)
