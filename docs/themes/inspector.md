# The settings panel

The theme creator's settings panel (on the right of the Layout page) shows the settings of the selected element,
or, with nothing selected, the theme's own. Every row comes from one list Lodestar keeps of every key a theme can
hold, with its label, help, unit, range and default, so every key of the theme file can be changed in the panel
and none needs the Theme file page. Keys are described in [THEMES.md](../../THEMES.md); [keys.md](keys.md) has
the keys that take more than one form.

## The header

* **The element's name and kind**, with *Duplicate*, the bin, and **⋯**: *Copy as TOML*, *Paste over this
  element*, *Open every group*, *Close every group*, *Undo everything this layer sets on this element* and *Back
  to the kind's defaults* (in the whole theme only; it keeps the name, the id and the parts inside).
* **Where it sits**: the screen, then each element it is inside. Click one to select it.
* **How much it sets**: "19 of 50 set" counts the settings the element sets (those saving writes) of those that
  do something where it sits. Click it to open every group and show every setting; click it again to go back.
* **Changes go to**: while a variant, screen shape or console look is edited, a line says which and how many
  settings it changes on this element.
* **Find a setting** (Ctrl+F): finds a setting by its label, what its help says, its key in the file
  (`item_text_style.font_size`), its group, the words of its choices, or the value it holds (`#69a2ff`,
  `@accent`). A setting found by the words of its help shows its help under it, and one found by its key shows
  the key. Settings this element doesn't use are listed dim, with the reason; the foot counts both, and a line
  offers what the search finds in the theme's own settings. Escape clears the search, and a second Escape leaves
  it.
* **pixels at 1920 × 1080 — show shares instead**: lengths read in pixels of the preview's screen shape
  (a 16:10 screen is 1728 × 1080). The file holds shares of the screen (across: of its width; anything else: of
  its height), and only shares are written: 192 px across on a 16:9 screen is `0.1`. A number typed in pixels
  comes back as typed. Inside a box or over a list's items lengths read as % of the box or item.

## The rows

Rows come in groups, always in this order: the kind's own settings (*Carousel*, *Text* …), *Items* (lists),
*Look*, *Place*, *When it shows*, *Motion*, *Does something* (desktop parts) and *Kept from the file*. A group
opens by itself when the element sets something in it; open or close it by its heading, and the panel remembers.

At first a group shows the settings the element sets and the ones themes set most often for its kind;
**All settings (N more)** shows the rest, and stays on for that kind while the creator is open. Searching shows
every setting that matches.

* A row whose key isn't set is drawn dim and shows what is in force. Where being unset means "none" (no shadow,
  no border) it says so, and **＋** sets it, starting from what it showed.
* A setting that does nothing where the element is, or with its other settings, is greyed with the reason under
  it ("Only used when Runs is …"). One that does nothing at all for this kind isn't drawn.
* A number held to a range says so when a value past it is typed ("The most is 50, so 50 is used.").
* Tables (a style, a border, the four moments of *Motion*) fold open under their row, saying how much of them is
  set while closed. A key with four values (sides, corners) shows one number while all four are the same.
* A colour or a length that follows a palette name shows the name; **Link to a palette number** (▾) and the
  palette menu of a colour link one, and the reset beside it unlinks it.

### A setting's menu

Click a setting's name (either mouse button) for its key in the file (click it to copy), its help and range,
where its value comes from, and how to take it back. For a key with a short and a long form (one number or
four, one colour or a gradient), the menu switches between them; a switch that would lose something asks first.

### Layers

A variant, a screen shape, a console look and a colour scheme each lay their changes over the theme. While one
of them is edited (*Changes go to* above the preview), a filled dot marks the settings it sets here, with "set
by …" under the row; a hollow dot marks a setting another layer wins on, with "… wins here". The reset at the
row's right end does what fits: takes out what this layer sets, sets the whole theme's value back to the default,
unlinks a palette name, or goes to the layer that wins (and back to this row) to change it there. *Where this
comes from…* in the menu lists every layer that sets the value, in the order they are laid.

### What the file holds that Lodestar can't use

