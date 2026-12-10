# Desktop parts

Under `[desktop]` a theme can also say where the desktop window's regions go, how its controls look and which
parts it draws itself. Everything is optional: a region the theme leaves out is drawn as Lodestar always draws
it. Sizes are in points.

```toml
[desktop.frame]
strip    = { side = "left", width = 44 }          # the icon strip
topbar   = { height = 50, overlay = true }        # overlay: art and lists run under it
explorer = { side = "left", width = 280 }
filters  = { side = "right", width = 240 }        # the filter panel, opened by its toggle
list     = { side = "left", width = 350 }         # details view: the game list
panel    = { side = "right", width = 350 }        # grid and list views: the game panel
zoom_row = true
separators = { color = "#ffffff1a", width = 1 }
inset    = { margin = [0, 0, 0, 0], corner_radius = 0, border_color = "#00000000" }

[desktop.controls.button]                         # also play, play_menu, field, combo, check, slider, tab,
height = 30                                       # list_item, scrollbar, menu, tooltip, strip_item, bar_item
padding = [10, 4]
corner_radius = 4
normal = { fill = "#2a2a2a", text = "#ffffff" }
hover = { fill = "#3a3a3a" }
```

## Part views

`[desktop.views.<part>]` is a view like a controller screen's. The parts are `backdrop` (layers over the game
art), `topbar`, `strip`, `tile` (one grid tile), `row` (one list row), `group` (a group header), `page` (the
details view's game page) and `panel` (the game panel).

Desktop views take `text`, `image`, `rect`, `rating`, `datetime` and `badges`, and three kinds made for laying
things out:

- **`box`** arranges its children: `layout = "stack"` (one line along `direction`), `"wrap"` (lines that
  wrap), `"grid"` (rows and columns, `row_sizes` / `column_sizes`), `"dock"` (pinned to an edge, the last child
  takes the rest), `"overlay"` (on top of each other), `"canvas"` (free positions) or `"viewbox"` (one child,
  scaled to fit). It has `gap`, `background`, `corner_radius`, `border_color`, `border_width`, `padding`,
  `shadow` and `clip`. `repeat` lays the children out once when its value has something in it and not at all
  when it is empty; a list value such as `{game.genres}` counts as one item.
- **`scroll`** is a box whose content scrolls.
- **`slot`** is where Lodestar draws one of its own controls: `slot = "play"`, `"search"`, `"menu"` …

How boxes size and place what is in them is in [boxes.md](boxes.md).

A track size is a number, `"auto"` (as big as its content), `"*"` (a share of the rest) or `"2*"` (twice the
share), or `{ size = "*", min = 200, max = 600 }`.

Inside a box an element is placed with `dock`, `cell = [row, column, row span, column span]`, `width` /
`height`, `min` / `max`, `margin`, and `halign` / `valign` (where its box sits in its cell; a text's
`style.align` places the text inside that box). `pos` and `size` count only in a canvas box. Any element can
have an `action` (what a click does) and a `tooltip`.

```toml
[[desktop.views.page.elements]]
type = "box"
id = "page"
layout = "grid"
row_sizes = ["auto", "*"]
children = [
    { type = "image", id = "hero", path = "{art.hero}", cell = [0, 0] },
    { type = "slot", id = "play", slot = "play", cell = [1, 0], halign = "left" },
]
```

A box whose children are all simple elements keeps them in its own table, one per line; a box holding another
box writes that child as a block of its own, so the file's headers go only as deep as its boxes.

Boxes, scrolls and slots are not used on controller screens yet; there they load as parts Lodestar can't use.
