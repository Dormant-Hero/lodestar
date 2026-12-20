# Key shapes

How the keys that take more than one form are written, and the keys that changed name. Each key is described
in [THEMES.md](../../THEMES.md); [loading.md](loading.md) explains how older files are read.

## Short and full forms

A key that takes a short value or a full one reads both, and the creator writes the shortest value that means
the same.

| Key | Short | Full |
|---|---|---|
| `padding`, `margin`, `border_width` | `0.01` (every side) | `[left, top, right, bottom]` |
| `corner_radius` | `0.02` (every corner) | `[top_left, top_right, bottom_right, bottom_left]` |
| `path` (image), `item_image` (lists) | `"bg.png"` | `["video:media/intro.mp4", "{art.hero}", "bg.png"]`: tried in order, a first `video:` entry played in the box |
| `color` (rect), `background`, `selector_color`, `item_background`, image `tint` and `overlay` | `"#rrggbb"` or `"#rrggbbaa"` | `{ stops = [["#000000", 0], ["#ffffff", 1]], angle = 90 }`, or `radial = [cx, cy, rx, ry]` in place of `angle` |
| `shadow` | `"#00000080"` | `{ color, blur, offset, spread }`; a text's `style.shadow` has no `spread` |
| `tile` (image) | `true` | `{ size = [w, h], anchor = [x, y] }` |
| `columns` (grid) | `4` | `"fit"` |
| `action` (desktop parts) | `"play"` | `["select", "play"]`: run in order |

Some full forms are read and kept before they are drawn: per-side borders and per-corner radii draw with one
value, a gradient on a text, list or view background draws as its average colour, a `tile` table and
`columns = "fit"` draw as `true` and six columns, and `overflow = "clip"` / `"ticker"` and `case` other than
`"upper"` draw as the default. A later version draws them as written.

A desktop part's `vars` take only the short form, `{ tab = 1, more = false, mode = "about" }`: true or false, a
number or a text. Any other value is kept in the file and not used.

## Palette names

Every colour, and the lengths listed in [THEMES.md](../../THEMES.md) ("Palette names"), take `"@name"` in place
of a value: the `[palette]` entry of that name. A colour also takes `"@name/aa"`, that entry's colour at the
transparency `aa`. The name is part of the value, so moving, copying, patching and undoing an element carry it,
and the creator writes it back as the name.

| Written | Means |
|---|---|
| `color = "@accent"` | the palette's `accent` |
| `background = "@accent/40"` | the same colour, a quarter opaque |
| `padding = "@gap"` | the palette's own `gap` number, on all four sides |
| `padding = ["@gap", 0.01, "@gap", 0.01]` | one side at a time |

A `[palette]` entry holds a colour or a number of its own, never a name. An entry the theme hasn't got, or one
of the other kind (a number named by a colour key), leaves its key with nothing (no colour, or 0) and is named
on the Check page; a number from an entry is held to the key's range like any other. A key that isn't a colour
or one of those lengths (`pos`, `columns`, `text`, `path`, `visible_if` …) reads `"@name"` as what it is: text,
or a value it can't read.

A text style takes the name of another style, `style = "strong"` or
`style = { based_on = "strong", color = "#fff" }`; the named styles themselves (`[text_styles]`) come with a
later version, which is what the Check page says about a `based_on` for now. A colour scheme's `swap` table is
no longer used: a scheme changes palette entries, and the keys that name them follow.

## Renamed keys

Files written for an older Lodestar are changed when they load (the file itself only changes when the creator
saves it):

| Older | Now |
|---|---|
| `[theme] controller` | `controller_mode` |
| `[theme] version = "1"` | `"1.0.0"` |
| `padding = [x, y]` | `[x, y, x, y]` |
| `radius`, a kind's own `corner_radius` | `corner_radius` |
| `[desktop] rows.radius` | `rows.corner_radius` |
| a text list's `margin` | `item_padding` |
| the badges' `margin` | `badge_gap` |
| `item_fill` | `item_background` |
| `fade` (seconds) | `fade_ms` (milliseconds) |
| `ease_*`, and other spellings of a curve | one name per curve: `quad_out`, `cubic_in_out` … |
| image `path`, `fallbacks`, `video` | one `path` chain |
| `item_image`, `item_fallbacks` | one `item_image` chain |
| text `wrap`, `scroll = true` | `overflow = "wrap"` / `"scroll"` |
| text style `uppercase = true` | `case = "upper"` |
| rect `gradient`, `gradient_stops`, `gradient_angle`, `gradient_radial`, `gradient_horizontal` | `color`, a brush |
| image `gradient` (and the keys above) | `overlay` |
| image `tint` with `tint_end` | `tint`, a brush of two stops |
| `[desktop] play_fill` | `[desktop.controls.play] normal.fill` |

Two navigation sounds have new names, `collection_browse` and `jump`; the older names are renamed when the
theme loads.
