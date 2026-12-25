# How boxes lay out

A desktop part view (`[desktop.views.<part>]`, see [desktop.md](desktop.md)) is built from boxes: a `box`
arranges its children, a `scroll` is a box whose content scrolls, and a `slot` marks where Lodestar draws one of
its own controls. This page says how Lodestar sizes and places them. Every length is in points.

Lodestar reads and lays these views out, but the desktop window doesn't draw part views yet: what is written
here is what they will look like once it does.

## The part itself

A part's own elements sit on top of each other in the part's area, as children of an `overlay` box that fills
it. Each one stretches over the whole part unless it sets a `width`, a `height`, a `halign` or a `valign`.
`pos` and `size` count only inside a `canvas` box, here as anywhere else.

## Sizes

An element's `width` and `height`, and each entry of a grid's `row_sizes` and `column_sizes`, is one of:

| Size | Means |
|---|---|
| a number | that many points |
| `"auto"` | as big as its content |
| `"*"`, `"2*"` | a share of the room that is left: `"2*"` takes twice what `"*"` takes |
| `"@gap"` | the number the `[palette]` entry `gap` holds |
| `"{ui.…}"` | a setting, read as one of the sizes above |

An element without a `width` or `height` takes the room its place gives it, or, with an alignment, as much as
its content needs. A grid without `row_sizes` has one row that takes all the room, and likewise for its columns.
A size Lodestar can't read is laid out as `"auto"`, as if it weren't set: a negative number, a word such as
`"3x"`, a `[palette]` name the palette hasn't got or that holds a colour, and any binding other than one whole
`{ui.…}` setting. The creator's Check page names such a palette name. A length or share past a million (sizes,
gaps, padding, margins, a canvas child's `pos` and `size`) counts as a million.

`min = [width, height]` and `max = [width, height]` hold an element between two sizes; where both apply, `min`
wins. An element that would stretch but is stopped by its `max` or its own size is centred in its place.
A track can be a table with limits: `{ size = "*", min = 200, max = 600 }`.

## Layouts

`layout` says how a box arranges its children (`stack` when it is left out). `gap` is the room between them.

- **`stack`**: one line along `direction` (`"vertical"` when it is left out, or `"horizontal"`). The gap goes
  between the children it places, not before the first, after the last or next to one that takes no space.
- **`wrap`**: lines along `direction` that start again where the next child won't fit, `gap` apart both ways
  (none at the end of a line).