A value Lodestar can't read (`opacity = "half"`) is kept in the file as it is. Its row is marked △, shows the
value in use in its own unit, and says why under it ("“half” isn't a number. 100 % is used until it is changed
here"); changing the setting, or *Use the default*, replaces it. Keys Lodestar has no setting for are listed
under *Kept from the file* as their TOML, and can be changed or taken out there. Both are saved back as they
were until they are changed. The foot says how many problems the element has, and **Show** scrolls to the first;
the Check page's *Show* goes straight to the row.

## The theme's own settings

With nothing selected, the panel lists the theme's own sections: details, palette, fonts, the desktop window,
sounds, music, colour schemes and console pictures, each saying how much it sets. Click one to open its rows;
◀ goes back. A search here lists first the elements of the screen shown whose settings it finds; click one to
select it with the search kept. The theme's id, format and the Lodestar it was made with are shown but can't be changed here.
A row the theme sets says "Set by the theme itself" in its menu, and its reset takes the value out of the file,
so the default shows again.

The desktop window's settings show on the desktop, once saved, when the theme is the desktop theme (Settings ▸
Appearance ▸ Desktop theme); the preview shows controller screens only, and the section says which theme the
desktop uses when it is another. Each part of the desktop window drawn from elements (`[desktop.views.*]`) is
edited as its TOML for now. *Window corners*, listed with the window's other corners, is the frame's inset corners
(`frame.inset.corner_radius`); Lodestar doesn't draw the window's frame yet, so it and the *Frame* rows say so
under them, and what they set is kept in the theme.

## Saving

Saving writes the file in today's format. A theme made for an older Lodestar says so, once, until it is saved.
When the theme uses a key newer than the first Lodestar that read its format, saving writes `needs` in `[theme]`
with the version that key needs. So do a condition with brackets, `contains` or `in`, or with `&&` or `||` in quotes,
and a text with one item of a list (`{game.genres[0]}`): they need 0.18.11. A `needs` you wrote that is newer is kept.

## Settings that were only in the theme file

These keys had no place in the creator before the settings panel, and now have a row each.

* **Every element:** `id`, `rotation_origin`, `selected_radius`, `selected_glow`, `uninstalled_scrim`,
  `caption_background`; inside a box: `dock`, `cell`, `width`, `height`, `min`, `max`, `halign`, `valign`,
  `inherit_corners`. `action`, `tooltip`, `states` and `active_if` do something in the desktop window's parts
  only, and are edited in the part's TOML for now.
* **Picture:** `fallback_style`, `shadow`. **Shape:** `shadow`.
* **Carousel:** `wheel_origin`, `wheel_align`, `cross_offset`, `items_around`, `item_tint`, `selected_margins`.
* **Grid:** `tiles` and the thirteen keys inside it.
* **Text list:** `selector_offset`, `selected_background`, `selected_background_margins`.
* **Cover rows:** `item_text`, `item_text_style`.
* **Badges:** `column`, `lines`, `badge_gap`, `icons`.
* **Stack:** `border_color`, `border_width`, `max_width`, `shadow`.
* **Button hints:** `entry_spacing`, `label_spacing`, `button_scale`, `glyphs`.
* **Slot:** `slot`.
* **Box and scroll box:** `layout`, `row_sizes`, `column_sizes`, `direction`, `gap`, `background`,
  `border_color`, `border_width`, `shadow`, `clip`, `repeat`, `order`, `modal`.
* **Inside shared tables:** a text style's `based_on`; a moment of motion's `replay`.
* **`[theme]`:** `origin`, `controller_mode`. **`[palette]`:** names of the theme's own.
* **`[desktop]`:** all of it: `background_image`, `background_image_details_only`, `background_image_opacity`,
  `background_dim`, `background_dim_color`, `background_image_masks`, `background_image_layers`,
  `background_image_below_bar`, `background_picture_over_art`, `panel_opacity`, `see_through_panels`,
  `control_radius`, `window_radius`, `cover_radius`, `cover_gap`, `cover_title`, `tile_fill`, `caption_fill`,
  `list_fill`, `card_fill`, `card_border`, `card_radius`, `rows`, `selection_border`, `hover_darken`,
  `window_gradient`, `sidebar_fill`, `topbar_fill`, `details_fill`, `background_picture`,
  `details_background_dim`, `details_background_fade`, `font_scale`, `frame`, `controls` and `views`.
