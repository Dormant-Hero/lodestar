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

Lodestar reads `[desktop.frame]` and keeps it in the theme, but doesn't draw it yet: the window keeps Lodestar's own
layout, whatever a theme sets there.

`open = false` on `explorer`, `filters` or `panel` (`panel = { width = 350, open = false }`) is read and not drawn yet
either. It will mean that the region is closed the first time the theme is used. From then on the player's own choice
counts: a theme never closes a region the player opened. Without the key a region starts as it always has, and the
other regions ignore it.

## Part views

`[desktop.views.<part>]` is a view like a controller screen's. The parts are `backdrop` (layers over the game
art), `topbar`, `strip`, `tile` (one grid tile), `row` (one list row), `group` (a group header), `page` (the
details view's game page) and `panel` (the game panel). A text's `font_size` is in points here too. A text
without one has the size of the window's normal text: 14 points, or what the theme's `font_scale` makes of it.

Desktop views take `text`, `image`, `rect`, `rating`, `datetime` and `badges`, and three kinds made for laying
things out:

- **`box`** arranges its children: `layout = "stack"` (one line along `direction`), `"wrap"` (lines that
  wrap), `"grid"` (rows and columns, `row_sizes` / `column_sizes`), `"dock"` (pinned to an edge, the last child
  takes the rest), `"overlay"` (on top of each other), `"canvas"` (free positions) or `"viewbox"` (one child,
  scaled to fit). It has `gap`, `background`, `corner_radius`, `border_color`, `border_width`, `padding`,
  `shadow` and `clip`. `repeat` lays the children out once for each item of a list such as `{game.genres}`.
- **`scroll`** is a box whose content scrolls with the mouse wheel.
- **`slot`** is where Lodestar draws one of its own controls: `slot = "play"`, `"search"`, `"menu"` … ("Slots",
  below, lists them all).

How boxes size and place what is in them is in [boxes.md](boxes.md).

A track size is a number, `"auto"` (as big as its content), `"*"` (a share of the rest) or `"2*"` (twice the
share), or `{ size = "*", min = 200, max = 600 }`.

Inside a box an element is placed with `dock`, `cell = [row, column, row span, column span]`, `width` /
`height`, `min` / `max`, `margin`, and `halign` / `valign` (where its box sits in its cell; a text's
`style.align` places the text inside that box). `pos` and `size` count only in a canvas box. Any element can
have an `action` (what a click does), a `tooltip` and `states`.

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

## Slots

These are all the controls a `slot` can hold, with the parts each is meant for. The backdrop and the group headers
have none. (The desktop window doesn't draw part views yet; see [boxes.md](boxes.md).)

Any slot takes the size the theme gives it, and a side set to `"auto"` is as long as Lodestar's control comes out
([boxes.md](boxes.md), "Slots"). The last column says which suits the control. A part shows each control once (every
tile, list row and group header has its own): of the slots for it that are in view, the first in paint order holds
it and the others stay empty, as in the copies of a repeated box. A slot scrolled out of sight, or placed outside
its part, leaves the control to the next one, so a control at the top of a `scroll` box can also have a slot in a
bar that stays. The creator's Check page names the slots that stay empty.

| Slot | For | What Lodestar draws there | Size |
|---|---|---|---|
| `play` | `page`, `panel` | the button that plays, installs, downloads or stops the game, whichever its state calls for, with a drop-down when there are other ways to start it; beside Stop, the button that pauses the game, with Pause game on in Settings, or resumes a paused one | its own: both sides `"auto"` |
| `more` | `page`, `panel` | the shown game's menu (•••); not the More button of the top bar, which belongs to `main_items` | the theme's |
| `edit` | `page`, `panel` | the pencil that opens the Edit dialog | the theme's |
| `notices` | `page`, `panel` | what there is to say about the game just now, such as what its launch waits for, how far its download is, or that it is missing or has no emulator; often nothing | the theme's width, its own height: `"auto"` |
| `description` | `page`, `panel` | the game's description, with the credit when it comes from Wikipedia | the theme's width, its own height: `"auto"` |
| `achievements` | `page`, `panel` | the game's achievements | the theme's width, its own height: `"auto"` |
| `features` | `page`, `panel` | small chips, such as controller support and the Steam Deck and ProtonDB ratings | the theme's width, its own height: `"auto"` |
| `favorite` | `page`, `panel` | the button that adds the game to the favourites or takes it out | the theme's |
| `completion` | `page`, `panel` | the game's completion status, to pick another | the theme's height, its own width: `"auto"` |
| `extras` | `page`, `panel` | what Lodestar's own game page shows and the theme has no place for | the theme's width, its own height: `"auto"` |
| `search` | `topbar` | the search field and, while a filter or grouping is on whose own control doesn't show, its chips, all inside the size the theme gives the slot | the theme's |
| `menu` | `topbar`, `strip` | the button of Lodestar's menu (☰) | the theme's |
| `main_items` | `topbar` | the rest of Lodestar's top bar: the views, Group, Sort, Show, a random game, the gamer card's level (while it shows in the top bar), the sidebar, the details panel, and its More button with what has no room | the theme's height, its own width: `"auto"` |
| `filters_toggle` | `topbar` | the button that opens and closes the filter panel | the theme's |
| `progress` | `topbar` | what is going on: a running game, a library scan, metadata or artwork being downloaded | the theme's |
| `zoom` | `topbar` | the slider for the size of the covers | the theme's |
| `strip_items` | `strip` | Library, Statistics, Add-ons and Settings | the theme's |
| `cover` | `tile` | the game's cover, or Lodestar's stand-in for a game without one | the theme's |
| `badges` | `tile`, `row` | Lodestar's marks for the game, such as running, not installed or a favourite | the theme's |

## Actions

`action` is what a click on the element does: one action, or a list run in order, `["select", "play"]`. The
pointer turns into a hand over an element with an action. Tab moves the keyboard's focus from one to the next,
Lodestar outlines the one that has it, and Enter or Space clicks it. Tab passes over an element that is scrolled
out of view.

| Action | Does |
|---|---|
| `play` | what Lodestar's Play button does, as the game's state says: Play, Install or Stop. For a paused game that is Stop; it never resumes one |
| `more`, `edit` | the game's menu, the Edit dialog |
| `select` | selects the tile's or row's game |
| `favorite` | adds the game to the favourites or takes it out |
| `install_folder` | opens the game's install folder |
| `menu`, `search`, `filters`, `random` | Lodestar's menu, the search field, the filter panel, a game picked at random |
| `open:library`, `open:stats`, `open:addons`, `open:settings` | that part of the window |
| `view:grid`, `view:list`, `view:details` | that way of showing the library |
| `filter:<field>` | filters the library by the game's own value of `<field>`, as clicking it on the game page does |
| `filter:<field>:<value>` | filters by `<value>`, such as `filter:genre:{each}` in a box repeated over `{game.genres}` |
| `link:<address>` | opens an `http://` or `https://` address in the browser |
| `set:var.<name>=<value>` | sets one of the part's variables |
| `toggle:var.<name>` | turns a true or false variable the other way |

The fields `filter:` takes are `genre`, `platform`, `developer`, `publisher`, `tag`, `source`, `year`,
`completion`, `score`, `playtime`, `size`, `feature` and `timetobeat`. Holding Ctrl or Shift adds to the filter.
A value written with something in braces that comes out empty filters by nothing: `filter:developer:{game.publisher}`
leaves the filter alone for a game without a publisher.

A `link:` is the element's only action. Its address is written out, at most 2,048 characters, with no values in
braces, except `link:{each.url}` in a box repeated over `{game.links}`, which opens that link. Resting the
pointer on a link shows where it goes.

An action in a tile, list row or group header acts on that item's game without selecting it; `["select",
"play"]` does both. An action controller mode has but the desktop hasn't (`details`, `back` …), one a later
version runs, or a `link:` that breaks these rules leaves the element unclickable, and the Check page names it.

`tooltip = "…"` shows its text while the pointer rests on the element, its values in braces filled in.

A `slot` takes neither: Lodestar's control has its own action and tip.

## States

`states` changes how an element looks while a condition holds:

```toml
{ type = "rect", color = "#303030", action = "play", states = [
    { when = "{self.hovered}", set = { color = "#404040" } },
    { when = "{self.pressed}", set = { color = "#202020" } },
] }
```

`when` is a condition, as `visible_if` reads one; while it holds, the keys of `set` are laid over the element's
own, later states over earlier ones. A state without `when` never applies. An element has at most 16 states.

- `{self.hovered}` holds while the pointer is on the element; on a box, while it is on anything inside it. A
  popup over the element takes it away.
- `{self.pressed}` holds while the main mouse button is down on an element with an action, for as long as
  letting go would still click it: not after a long press, or once the pointer has moved away.
- `{self.active}` holds while the element's `active_if` condition does: a tab that is the shown one.
- `{item.hovered}` and `{item.selected}` say the same of a tile, list row or group header.

`{self.…}` also works in what the element itself shows, such as its text, but the text is measured as if it were empty:
give such a text a `width` and a `height`. In its `visible_if` and `hidden_if` it is always empty. To show an element
only while a condition holds, have a state set `visible`, or an `opacity` other than the element's own: with
`opacity = 0` it is not drawn, can't be clicked, and leaves its place empty. On a box, `opacity` fades everything in
it.

A hover or press look never takes a click: whatever is under the element still gets it. A state can't change
`type`, `id`, `children`, `item_elements`, `repeat`, `rows`, `action`, `visible_if`, `hidden_if`,
`transitions`, `states` or `active_if`, nor yet a box's own arrangement (`layout`, `direction`, `gap`,
`row_sizes`, `column_sizes`, `order`, `clip`, `modal`), `z` or `tooltip`; the Check page names a state that
tries, and one that sets a key the element hasn't got. A state that changes where an element goes or how big
it is (`pos`, `size`, `width`, `height`, `min`, `max`, `margin`, `padding`, `dock`, `cell`, `halign`,
`valign`, `visible`) lays the part out again while it holds, and so does one that changes a text's words or
font, or a picture's file, unless the element has both a `width` and a `height`. Elements are clicked where
they are drawn, except that the pointer finds everything where it is without the states that read
`{self.hovered}` or `{self.pressed}`: growing under the pointer doesn't make an element flicker. In a tile,
list row or group header those keys stay as they are.

Lodestar makes the looks for the pointer ahead, so that they show at once, up to 1,000 in one part. An element with one
state that reads `{self.hovered}`, `{self.pressed}` or `{item.hovered}` has one such look, with two it has three (each
alone, and both together), with three seven, and with four or more fifteen. Every copy a `repeat` makes counts; the
elements of a tile, list row or group header count once, however many of them the window shows. A state that only
moves, resizes or hides its element doesn't count. Looks with very long texts or lists of pictures stop sooner. Nothing
is left out past that: a look is then made the first time the pointer needs it, and kept. The creator's Check page says
when a part goes over. To stay under the limit, repeat fewer elements, give fewer of them such states, or give the look
to the box around them instead of to each one.

## Variables

A part can keep values of its own while its theme is shown, for tabs and sections that open and close:

```toml
[desktop.views.page]
vars = { tab = 1, more = false }

[[desktop.views.page.elements]]
type = "text"
text = "About"
style = { color = "#a0a0a0" }
action = "set:var.tab=1"
active_if = "{var.tab} == 1"
states = [{ when = "{self.active}", set = { style = { color = "#ffffff" } } }]
```

A variable holds `true` or `false`, a number or a text; `{var.<name>}` reads it, `set:` and `toggle:` change it.
It keeps its kind: `set:` with a value of another kind changes nothing, and an empty value sets a true or false
variable to false. In a list of actions each reads the variables as the ones before it left them.
A box with `visible_if = "{var.tab} == 1"` is the first tab's page: while another tab is shown it takes no room
and nothing in it can be clicked. Variables keep their values from game to game and start again when another
theme is shown. The tiles share one set of variables, and so do the list rows and the group headers: `toggle:` in
one tile changes them all. A name uses letters, digits, `_` and `-`, and a part has at most 64 variables.
