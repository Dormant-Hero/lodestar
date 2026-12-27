# Values and conditions

How Lodestar reads the text of a theme: values in braces (`{game.name}`), `chips` texts, and the conditions of
`visible_if` and `hidden_if`. The values themselves are listed in [THEMES.md](../../THEMES.md#values).

## Values in braces

Any text, picture path or condition can hold values in braces. Lodestar fills each one in for the game or
collection being drawn; text outside the braces stays as it is.

```toml
text = "{game.name} ({game.year})"
path = ["covers/{game.sourcekey}.png", "{art.cover}"]
```

- A value Lodestar doesn't know, or one a game doesn't have, is empty: `"{game.year}"` shows nothing for a
  game without a year. The theme creator's Check page names values Lodestar doesn't know.
- Spaces inside the braces are ignored: `{ game.name }` is `{game.name}`.
- A `{` that no `}` closes is plain text, and so is everything after it.
- A list value (`{game.genres}`, `{game.genre}`, `{game.tags}`) reads as its items joined by commas
  ("Puzzle, FPS"). `{game.genres[0]}` is its first item, `{game.genres[1]}` the second, and so on; past the end
  it is empty. Any other value is a list of one item, so `{game.name[0]}` is the name.
- In a picture path a list value gives its first item, so `covers/{game.genres}.png` names `covers/Puzzle.png`.
- A picture entry that is only a game's or a collection's picture, written without spaces (`{art.cover}`,
  `{collection.hero}`, `{collection.art.card}`, `{game.consoleart.mark}`), is used where Lodestar keeps it; any
  other path names a file of the theme's folder.

## Values of the desktop parts

The parts of the desktop window ([desktop.md](desktop.md)) read a few values more:

| Group | Values |
|---|---|
| Game | `game.notes`, `game.series`, `game.version`, `game.region`, `game.agerating`, `game.installdir`, `game.releasedate`, `game.modified`, and the lists `game.features` and `game.links` (the links by name) |
| Game art | `art.sourceicon`: the icon of the add-on the game comes from (empty for the stores Lodestar reads itself, which have none in its list); `art.platformicon`: the outline of the game's console, in white, so give the picture a `tint` where the background is light (empty for a PC game) |
| Settings | `ui.show_names` and `ui.background_image` (true while the window shows names under covers and the game's background), `ui.cover_width` and `ui.cover_height` (the cover size, in points: `width = "{ui.cover_width}"`) |
| Item | in a tile, list row or group header: `item.hovered`, `item.selected`, `item.index` (from 0), `item.first`, `item.last`, `item.alt` (every other one) |
| Element | `self.hovered`, `self.pressed`, `self.active` (desktop.md, "States") |
| Variables | `var.<name>`, the part's own (desktop.md, "Variables") |
| Repeat | in a repeated box: `each` (the item), `each.index`, and for a link `each.name` and `each.url` ([boxes.md](boxes.md)) |

## Chips

A `text` element with `chips = true` draws each part of its text as a pill. A `|` outside the braces separates
the parts; a part that comes out empty is left out, and a value that gives several (`{game.genrelist}`) gives one
pill each.

```toml
chips = true
text = "{game.year} | {game.genrelist} | {game.controllershort}"
```

Parts with a controller, Steam Deck or ProtonDB value get a small icon in front, and achievements a bar
underneath. In other text a `|` is just a character.

## Conditions

`visible_if` shows an element only while its condition holds, `hidden_if` hides it while it holds. Both apply to
every element, also inside stacks and item templates.

```toml
visible_if = "{art.logo}"                                    # holds when not empty
hidden_if  = "!{game.installed}"                             # ! turns it around
visible_if = "{game.playcount} > 3 && {game.favorite}"
visible_if = "({game.installed} || {game.favorite}) && !{art.logo}"
visible_if = "{game.genres} contains RPG"
visible_if = "{game.sourcekey} in [steam, gog, epic]"
```

- **A value on its own** holds when it isn't empty. Flags such as `{game.favorite}` read "true" or nothing.
  `!` in front turns it around.
- **Comparisons:** `==`, `!=`, `<`, `<=`, `>`, `>=`. Two numbers compare as numbers (`2 == 2.0`); other text
  compares ignoring the case of A to Z (`É` and `é` differ). Against `true` or `false`, `==` and `!=` compare
  whether the value holds, so `{game.installed} == false` holds for a game that isn't installed. `<`, `<=`, `>`
  and `>=` hold only between numbers.
- **`contains`:** on a list value, holds when one of its items equals the text after it (as `==` compares); on
  any other value, when the value contains that text, ignoring the case of A to Z.
- **`in`:** holds when the value equals one of the items in the brackets, as `==` compares. Separate the items
  with commas. A list value is compared whole, as its items joined by commas, so
  `{game.genres} in [Puzzle, RPG]` doesn't hold for a game with both genres; to test for one genre or tag, use
  `contains`.
- **`&&` and `||`:** `&&` (and) binds tighter than `||` (or), so `a || b && c` is `a || (b && c)`.
- **Brackets** group parts: `(a || b) && c`. `!(…)` turns a whole group around.

`contains` and `in` are written in lower case, between spaces, right after one value in braces:
`{game.genres} contains RPG`. Written any other way they are plain text.

### Quotes

A side may be put in quotes, `"…"` or `'…'`, from its first character to its end. Quoted text may hold `&&`,
`||`, operators, brackets and commas, and values in braces still fill in:

```toml
visible_if = "{game.name} == 'Mario && Luigi'"
visible_if = "{game.sourcekey} in ['steam', 'gog']"
```

Any other quote is an ordinary character, so `{game.name} == Baldur's Gate` needs none. Outside quotes, `&&` and
`||` always split a condition, even inside braces.

### Mistakes

- `!` before a comparison is part of the text, not "not": `!{game.name} == Portal` compares the name with a
  "!" in front with "Portal". Write `{game.name} != Portal`, or `!({game.playcount} > 3)` for the other
  operators. The theme creator's Check page points these out.
- A condition with a bracket that isn't closed, brackets nested more than 32 deep, or anything but `&&` or `||`
  after a closing bracket can't be read: it counts as false, so a `visible_if` element never shows and a
  `hidden_if` element never hides. The Check page names the element and the reason.
- A condition may be at most 4 KB long; a longer one isn't read at all (the element is drawn as if it had
  none).