- **`grid`**: rows and columns, with `gap` between the tracks. Each child's `cell = [row, column, row span,
  column span]` places it; entries left out are 0, 0, 1 and 1, so a child without a `cell` is in the first row
  and column. A cell past the last track goes in the last one.
- **`dock`**: each child pinned to an edge with `dock = "top"`, `"bottom"`, `"left"` or `"right"`, in file order,
  and the child with `dock = "fill"` takes what is left, wherever it is in the file (of two, the last; the other
  is pinned left). When no child says `fill` the last child takes the rest, even one that takes no space: then
  the rest stays empty. A child that names no edge is pinned left.
- **`overlay`**: on top of each other.
- **`canvas`**: each child at its `pos`, in points from the box's inner edge (inside its padding and border), as
  big as its `size` where it has no `width` or `height`.
- **`viewbox`**: one child laid out at its own size, then scaled to fit the box with all it draws: text,
  borders, corners and shadows, of the boxes in it as of everything else. The viewbox's own look isn't scaled.

In a grid, `share` lines tracks up across the part: every track with `share = "label"` in any grid of the part
takes the size of the widest of them, so the label columns of separate rows of facts line up. A grid inside a
`viewbox` takes that size before the viewbox scales it, so on screen its track is scaled with the rest of it and
lines up only with tracks scaled the same.

```toml
[[desktop.views.panel.elements.children]]
type = "box"
layout = "grid"
column_sizes = [{ size = "auto", share = "label" }, "*"]
```

## What takes no space

In the page, the panel, the top bar, the strip and the backdrop, an element takes no space when it has
`visible = false`, when its `visible_if` says no or its `hidden_if` says yes, when it is a text that comes out
empty, or when it is a picture with no file (unless something shows in its place: a `placeholder` while a game
is shown, or a `fallback_text` that doesn't come out empty). Its neighbours close up, gaps included. To keep the
space anyway, give the element a fixed `width` and `height`: it then shows nothing where it would have been.

A picture with no file has no size of its own, so its stand-in shows only where the picture is given room: a
`height` in a stack that runs down the page, a `width` in one that runs across, a grid cell whose row and column
aren't `"auto"`, or the rest of a dock. A placeholder needs 2 points each way and a fallback text 8; with less,
the picture takes no space either. Where its going leaves another such picture short of room (one stretched to
the height of a row that only the first held open, say), that one goes too, and so on, up to 8 times over. A
picture taken out stays out, even where the others' going would have left it room.

`opacity` never takes an element out. An element faded to 0 keeps its space, so fading one in or out never moves
the others.

## Tiles, list rows and group headers

A tile, a list row or a group header is drawn once for every game, and one layout serves them all, so a game's
data never changes where things go:

- Only `visible = false` takes an element out. `visible_if` and `hidden_if` are checked when it is drawn: an
  element they hide keeps its space and draws nothing (a favourite star keeps its corner on every tile).
- An empty text or a missing picture keeps its space.
- A text with a binding in it, such as `{game.name}`, is as tall as its lines (`max_lines`, else one) whatever it
  says, and as wide as the room it is given; a longer value is cut with "…". Wherever it isn't stretched across
  its place (in a horizontal stack, a wrap, a left or right dock edge, an `"auto"` column or a canvas without
  `size`, or with a `halign` other than `"stretch"`) it is given no width of its own, so give it a `width`.
- A clock is measured with the time it shows when the tile is laid out; give it a `width` so that a wider time
  later on isn't cut.
- A picture takes the room its `width`, `height` or place gives it; it never sizes itself.
- A `repeat` box keeps its own size and lays out no copies, and `order` is left as the file has it.

## Repeat and order

`repeat = "{…}"` lays a box's children out once for each item of its value: `{game.genres}` once for each
genre, `{game.links}` once for each link. A value that isn't a list is one item when it has something in it,
and none when it is empty. Inside the box, `{each}` is the item and `{each.index}` its place from 0; an item of
`{game.links}` also has `{each.name}` and `{each.url}`. Each copy is clicked, hovered and drawn on its own.
A repeated box lays out at most 500 copies, and a part at most 5,000 elements with its copies counted. A part that
reads very long texts or lists for each copy is cut off too; [loading.md](loading.md) has all the limits.

`order` names the ids of a box's children to lay out first, in that order; the others follow as the file has
them. A value names one id, whole, even one that names a list such as `{game.tags}`: that child goes first, and
`"b, a"` names a child whose id is `b, a`. The children are still drawn in file order (and by `z`), whatever
order they are laid out in.

## Looks, clip and scroll

A box draws, in this order: its `shadow`, its `background` (a colour or a gradient) with its `corner_radius`,
its border (`border_color` with `border_width`; sides of different widths are drawn as a strip each, with square
corners), then its children. Within a box, children are drawn in file order, then by `z`.

`opacity` on a box fades it and everything in it. `clip = true` cuts everything in the box at its edge, as a
rectangle (rounded corners don't cut).

An element that isn't a box is drawn as long as it has half a pixel or more each way, so a line half a point
thick shows at a UI scale of 1 or more, and a line one point thick shows in a `viewbox` down to half its size.
With less it draws nothing, though it keeps its place.

A `scroll` lays its content out at its full length along its `direction` and always cuts it at its edge. The
mouse wheel scrolls the innermost scroll box under the pointer, as far as its content reaches; one at its end,
or whose content fits, leaves the wheel to the box around it. One that scrolls sideways takes the wheel's turns
that way too. Only the content moves: a bar beside the box (another dock edge, another grid row) stays where it is,
and so do Lodestar's controls outside it, while slots inside move with the content and are cut at the box's
edge. Each game starts at the top. Pages of tabs inside one scroll box share how far it is scrolled, and a page
shorter than that shows its end. In a tile, list row or group header a scroll box shows its content from the
start.

## Slots

A `slot` is a place for one of Lodestar's own controls (`slot = "play"`, `"search"` …). It takes the size its
`width`, `height` and place give it. Whatever the part draws above it (a later element, a higher `z`) is drawn
over the control; whatever comes before it, under. A click goes to the topmost of them that does something when
clicked, so one on decoration drawn over a control still reaches the control.

A `width` or `height` of `"auto"` is as long as Lodestar's control comes out, and the part is laid out again
when that changes. A control whose size changes with the room it gets (a text that wraps) is held at the largest
size it came out at after two changes, and grows a few times at most, until the part's size, the game or the
part's variables change. Tiles share one size for each slot, the largest any of them needed, and so do list rows
and group headers.

## Text

Text in a box is measured with its font, size, letter spacing, line spacing, case and alignment, as it is drawn,
so a text sized to its content is drawn on the lines it was measured on, without a "…" it wasn't measured with.
Its padding works as it does everywhere: the left padding on both sides, the top padding above and below.

A `chips` text is measured as the row of pills it draws, with the padding inside each pill, and takes no space
when every part comes out empty. Where a text would wrap, a row longer than its room draws the pills that fit and
leaves the rest out. In a horizontal stack it takes its whole length, as a text does, and can run past a narrower
box: give it a `width` to keep it to the pills that fit, or give the box `clip = true` to cut it at the edge.
