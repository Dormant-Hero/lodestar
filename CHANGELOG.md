# Lodestar changelog

## 0.18.32 — 1 January 2027

### Favourites, collections and play time on both PCs (experimental)
- **Two of your PCs can share favourites and collections**, with notes, tags, scores, completion status and play time.
  Turn it on at both: Settings → Share between PCs → "Share favourites and collections with …". It is off at first.
  - What each PC has is put together first, so nothing is lost. After that, the later change counts, on either PC.
  - The first time, a message says what came, with Undo. For a week there is an Undo button beside the switch too.
  - Play time adds up what you played on each PC, and the game's page shows both: "20h 0m here, 12h 10m on Desktop". For
    Steam, Epic, GOG, Amazon and Lutris games and those of add-ons, the larger number counts, as these can share their play time online.
  - The Statistics page still counts what you played on this PC.
  - Games you hide are left out. Deleting a whole collection only deletes it on that PC.
  - When you remove a PC, you can keep the hours you played there.
  - This has only been tried with made-up games so far, so it still needs testing.

### The stores' own apps (experimental)
- **Lodestar can set up Battle.net, EA app, Ubisoft Connect and Rockstar's launcher for you**: Settings → Libraries → More
  stores → "Set up…", also in controller mode. Lodestar gets the store's own installer from the store, checks that it is
  the store's, and runs it with the Proton you have. You sign in in the store's own window, and Lodestar never sees your
  password. Nothing is loaded until you say yes, and Cancel removes what was made.
  - One that you set up with Lutris or another launcher stays as it is, with its games. Lodestar's own comes beside it.
  - You choose the folder or drive, and the Proton. "Set up again" runs the installer once more.
  - Battle.net has been set up and signed in to this way, and it stays signed in. The other three haven't been tried that
    far yet, so they may not work.
- **A game that a store's app is downloading is in your library from the start**, as "Not installed · Downloading", with a
  button that shows the store's app. There is no Play until it is all there. What you set meanwhile, such as a favourite, stays.
  - Its page shows how far the download is, on the desktop and in controller mode, and says when it was paused or stopped.
    Where a store doesn't say how big the game is, you see how much is there so far.
  - This has only been tried with made-up downloads so far, and is made for Battle.net and the EA app first. When in
    doubt, the store's app is right.

### Fixes
- After a Battle.net game, Battle.net could come back right after Lodestar closed it, and then stay open. It stays closed now.
- An EA game that the EA app is still downloading no longer shows as installed.

## 0.18.31 — 31 December 2026

### Your other PC's games in your library (experimental)
- **Games that only your other PC has are now in your library too**, with the games that aren't installed. Each says which
  PC has it, such as "On Desktop", and has a button to copy it from there.
  - On the PC that has the games, allow it first: Settings → Share between PCs → "Let … copy games from this PC".
    Only games that can be copied are shown. "Is one missing?" beside the filter "Your other PCs" opens the list of all of them, with the reason.
  - If one of your PCs already lets this one copy games, its games show up after this update. Settings → Share between PCs →
    "Show …'s games in my library" turns that off.
  - They follow your Show filter like any other game. They are never in Recently added, Continue Playing or a random pick. A
    game that both PCs have is listed once.
  - One question comes before a copy, with what you chose last time already set. The game's page and its picture show how far
    the copy is, and you can pause or cancel it there. The bar at the bottom says it too, and a click on it shows all
    copies. Copies wait while you play.
  - Once it is copied, the game keeps what you gave it before: favourite, collections, tags and pictures.
  - Tick "Get its saves too" to get its saves with it, when saves go between the two PCs. For a Windows game, Lodestar makes the game's Windows folder first,
    and Proton may download its runtime for that.
  - When the other PC is off, its games stay listed and the button says that it isn't connected.
  - If you don't want them, right-click "Your other PCs" in the sidebar → Hide these games, or turn off that switch. They go
    at once, and what you gave them is there again when you turn it back on.
  - This has only been tried with made-up games so far, so it still needs testing.

### Copying games between your PCs (experimental)
- **Linux games can be copied from one of your PCs to the other too.** On the PC that has the games, turn on "Also PC
  games" for the other PC: Settings → Share between PCs. It is a switch of its own and off at first. It works for games you
  added yourself and for Linux games of Lutris that are in a folder of their own.
  - Before you copy one, the page names its programs, the files that stay behind and why, and what may be a save. A game
    may not start without the files that stay.
  - Files that may hold a login stay on their PC. Lodestar looks for logins in names and settings files, but can't see one
    that a game hides elsewhere.
  - The game goes into a folder of its own in Games in your home folder, or where you choose. Nothing starts until you press
    Play.
  - This has only been tried with made-up games so far, so it still needs testing.
- **Windows games can be copied too**, with the same switch. It works for games you added yourself and for games of Lutris,
  Faugus and Bottles that are in a folder of their own.
  - They start with a Proton that is on your PC: the newest, or the one you pick before the copy. Each gets a new Windows
    folder of its own. If you have no Proton yet, you can copy the game first and install one later.
  - A game that an installer put inside a Wine or Proton folder can be copied too. Only the game's own folder is, never the
    rest of that Windows folder, such as its registry and your documents there. When a store's launcher is in there as well,
    install the game on this PC instead.
  - A game may not start if its installer set up something outside its folder, such as in the Windows registry. Install it on
    this PC then.
  - Tick "Get its saves too" to get its saves with it. If you get them later instead, start the game once and close it first.
  - This has only been tried with made-up games so far, so it still needs testing.
- Games from other stores and Java games can't be copied yet.

### Saves between your PCs (experimental)
- **Settings → Share between PCs is tidier.** Each paired PC is one row that says how it is set up and whether something
  there needs you. Open it for its saves, its games, and to remove it. Pairing another PC is behind one button. In
  controller mode each PC has a menu of its own with the same groups.
- **Two PCs with the same name**, such as two new installs, are pointed out there, with where to change the name.
- **You choose for each paired PC whether saves go between the two**: Off, When I ask, or By themselves. It is in Settings →
  Share between PCs. With Off, nothing of it is shown and that PC gets no saves from here. PCs you paired before keep doing
  what they did, and a newly paired one starts with Off.
- **"Sync with" shows which PC has the latest saves** before anything is replaced. It is in a game's Saves menu, and takes
  the place of the buttons for getting and sending saves. A card says when the saves last changed on each PC, and you get
  them, send them, or leave everything as it is. For all games at once there is "Sync all games" in Settings → Share
  between PCs: it counts what is newer where and names the games, and one click gets and sends the clear ones. The other PC
  may ask before it takes them. Untick a game to leave it as it is. Games played on both PCs are left for you.
- **The game's page says when another PC has newer saves**, on the save mark and in the Saves part, or that the game was
  played on both PCs. A button beside it shows both and lets you choose.
- **Saves go between your PCs with save backups off too.** Lodestar still keeps a copy of whatever a sync replaces, before it
  replaces it. The copies are in your backup folder, and Settings → Save backups lists them. To find your games' saves,
  Lodestar downloads its list of save locations, as it does for save backups. PCs whose saves waited because save backups
  were off are set to "When I ask".
  When you turn saves on for a PC and save backups are off, Lodestar asks once whether you want those too.

### The stores' own apps (experimental)
- **Open Battle.net, EA app, Ubisoft Connect and Rockstar's launcher from Lodestar**, if Lutris, Bottles, Faugus, Heroic or
  Steam set them up on your PC. They are in ☰ → Store apps, in Settings → Libraries → More stores, in a store's
  right-click menu in the sidebar, under Add game → From a store, and in controller mode under Menu → Store apps. A search
  that finds nothing leads there too. Steam, Heroic, Epic's launcher and itch are in the desktop menu as well.
- A **Store apps button for the top bar**, if you want one: Settings → Appearance → Top bar. It isn't on the bar until you
  put it there.
- **Games you install or remove in one of the Windows store apps appear in Lodestar by themselves**, usually within a minute.
  A Ubisoft game that is still downloading waits until it is there.
- Open brings a Windows store app that is running already to the front, and starts it again if it was just closing. Install
  and Uninstall bring it up too.
- **After a game, Lodestar asks the Windows store app it had opened for it to save and quit**, as Windows does when you log
  off. Before, it was often cut off after 8 seconds. This hasn't been tried with a real game yet.
- When a Windows store app doesn't start, Lodestar says why, and what you can do. When a store never starts the game you
  play, such as while it waits for you to sign in, Lodestar says so too.
- This still needs testing. Opening was tried with the real Battle.net, EA app and Ubisoft Connect, and a game installed and
  removed in Battle.net appeared and went by itself. Rockstar's launcher, and new games in the other stores, haven't been
  tried yet. Finding and starting the games of these stores works as before.

### Save backups
- **One "Saves" button on the game's page** has everything for its saves: back up now, restore the latest, all backups, and
  its save folders and choices. It shows only what makes sense for that game. A second button appears beside it only when
  something needs you, such as saves that nothing backs up by itself. The same list opens from the save mark on the page,
  from the right-click menu, and in controller mode under Options → Saves.
- **The save mark on a game's page opens that menu whatever it says**, and a small arrow on it shows that. With save backups
  off and saves going between your PCs, it says how the game stands with the other PC, such as "Newer saves on Laptop".
- **A wrong save folder is changed right where it is shown**: "Save folders and choices" now has "Add folder" below the
  folders, and "Leave out" on one you added.
- **The Save backups page is tidier.** "Restore latest" is in a game's right-click menu there, beside the big Restore saves
  you get when you pick the game, and "Open folder" is under More.
- **Remove a backup you don't need any more**, on the game's page, on the Save backups page, in Settings and in controller
  mode: open what it holds, then choose Remove this backup. Lodestar asks first, and says when it is the only backup left,
  or when other games' saves are in it too. A backup that is being restored, or that an interrupted restore still needs,
  can't be removed.
- **Move your backups to a new folder.** When you change the backup folder, Lodestar now asks whether the earlier backups
  should go there too. All of them are copied and checked first, and only then are the old ones removed. If it is
  interrupted, every backup is still in one of the two folders, and you can go on or leave the rest where it is.
- **A restore that was cut off no longer holds up all others** when its save folder was moved since and a link left in its
  place. Lodestar changes nothing then, names the folder, and says how to get your saves back from one backup.
- What a restore that was cut off left behind in a save folder is no longer backed up as one of the game's saves.
- **Memory cards**: however few backups you keep, the last backup with a game's saves on the card now stays. Before,
  the backups of a new or emptied card could push out the only ones that still had an older game's saves.
- **Restore one game from a DuckStation or Dolphin memory card (experimental)**, as you can from a PCSX2 card. Pick a game
  in a backup of a PlayStation or GameCube card, and only its saves go back. Every other game on the card stays as it is,
  and the card is backed up first. This has only been tried with made-up cards so far, so it still needs testing in
  DuckStation and Dolphin.
  - When Lodestar isn't sure of a card, such as a damaged one, it changes nothing and says why. The whole card can still
    be restored.
  - A few GameCube games' saves only work on the card they were made on. If the card there now is another one, or was
    formatted since, only the whole card can go back.

### Fixes
- **Windows games you add yourself start without umu too.** With only a Proton installed, a new game ended with an error
  because its Windows folder wasn't there yet.
- **A restore that waits for a drive no longer undoes a later one.** When a restore was cut off and one of the save folders was
  on a drive that isn't connected, Lodestar finishes it once the drive is back. Saves you restored meanwhile now stay.

## 0.18.30 — 29 December 2026

### Save backups
- **Ryujinx games (experimental)** are backed up and restored too, with the saves of every user Ryujinx knows. This has
  only been tried with made-up games so far, so it still needs testing with real ones.
  - Ryujinx keeps each save in a numbered folder. A backup goes back only while that number is still for the same game and
    user. On another PC, or after Ryujinx was set up anew, the numbers mostly differ. Lodestar says so then.
  - If you added single files of a Ryujinx save by hand before, add the save's folder instead. Lodestar says which one.
- **Play waits while saves are being put back.** If you press Play during a restore, or while saves from your other PC are
  put in place, the game starts by itself once they are all there. Before, it could start with some old and some new saves.
  A game started from a desktop shortcut waits too. When the restore takes more than two minutes and hasn't replaced
  anything yet, such as when the backup folder's drive doesn't answer, the game starts and nothing is replaced.
- **A save folder you added and took off again** no longer blocks a backup that also has others. The others go back, and
  Lodestar says what to do for that one.
- The game page now says when a save folder you added isn't backed up, and why.
- The question before a restore now names the save folders that stay as the backup has nothing of them, such as another
  account's.

### Theme creator
- **A theme variant can't take the name of another one any more.** Renaming it that way used to replace the other
  variant. Now the creator says that the name is taken.
- After you rename a variant, your next changes go to it under its new name. They used to make a second variant with the
  old name. Undo and redo keep to the right variant too, and a new variant you undid no longer comes back with the next
  change.
- Adding a font under a name that is in use no longer replaces that font. The creator says that the name is taken.

## 0.18.29 — 29 December 2026

### Copying games between your PCs (experimental)
- **Copy emulated games from one of your PCs to the other.** Settings → Share between PCs has "Games on" and your other PC's name.
  It shows what that PC has installed. Pick games, see which files would come and where they go, then copy them.
- **It is off until you allow it.** On the PC that has the games, turn on "Let it copy games" for the other PC. That page
  also shows which files the other PC asked for last.
- Copying waits while you play on either PC and goes on after a lost connection or a restart. You can pause it, or remove
  what was copied so far.
- A file that is on your PC already is never replaced. If a name is taken, the game isn't copied and Lodestar says why.
- BIOS files, keys and licences stay where they are. The page names the files that stay behind, and a game may not start
  without them.
- Steam games can be installed with Steam from the same list. Steam can take their files from your other PC by itself.
- Games from other stores and Windows games can't be copied yet.
- This has only been tried with made-up games so far, so it still needs testing.

### Save backups
- **RPCS3, Cemu and Wii games in Dolphin (experimental)** are backed up and restored too. This has only been tried with
  made-up games so far, so it still needs testing with real ones.
  - **RPCS3 and Cemu**: the saves of every user or account, together.
  - **Some PS3 games save under another edition's number.** Lodestar says so when it can't tell, and you can add the
    game's save folders yourself. Some also keep progress in the data they install, which isn't backed up.
  - **Wii U disc images (.wud and .wux)** don't say which game they are. For those you can add the save folder yourself.
- **Games kept as .chd files are backed up in more emulators (experimental).** Lodestar now reads a game's number from inside
  the file for Dreamcast games in Flycast, PlayStation games in DuckStation and PSP games in PPSSPP. This has only been tried
  with made-up files so far, so it still needs testing with real ones. Where the number still can't be read, Lodestar says
  so as before.
- When two copies of the same PS3, Wii, Wii U or Dreamcast game share a save, Lodestar tells you.
- **"Add folder…" now works for games whose saves aren't named like the game file**, for example in Azahar, Eden, shadPS4,
  Vita3K, RPCS3 and Cemu. Before, Lodestar found nothing in such a folder. The folder you choose is backed up and restored
  whole. If it may hold other games' saves too, Lodestar doesn't take it and says which folder to choose. This has only
  been tried with made-up games so far, so it still needs testing.
- When Lodestar can't tell where a game saves and you can add the saves yourself, it now says what to choose for that
  emulator, and whether with "Add folder…" or "Add file…".
- After a restore that was cut off, for example by a power cut, Lodestar now also waits for an emulator that was started by
  a script or another program before it finishes the restore.

## 0.18.28 — 29 December 2026

### Saves that go between your PCs by themselves (experimental)
- **After you play, your other PC can hear of the new saves without a click.** Turn on "Share saves by itself" for a paired PC in
  Settings → Share between PCs, on both. It is off at first. A PC that is off hears of them when it is back.
- **You decide what happens with new saves.** Lodestar tells you and you get them with a click, or you choose "Always" and they
  come once no game runs. When you played on both PCs it still asks which saves to use, also with "Always".
- **Play looks for newer saves on the other PC first**, for a second at most. If there are some, you can get them and play, or
  play without them. If that PC is off but had newer saves, or the game is still open there, Lodestar tells you before it starts.
- "Keep Lodestar running", on the same page, keeps it in the tray and starts it hidden when you log in, so saves can come and go
  while its window is closed.
- What is replaced is still backed up first. Save backups now shows how much space those copies take. When the copies for one
  game take more than 5 GB, the oldest go: its last 5 and the newest of each week always stay.
- This has only been tried with made-up games so far, so it still needs testing.

### Save backups
- **PCSX2 memory cards that are kept as folders are backed up too**, and restored like card files: one game, or the whole
  card. When you restore the whole card, saves made since that backup are taken off it. They are in the copy Lodestar makes
  of the card first.
  This is new and still needs testing with real games.
- If a folder card's backup looks only half written, for example because PCSX2 was closed while a game saved, Lodestar
  says so before you restore it.
- **Saves from many more emulators are backed up and restored (experimental).** This has only been tried with made-up games so
  far, so it still needs testing with real ones.
  - **PPSSPP, melonDS and mGBA**: each game's own saves. (melonDS and mGBA in RetroArch were already.)
  - **Dolphin (GameCube games) and DuckStation**: each game's own saves, and the memory cards that several games share. Those
    are backed up as one, like PCSX2's, and restored whole.
  - **shadPS4, Vita3K, Azahar, Lime3DS, Citra, Eden, Citron and Sudachi**: the saves of every user or profile, together.
    Lodestar names the users whose saves a restore would change. If a Vita3K user's number belongs to someone else now, it
    names both. If a user from the backup isn't in the emulator any more, nothing is restored and Lodestar says why.
  - **Snes9x, Mesen, Mednafen, ares, Mupen64Plus, RMG, gopher64, Flycast, Supermodel and MAME**: Lodestar finds the saves
    where each emulator's settings put them.
- **A GameCube save that has another file name here than in the backup** is backed up and taken away when you restore, as
  Dolphin uses only one file for a save. If a DuckStation game has a second memory card here, Lodestar tells you that
  DuckStation may go on using that one, and what to do.
- Where Lodestar can't be sure which saves are a game's, it says so and backs up nothing for it by itself. You can add the
  save folder yourself. This is so for Dreamcast games kept as .chd files and for compressed 3DS games, for example.
- When two copies of the same PSP, PS Vita, PS4, 3DS or Switch game share a save, Lodestar tells you.

### Fixes
- A damaged Switch game file could close Lodestar while it looked for games. It is passed over now.

## 0.18.27 — 28 December 2026

### Sharing between your PCs (experimental)
- **Play on one PC and continue on another: two PCs running Lodestar on your home network can share a game's saves.**
  It is off until you switch it on in Settings → Share between PCs, on both. Nothing goes over the internet and no account
  is needed. It is new and marked Experimental, so keep a copy of your own of any save you can't lose.
- **Pair two PCs once, with a six-digit code.** One shows it, you type it on the other. From then on they find each other
  at home, and what they send is encrypted. A laptop on another network doesn't share there unless you say so.
- **"Get saves" and "Send saves"**, for all games or on one game's page. Only newer saves are taken. When you played on both
  PCs, Lodestar shows both sides and asks which to use. Sent saves wait for your yes on the other PC, unless you choose
  "Always" there.
- **What is replaced is backed up first**, and you can go back to it on the Save backups page. Nothing is replaced while the
  game runs, and a connection that breaks off changes nothing. It needs save backups switched on.
- The two PCs don't have to be set up alike: a game can be in another launcher there, or a Flatpak on one and not on the
  other. A game's Windows and Linux versions keep their saves apart.
- Not shared yet: the games themselves, saves by themselves after you play, and saves on PlayStation 2 memory cards. Games
  whose store keeps the saves in its cloud, online games, settings and files that may hold a login are never sent.

### Save backups
- **PlayStation 2 saves are backed up: whole PCSX2 memory cards.** A card holds many games' saves in one file, so it has
  a place of its own under "Memory cards" on the Save backups page, with the games on it. It is backed up once after you
  played a PlayStation 2 game in PCSX2, and with "Back up all", when something on it changed. A card can have its own
  choice of when it is backed up and how long its backups are kept.
- **Restore one game from a memory card, or the whole card.** Pick a game in a card's backup and only its saves go back:
  every other game on the card stays as it is, also the same game from another country. For the whole card, Lodestar
  first names the games that changed since that backup. Either way the card as it is now is backed up first. Restoring
  several games at once leaves memory cards alone.
- A PlayStation 2 game's page says which card its saves are on. Cards that PCSX2 keeps as folders, and save states,
  aren't backed up yet.
- **Saves of games from the itch app are found.** Windows games are looked for in the one Windows folder the app uses for all
  of them, and Linux games in the folders of the itch Flatpak.
- Restoring saves right after RetroArch has closed no longer now and then says that it is still running.

### Games from itch.io
- **Windows games you installed with the itch app now start with Proton, and the app stays closed.** Each game gets a
  Windows folder of its own, as games you add yourself do. Edit → Installation shows what a game starts with and lets you
  choose the itch app, the Proton build, the folder and the program. In controller mode it is "Starts with" under
  Launch options.
- **Before such a game starts for the first time, Lodestar looks for the saves it made with the itch app.** It offers to
  copy them, and the originals stay where they are. If you have played a game and its saves can't be found or copied,
  Lodestar says so and you can stay with the itch app. If you choose Proton for a game yourself, it starts without this
  question. Saves made with Proton and with the itch app are kept apart after that.
- **If a game closes with an error soon after it starts with Proton**, Lodestar offers to use the itch app for it.
- The itch app is still used where Proton isn't installed, for games that sign in through the app, for its sandbox, and
  for games you gave a launch command there. Linux games start with the itch app as before, and so do games whose
  download is for both.
- To use the itch app for all games, turn off "Start Windows games with Proton" in Settings → Libraries → itch.io.
- Good to know: updates still come when you open the itch app. It doesn't count the time you play with Proton, Lodestar
  does. As with other games started with Proton, the game can see your home folder.

### Desktop
- The tray icon no longer stays away when the system tray appears at the very moment Lodestar starts, as it can when
  you log in.

## 0.18.26 — 27 December 2026

### Starting games
- **A game you start while Steam is still closing no longer gets lost.** After a game, Lodestar closes a Steam it
  started, which can take a while. Play now waits for that ("Waiting for Steam to finish closing…"), then starts Steam
  again for your game. You can cancel meanwhile.
- **If Steam closes before your game has started, Lodestar asks for the game once more**, also when you closed Steam
  yourself or it crashed. If that doesn't work either, it says so within seconds instead of waiting three minutes, and
  you can press Play again.
- **Lodestar no longer closes Steam while it is installing an update.** After a game, a Steam that Lodestar started and
  is set to close stays open, out of sight, until the update is in place. That keeps updates from being cut off halfway,
  and fewer are left over for the next time you play.
- **"Show Steam's window" always does something.** When Steam isn't running or has no window open, it opens Steam. "Show
  Heroic's window" also works sooner when Heroic doesn't come up.
- The same wait applies to Heroic, Battle.net, the EA app, Ubisoft Connect and the other launchers Lodestar closes after a
  game.
- **Steam's main window no longer stays in view while Steam processes a game's shaders.** On KDE it could stay up when
  Steam had just been started for the game. The "Launching…" window also stays out of sight when Steam brings it up
  again right away.
- The setting "Minimise Steam while a Steam game starts and runs" now says what to expect: on KDE Plasma 6 the windows
  Steam opens for a game normally don't appear at all. On other desktops they can still show for a moment, and Sway and
  Hyprland may keep them on the screen.

### Desktop
- **The sidebar, the game list and the details panel stay as wide as you drag them**, also after a restart. Each desktop
  theme keeps its own widths. To go back: Settings → Appearance → Themes, "Back to the usual panel widths".
- In a small window a dragged panel gives way, so that the games or the game's page keep their room.
- A panel dragged shut in one quick move opens again as wide as it was, not at its narrowest.

### Save backups
- **Backups missed while the backup folder was away are caught up on.** Play while its drive isn't connected, and the
  games you played are backed up by themselves once it is back.
- **A folder you add yourself gets its tick once Lodestar knows that it holds the game's saves**: by its files' names, or
  because they were saved while you played. Until then it is backed up all the same and says "Not sure yet that these
  are saves.", with "It's right" for when you know better. Folders you added before are judged by the same rules.
- **When you add a save folder, Lodestar says what is in it**: files that look like saves and when the newest was
  written, only settings or logs, the game's install folder, or nothing yet.
- Lodestar also looks for the backup folder once more right before it writes a backup, in case its drive was just
  unplugged.

### Themes
- **A font that takes seconds to draw no longer freezes controller mode.** Lodestar uses its own font in its place, and
  the theme creator's Check page names the file.

### Theme creator
- **The Check page finds misspelled values in more places**: a rating's star pictures, a text list's bar picture, a
  grid's tile pictures, and what a box repeats for, its order and its sizes. Each line names the setting, and Show goes
  to it, or to the part of the desktop window it is in.
- A variable (`{var.name}`) on a controller screen is no longer called a misspelled value. The Check page says that
  only parts of the desktop window have variables.
- "Now:" under a text or a picture shows one item of a list, such as `{game.genres[0]}`. It said that it was empty.
- A saved theme says that it needs Lodestar 0.18.11 when it uses what came with it: brackets, `contains` or `in` in a
  condition, or one item of a list. An older Lodestar would show such a theme wrongly.
- The values list of a condition offers every value a condition can test, such as the genres, the year or the logo, and
  no longer offers values that only the desktop window has. The yes/no ones come first.
- Ctrl+Z undoes a step also while a button, a slider or a list has the focus, as after the Tab key. It did nothing there.

## 0.18.25 — 26 December 2026

### Starting Steam games
- **Steam's small windows no longer pop up when you press Play.** Its "Launching…" window, its update and the window it
  opens for the game's shaders stay out of sight, in desktop and controller mode. On KDE Plasma 6 they normally don't
  appear at all; on other desktops they can show for a moment, and Sway and Hyprland may keep them on the screen. A
  sign-in, a question, an error or any other window of Steam's shows as always.
- **When Steam updates itself before a game starts, Lodestar says so**: "Steam is updating itself…". Before, it only
  said that the game was starting.
- **You can always get into Steam.** "Show Steam's window" works during its update too, and leaves Steam alone for the
  rest of that launch. A Steam window you open yourself, from the tray, the app menu or the taskbar, also stays open.
- Steam's windows are no longer left minimised when you cancel a launch, a game doesn't start or you close Lodestar
  meanwhile.
- If you switched off minimising Steam while you play, nothing is hidden.

### Starting games through Heroic
- **Heroic's window no longer opens when Lodestar starts it for a game**, with "Hide store launchers while playing" on.
  This needs Heroic 2.22 or later; a Heroic that is already open works as before.
- If the game hasn't started after 40 seconds, or Heroic closes before it, Heroic's window opens, so you can see a
  sign-in or an error. You can open it sooner with the new "Show Heroic's window" while the game starts.
- **Heroic is now minimised while you play, and closed after the game when Lodestar started it**, as your settings say,
  also when it comes from Flathub or from Arch's and CachyOS's own package. Lodestar often didn't recognise it before.
- Lodestar no longer says that a game is running while Heroic is still setting it up for its first start.

### Save backups
- **Tick all**: on a new computer, tick every game with backups at once, then "Restore latest for these" puts them all
  back. On the Save backups page it ticks the games your search shows; in controller mode it is under "Restore latest for
  several games". Nothing is restored before you say yes.
- **Lodestar now tells you when a save folder you added looks wrong**: it has only settings or logs, it is the folder the
  game is installed in, or nothing in it changed the last times you played. The game's page then has one line with
  "Choose another folder" and "It's right". The folder is still backed up, and nothing is removed.
- After restoring many games at once, those that couldn't be restored come first, and the list of games stays in sight.
- The question before restoring many games at once now always fits the window.
- The rows of the Save backups page no longer overlap.

### Themes
- Imported Playnite fullscreen themes whose bottom bar or top bar was cut off or too tall now fit the screen. Import the
  theme again to get the change.

## 0.18.24 — 25 December 2026

### Save backups
- **Save backups are now marked Experimental.** Lodestar may still miss some games' saves, so keep a copy of your own of
  any save you can't lose. Your backups and settings stay as they are.

**New computer, new folders**
- **Restore finds where a game saves now**, not only where it saved when you made the backup: after a move to another
  Wine prefix or folder, on a new computer, and between a normal Steam, Heroic or Lutris and its Flatpak.
- **If more than one folder could be the right one, Lodestar says so and changes nothing.** The message says what to do.
- **Most save folders you added yourself come back on a new computer too.** The question before the restore names the
  folder and where it goes. For the few that don't, Restore asks you to add the folder first.
- **Restore to a game…** puts a backup into another game in your library, such as a Minecraft instance that has a new
  name. A wrong pick can be taken back.

**More saves found**
- **Linux games** started by a Flatpak Steam, Heroic or Lutris.
- **Windows games** in Lutris and in Wine prefixes that several games share.
- **RetroArch games**, each with its own save files. BIOS files, keys and save states are never backed up, and ROMs only
  when the save itself holds the game. For other emulators, and a few RetroArch cores, you can add the folder yourself.

**When backups are made**
- **"When its saves change"** is a new choice under When to back up. It also covers games you play outside Lodestar. It
  works while Lodestar is open and no game runs, at most once in 6 hours for each game.
- **Online games** such as Rocket League, Fall Guys and Brawlhalla are no longer backed up by themselves, as their
  progress is on their servers. You can still back one up yourself.
- **"Saves changed since backup" on a game's page can be clicked** to back them up. In controller mode it is in the
  game's Options.
- **You choose where games are marked as backed up**: in the game list, on the game's page, or both.

**Lodestar tells you more**
- When it found only a game's settings and not its saves. Such a game was shown as backed up before.
- When a game keeps its progress in the Windows registry, which can't be backed up yet.
- When it can't read one of a game's save folders, and which one.
- When the backup folder isn't there, for example because its drive isn't connected. Nothing is backed up elsewhere
  meanwhile, and your backups are back as soon as the drive is.
- Exactly what a restore will do, before you say yes. After "Restore latest", which games you need to start once first.

**Fixed**
- The restore question could open behind the list of backups, so that Restore… seemed to do nothing.
- A restore that was interrupted now waits for its drive, and is undone once the drive is there.
- A folder you left out is never written to by a restore.
- The limits on backups always keep the newest one that has a game's saves.
- Two games with long names that begin alike no longer share one backup folder, and games with very long Japanese or
  Chinese names can be backed up.
- Two copies of one game no longer back up each other's saves, and a game that got a removed game's Lutris number no
  longer gets its backups.
- Backups from 0.18.19 and 0.18.20 of Proton games with several save folders can be restored.
- If your backup folder has saves inside it, those games are backed up again.

### Top bar
- **Arrange the top bar the way you like** in Settings → Appearance → Top bar: drag a control to the left, middle or
  right of the bar, or take it off. It works with the keyboard and a controller too, and a small preview shows the
  result. Reset brings back the standard layout; until you change something, the bar stays as it is.
- What you take off stays in reach: under the More button (•••) on the bar, or with a right-click on the bar if you
  switch the More button off. A filter you took off that is still on shows by the search, so you can see it and clear it.

### Settings
- **The General, Controller, Display, Metadata and Appearance pages are easier to read**: settings are grouped under
  headings you can fold, with a short explanation under a setting's name and its switch or choice at the right.

### App icon
- **On KDE Plasma 6.3 or later with Wayland, Lodestar's window shows the icon you chose** instead of a yellow W, also
  when Lodestar isn't in your app menu. A new choice shows at once. If Lodestar is in the menu, its taskbar button keeps
  the icon it has there. Settings and other windows that open beside the main one still need the menu entry
  (Settings → General → Add Lodestar to the app menu).

### Gamer card
- With the gamer card open, a click anywhere in the sidebar takes you back to your games: those you clicked, if you
  clicked a store, platform or collection. With the keyboard, Enter in the sidebar does the same.

### Fixes
- Esc with a menu open closes only the menu, not also the page behind it.
- Lodestar no longer freezes, which happened rarely, when a dialog opens just as something ends in the background.

## 0.18.23 — 22 December 2026

### A new icon
- **Lodestar has a new icon, Aurora**: a controller and a guiding star under northern lights. It replaces the old
  star, which is no longer offered. If you hadn't chosen an icon you get the new one too, in the app menu as well
  when Lodestar was installed with install.sh; an icon or picture you chose stays. To change it: Settings →
  Appearance → App icon (in controller mode, Settings → Visuals → App icon).

### App menu
- **Lodestar's AppImage can add itself to your app menu**: Settings → General → **Add Lodestar to the app menu**. It
  shows up there with the icon you chose, and on KDE Plasma the window has that icon too, instead of a yellow W. The
  same place removes it again. New players are offered it on the welcome page.
- Nothing is added unless you ask, and if Lodestar is in your menu already, through Gear Lever or AppImageLauncher for
  example, that entry stays as it is. Updates keep working, and if you move the AppImage, open it once from its new
  place and the menu follows.

### Save backups
- **Restoring saves follows the game to where it saves now.** After you moved a game to another Wine prefix, renamed
  the prefix, or installed the game again in another folder, Restore refused or left the game without its saves. The
  backup's files now go to the game's current save folder, the message says where they went, and the old folder is
  left alone. Backups you already have work too. If Lodestar can't tell for certain where a game saves now, it
  changes nothing and says what to do.
- **Before restoring, Lodestar says when an earlier backup holds more than the one you picked**, for example when the
  newest one was made just after starting the game in a new, empty prefix.
- **The limits on save backups take care of your real saves.** When a game saves in another folder than before, the
  newest backup from the earlier folder stays, however many are made after it. So does one that held over four times
  as much as the later ones, for example when a prefix was made again at the same place. You can still delete them
  from the backup folder yourself.

### Gamer card
- See the card's looks and icons before choosing them. **Look and icons** on the card's page shows a small picture of
  every look, with the artwork your own game or picture would give it, and every icon set with its level badge. Point
  at a set to see its pictures from Rookie to Grandmaster. The icon sets are shown the same way in Settings →
  Achievements.
- Icon sets of your own are shown too, with how many pictures they have. Where one is missing, the star that takes
  its place is faded.
- Controller mode can now change the card's look as well as its icons (Settings → Visuals). Your card is shown large
  with the choice you are on, and stays as it was until you press A.
- Controller mode opens the card straight from the menu (menu button → **Gamer card**); it was under Library before.
- Your level can be shown in the desktop top bar, after the view buttons, when the window is wide enough. Click it to
  open the card. It is off until you turn it on in Settings → Achievements, or with **Gamer card level** in Customise
  top bar….

### Pause game
- **Pause a game from Lodestar's menu** (off until you turn it on: Settings → Input in controller mode, Settings →
  Controller on the desktop). **Pause game** in the in-game menu freezes the game until you pick **Resume game**.
  On the desktop, the status bar and the game's page get a Pause button too, and its cover says Paused.
- Lodestar doesn't count the paused time as play. Steam and other stores keep their own count.
- Best for single-player games: online games can lose their connection, anti-cheat may flag it, and sound can
  stutter or cut out when the game continues.
- A paused game continues when you pick Resume game, stop it or quit Lodestar, even if Lodestar closes
  unexpectedly.

### Fixes
- **KDE Plasma: a new app icon no longer needs Plasma's panel to be restarted.** When you choose another icon for
  Lodestar, Plasma is now told to look at its icons again. A taskbar button that is already showing may keep the old
  icon until you restart Lodestar; Settings says so after a change.
- **A broken or harmful SVG picture can no longer crash or freeze Lodestar.** An SVG used as a cover, logo, theme
  picture or the icon of a game or an add-on that would take all the memory or never finish now simply doesn't
  show, like any other broken picture, and one you pick or download as artwork is refused with a message.
- RetroAchievements counts in the library and on the gamer card no longer go missing now and then after a start, until
  Lodestar had asked for them again.

## 0.18.22 — 21 December 2026

### Save backups
- **A Save backups page** (menu → Save backups, or Show backups in Settings → Save backups): every game with
  backups, newest first, with search. Pick a game to see its backups and what each one holds, its folders and
  files with their sizes, without unpacking anything.
- **Restore saves in one step**: right-click a game → Restore saves… (in controller mode, the game menu's Restore
  saves) puts its newest backup back after one question naming the backup's date, and says "Saves restored" when
  it's done. Any older backup can still be restored from the page or the game's Save backups.
- **Restore the latest saves of several games at once**, after a reinstall or on a new computer: tick the games
  on the page, answer one question, and the page reports how each game went. Nothing is restored while a game
  is running.
- **"Back up all" now says what it did**: which games got a new backup, which were unchanged and which were left
  out and why, with a Show button that opens the page.
- **Choose when saves are backed up** (Settings → Save backups → When to back up): after every play, as before, after
  every 3, 5 or 10 plays, once a day or a week, or only when you press Back up. Once a day or a week Lodestar quietly
  backs up the games whose saves changed, while it is open and no game runs.
- **Choose how long backups are kept**: the last few of each game, as before, those from the last week, month, three
  months or year, or fewer as they get older (every one from the last day, then one a day, one a week and one a
  month). The newest backup and those made before a restore always stay.
- **A Saves section on every game's page** (and in controller mode's Save backups menu) says whether its saves are
  backed up, changed since, not found or kept in the cloud, with Back up now, Restore and all its backups. A game
  can have its own answer to when it's backed up and how long its backups are kept.
- **A small mark** in the lists shows the games whose saves are backed up. Turn it off in Settings → Save backups.
- Settings → Save backups lists every game's backups, newest first.
- A game you removed and added again finds its earlier backups by its name. Backups of games no longer in your library
  are listed too.
- A game that has only the files it came with, such as empty placeholder saves or default settings, now reads "No saves
  yet" instead of being backed up.
- Each backup now carries a short README.txt for anyone who opens the zip, explaining what's inside and to restore
  through Lodestar. A backup that would hold no save files is never kept.

### Gamer card
- A **gamer card**, off until you turn it on in Settings → Achievements (Settings → Visuals in controller mode).
  Its page (menu → **Gamer card**; in controller mode Menu → Library → Gamer card) shows your level, worked out
  from the Steam and RetroAchievements achievements you have earned. Rarer achievements count for more: one that
  fewer than 1 % of players have is worth 16 times a common one. Levels never run out.
- Each game gets a tier from **Rookie** to **Master** by how much of it you have earned, with the rarer
  achievements weighing more. **Grandmaster** is kept for earning every single one. The card shows how many games
  reached each tier and your rarest achievements.
- Pick a look for your card from six original illustrated styles, the artwork of a game you choose or a picture
  of your own, and change the name shown on it. **Save picture** saves the card as an image to your Pictures folder
  and **Copy picture** copies it.
- Nothing is gathered until you first open the card. After that Lodestar keeps it up to date in the background,
  mostly from the files Steam and your emulators already keep. Achievement rarity it doesn't have yet is fetched
  slowly and kept for a month. Reaching a new level shows a short note.
- Choose the card's icons on its page or in Settings → Achievements (Settings → Visuals in controller mode):
  stars, trophies, crests, blades, sigils or dragons. Every tier has its own picture, growing grander as you climb,
  from a wooden plaque, buckler, dagger, rune stone or dragon egg up to a grand trophy, dragon crest, crowned blade,
  great crown or great dragon.
- Or make icons of your own: **Open icon folder** (Settings → Achievements) and add a folder of pictures, one per
  tier plus the level badge, the controller chip and each rarity if you like. Anything you leave out keeps the star
  or gem. Your level and points stay exactly the same whichever icons you use.
- In controller mode you can show your level next to the clock (Settings → Visuals); selecting it opens the card.
- The card is new: the points needed for each level may still be adjusted.

### App icon
- **Choose Lodestar's icon**: Settings → Appearance → App icon shows the icons to choose from as pictures. Besides
  the classic icon (still the default) there are seven new ones, all with a controller and a guiding star:
  **Star chart** and **Star chart bold** on a starry blue sky, **Aurora** under northern lights, **Dusk** at
  sunset, **Close-up**, **Papercut** and **Gold leaf**. Each is drawn again for small sizes so it stays sharp in
  the taskbar and the tray.
- **Or use a picture of your own**: pick a PNG or SVG image and Lodestar keeps a square copy of it.
- The tray icon changes at once. If Lodestar was installed with install.sh, its icon in your app menu changes
  too. On Wayland the window and the taskbar show the app menu's icon, some desktops only once Lodestar starts
  again; on X11 they change at once. An icon that something else put in your app menu, such as an AppImage tool,
  stays as it is: Settings says so and can save the icon as a picture for your menu editor.
- Controller mode: Settings → Visuals → App icon switches between the icons, and the picture you chose in
  desktop mode.

### Starting Steam games
- **Lodestar now shows what Steam is doing while it gets a game ready**, instead of Steam's own windows sitting
  on top: downloading what the game needs, syncing cloud saves, processing shaders, starting it. Shader
  processing shows a progress bar with Steam's own percentage. Steam's windows stay minimised under Lodestar
  meanwhile; **Show Steam's window** on the Starting screen (in controller mode: in the menu) brings them back,
  for example to skip the shader processing.
- **When Steam needs you, Lodestar says so and shows Steam's window**: a game's licence agreement, which way to
  start it, or cloud saves that couldn't be synced. If Steam can't start the game, Lodestar tells you instead of
  waiting.

### Fixes
- **Resume game goes back to the game, never to Steam.** When Lodestar had started Steam for a game, Resume in
  the in-game menu could bring Steam's store window to the front instead. It now brings back only the game's own
  window. If Lodestar can't find it, it says so and lets you try again, show all of the game's windows, hide
  Lodestar or quit the game.
- **Steam games that process shaders before they start now start properly.** When Steam had to get a game
  ready or process its shaders first, Lodestar could take that for the game itself, count it as ended a minute
  later and close Steam in the middle of it, or think another game was running while Steam was only getting it
  ready. Lodestar now waits for the game itself, and if you cancel and try again, Steam stays open in between.
- **A launch that ends before the game has started no longer counts as a play** (you cancelled it, or Steam
  never started the game): the play count and "last played" stay as they were, and no save backup is made.

## 0.18.21 — 20 December 2026

### Time to beat
- **How long a game takes to finish**, on the game page and in controller mode: the main story, the main story
  with extras, and everything (completionist). The times come from IGDB, so they show once you have set up IGDB
  in Settings → Metadata; games already in your library get theirs quietly in the background.
- **Sort by time to beat** (shortest first) and filter by it in the sidebar: under 5 hours, 5–15, 15–40, or 40
  hours or more.
- Add-ons can supply the times too, for example from HowLongToBeat; the game page says where they come from.

### Save backups
- **Saves are found in many more places**: Wine, Lutris and Bottles prefixes whose Documents folder is your
  home folder's, Steam's own cloud folder for each game, Steam paths that use your Steam account, and the
  game's own Proton prefix when the save-location list doesn't know the game. Minecraft instances (Prism
  Launcher, MultiMC, ATLauncher) have their worlds backed up too.
- Games whose saves were found twice through Proton's old Windows folder names are now backed up once, and
  backups made that way restore each folder once.
- **Lutris games' saves are found**: Lodestar reads each game's Wine prefix and game folder from Lutris, so
  saves are found in a prefix of its own, in one several games share, on another drive, and next to the
  game's program. Steam games Lutris runs with Steam for Windows are found by their Steam id, with their
  Steam Cloud saves.
- **Games whose saves are kept in their store's cloud** are left out of "Back up all", category backups and
  backups after playing, when what runs them syncs those saves: Steam (when Steam Cloud keeps the saves
  found), the EA app, Ubisoft Connect, Epic's own launcher (unless its cloud saves are turned off), and
  Heroic when its "sync saves" setting is on for the game and its save folder holds the saves found. GOG
  and Epic games you run through Lutris, Wine or Legendary are always backed up. To back them up anyway,
  tick their source under Settings → Save backups → Advanced → **Also back up games whose saves are kept
  in the cloud** (Steam, EA app, Ubisoft Connect, Epic Games Launcher, Heroic), also in controller mode.
  Backing up one game by hand always backs it up.
- **"Back up all" says what it left out and why**: games kept in their store's cloud (by source), games
  with no saves on this computer, and games Lodestar doesn't know where to look for. For a game Lodestar
  doesn't know in a Wine prefix that other games use too, it says it doesn't guess there, and you can add
  its save folder.
- **Choose what each game's backups hold**: in a game's Save backups, **Leave out** a folder Lodestar found,
  **Back up again** to take it back, and **Add folder…** or **Add file…** for saves Lodestar can't find
  itself.
- Paths the save-location list gives only for another store's version of a game are no longer looked in.
- **A save file in a folder other programs use too** (your home folder, `~/.config`) is backed up on its own
  and listed as a file: a restore puts back only the game's own files there, and another program using that
  folder no longer holds a restore up.

### Fixes
- **Epic Games Launcher games no longer open again by themselves.** When Lodestar had to open the Epic Games
  Launcher to start a game, the launcher could start that game again later on its own, after you had quit it.
  Lodestar now starts the launcher first, in the background (it waits in the tray, with no window, until you open
  it), and then starts the game. If the launcher needs you first, for example to sign in or to update the game, its
  window comes up and Lodestar's Starting message tells you so. For a game set to "Don't track", the launcher opens
  with its window, since Lodestar doesn't wait for that game.
- **Switching themes no longer holds Lodestar up.** A theme you switch to, a change you save in the theme
  creator and a theme previewed for controller mode now load in the background, so Lodestar stays responsive.
- **Blacked-out screens stay black.** With other windows open on a blacked-out screen (a browser, a chat), the
  screen could show them instead of black, most often after you had switched to one of them and back to the game.
  The black now stays in front of them on KDE Plasma, and still goes away as soon as you bring another program
  forward.

## 0.18.20 — 18 December 2026

### OptiScaler (experimental)
- **OptiScaler for Windows games** (a game's right-click menu → **OptiScaler…**, Launch options, or the game's menu
  in controller mode; off until you turn it on for a game): it swaps the game's own upscaler (DLSS, FSR 2 or newer,
  XeSS) for FSR 3.1 or FSR 4 in games run through Proton or Wine. Lodestar finds the game's program, shows the
  files it will add or replace before anything changes, keeps copies of the game's own files, and puts them back
  when you turn it off.
- OptiScaler is a separate program (GPL-3.0, by the OptiScaler team), downloaded only when you turn it on.
  Lodestar warns before games with anti-cheat or online play, where it can get your account banned.
- Before each launch Lodestar checks OptiScaler's files are still the ones it put in. After a game update or
  Steam's "Verify" it asks whether to reinstall it or play without it, and it never changes a game's files while
  the game runs.

### Top bar
- **Choose what the desktop top bar shows**: right-click the top bar and pick **Customise top bar…** (or go to
  Settings → Appearance → Top bar) and untick the controls you don't use, such as Random game, Group or the view
  buttons. Anything you take off is still in the bar's More menu (the three dots), and Ctrl+F still opens the search
  (the cover size is under Settings → Appearance → Grid). Nothing changes until you untick something.

### Screens
- **Screens to black out** (KDE Plasma, Settings → Display, and Settings → General in controller mode): black out
  all the other screens as before, or tick only the ones you want covered, so a touchscreen, say, stays visible.
  The screen showing Lodestar or the game is never covered, and a screen you connect later stays as it is until you
  tick it.

### Troubleshooting
- **Save logs…** makes one text file to attach to a bug report or a Discord message: your system, the settings
  you changed, Lodestar's log of its last 3 starts and the end of the last game's log. Keys, tokens and passwords,
  your home folder, user and computer names, account names and e-mail addresses are hidden in it. It's in
  Settings → General → Troubleshooting and in About Lodestar; in controller mode, Settings → Lodestar saves it to
  your Downloads folder.
- **Detailed logging** (off until you turn it on) makes Lodestar write more about what it does. It switches itself
  off after a week.
- Lodestar now keeps its own log in `~/.cache/lodestar/logs/lodestar.log` (the last 3 starts), including a crash's
  message.

### Fixes
- A theme with a damaged font file no longer crashes Lodestar: that font is left out and its text is shown in the
  default font. The same goes for a font that would take too long to draw or that is built to use up memory.
- A theme can load at most 60 font files and 100 MB of fonts; text in any font past that uses the theme's regular
  font.

## 0.18.19 — 17 December 2026

### Save backups
- **Save backups**, built in (Settings → Save backups; off until you switch it on): Lodestar keeps zipped copies
  of your games' saves in a folder you choose (`~/Lodestar Save Backups` to start with), so you can go back to an
  earlier one. Back up the saves of one game, a category or all games at any time, and, once switched on, after
  every play session (a backup is only kept when the saves changed).
- A game's right-click menu → **Save backups…** (or its menu in controller mode) lists its backups with their dates
  and sizes and restores the one you pick. Your current saves are always backed up first, so a restore can be
  undone, and a restore never runs while the game does. If a restore is cut off part-way, even by a power cut,
  your saves are put back as they were (or, if the game has saved since, left as it saved them, with the earlier
  files kept beside them).
- Lodestar finds saves with the community's save-location list (Ludusavi's, built from PCGamingWiki), checked at
  most once a week, and looks for Windows games' saves inside their Proton or Wine prefix. For a game it doesn't
  know, add its save folder yourself.
- Limits keep the backups in check: 20 GB in all to start with, and under Advanced the last 5 backups and 2 GB
  per game. The oldest go first, a game's newest backup always stays, and Lodestar always tells you when it
  removes one.

### Play history
- Lodestar now keeps a record of each time you play: when you started, how long you played (time the PC was asleep
  doesn't count) and whether you stopped the game from Lodestar. It starts with the games you play from this version
  on; the play time from before stays in each game's total.
- A game's page can list its **Sessions**, newest first, with **Show all** for the rest: turn on **Show play
  sessions** in Settings → Appearance. In controller mode, the game's menu has **Play history**.
- **Statistics** shows your play time per day or per week, and this month's play time, sessions and games.

## 0.18.18 — 17 December 2026

### Fixes
- Updating Lodestar right after starting it no longer fails the first time with "Couldn't make the update
  executable".
- Settings → Display no longer lists each screen twice on some setups, and the screens are numbered as in
  KDE's Display Configuration again.

## 0.18.17 — 17 December 2026

### Screens (KDE Plasma)
- A new **Display** page in Settings chooses the screen Lodestar opens on, separately for desktop mode and
  controller mode, and the screen games open on. Libraries and games can choose their own screen in their game
  options, including "Same screen as Lodestar". Everything stays on Automatic until you choose, which leaves it to
  your desktop as before.
- Screens are listed by number, model and port, such as "1 · Dell U2723QE (DP-2), 2560×1440", numbered the way KDE's
  Display Configuration numbers them. **Identify screens** shows each screen's number on it for a few seconds.
- **Black out the other screens**, in controller mode and while playing (both off until you turn them on). The
  black screens go away as soon as another program is in front, when the game ends, when you leave controller mode
  and when Lodestar closes. They never take the keyboard from Lodestar or the game, a screen showing the game is
  never blacked out, and if Lodestar stops responding they go away by themselves after a few seconds.
- A screen you chose that isn't connected is skipped (Automatic is used) until it is back. Some games pick their
  own screen when they start; with Gamescope they stay where Lodestar puts them. If you give Gamescope a screen
  yourself, that choice is kept.
- These settings only work on KDE Plasma 6 or newer. On Plasma 5, GNOME and other desktops they are shown greyed
  out; set your primary display in your desktop's display settings instead.

### Music
- **A song for a game, a category or everywhere**: pick one of your songs for a game (its page plays it), for a
  category such as a console, a store or one of your collections (it plays while you're in it), or for everywhere.
  Choose them in Add music → Songs for games and categories, from a game's right-click menu → Song…, or in
  controller mode from a game's menu, the Library menu and Settings → Audio. The game's song wins over its
  category's, and that over the one for everywhere; "When songs overlap" can let the one for everywhere win
  instead. The music waits until you stay a moment before changing, fades between songs, and plays on when the next
  place has the same song.

### Fixes
- Background music in controller mode no longer starts over when you switch to another window and come back: it
  fades out while you're away and carries on from where it was. Starting a game or going to desktop mode still
  ends it, as before.

## 0.18.16 — 17 December 2026

### Desktop and controller mode
- Press **F11** to switch between desktop mode and controller mode.

### Game videos
- While a game's video plays in a controller theme, the blurred background behind it fades out, so a blurred
  still picture no longer sits under the moving one. It fades back when the video stops or you move to another
  game.
- **Game video sound** (off by default; Settings → Visuals in controller mode, and Settings → Controller): hear
  the selected game's own video while it plays, at a volume of its own. Background music steps down while it plays
  and comes back after; navigation sounds stay. It stops when you move to another game, open a menu, start a game,
  switch to desktop mode or leave Lodestar, and goes quiet after ten minutes without a press. Clips without sound
  (such as Steam store clips) stay silent, and a theme's own background videos are never heard.

### Music
- **Add music** (menu → Add music…, Settings → Controller, or Settings → Audio in controller mode): give controller
  mode your own background music. Choose songs or a folder (mp3, ogg, flac, wav), or drop them on the window;
  Lodestar keeps its own copy, so your files stay where they are, and a song already there isn't added twice. The
  list shows each song's length, lets you listen to one, and removes Lodestar's copy when you no longer want it.
- With **Background music** on Automatic, a controller theme without music of its own now plays the songs you've
  added. A theme with its own music keeps it; you can choose to hear your songs instead or as well, and for any
  theme you can pick which of your songs it plays. Each theme keeps its own choice.
- Settings → Audio in controller mode now says plainly where the music comes from: the theme's own music and the
  songs you've added, or that no songs have been added yet.

### Fixes
- Steam games that Lutris also lists (Lutris's Steam source) show once, as the Steam game, instead of twice. What you
  set on the Lutris copy moves to the Steam game. Where both copies have their own (a custom name, a picture, a
  setting), the Steam game keeps its own; notes, tags and links from both are kept. A game you hid stays hidden; if
  you had hidden only one of its two copies, the game stays in view.
- Lodestar no longer shows "Now playing" for a game it didn't start. This happened when another copy of Lodestar
  with a different library (a portable copy, the Flatpak next to the AppImage) started one of its own games; each
  Lodestar now only picks up games started from its own library.

## 0.18.15 — 16 December 2026

### Game videos
- **Add videos** finds the videos you already have in ES-DE's media folder and offers them: "Found 14 videos for
  your games", with a button to review them. Nothing is added until you choose.
- **Steam store clips** (off by default; Settings → Metadata, and Settings → Visuals in controller mode): Steam
  games get a clip from their store page, without sound, as their video: the short looping clip some store pages
  show, or 30 seconds of the trailer after its opening logos. You can prefer the trailer instead. A video you add
  yourself always comes first, and turning it off removes the clips again. Store clips need ffmpeg.
- In controller mode, Settings → Visuals can take you straight to Add videos in desktop mode, or to the videos
  found in ES-DE, and can start the store clip downloads.

### Controller mode
- **Blurred backgrounds** (experimental) is now Blurred or Hidden. The Sharp choice is gone, as it showed a second
  copy of the background over the screen; if you had Sharp, or had turned off the old **Blur the background**,
  blurred backgrounds are now hidden.

### Keys
- When your desktop's keyring doesn't give back keys Lodestar saved there (it isn't running, doesn't respond, or
  answers without them), Settings now says so under the keys, naming the keyring (such as KDE Wallet) when Lodestar
  knows it. This is a problem with the keyring, not with Lodestar, and the keys may still be in it: you can try the
  keyring again, or keep keys in Lodestar's own private file instead (you then type again the ones the keyring
  didn't give back).

### Fixes
- When your desktop's keyring starts a moment after Lodestar (both started when you log in), Lodestar waits for it
  for up to a minute and reads your keys from it, instead of showing them as empty until its next start.
- Clearing a key while your desktop's keyring isn't running no longer says that the keyring didn't respond.
- Blurred backgrounds in controller mode (themes, imported ones too, and a game's page, its achievements and Now
  playing) are a smooth blur now instead of several faint copies of the picture laid around its shapes.
- The Lodestar and Lodestar Ambient themes blur the picture behind the shelf further, so it reads as a soft wash
  instead of a second, bigger copy of the picture beside the sharp one.
- A game's page in controller mode, its achievements and Now playing blur the picture behind them further too, into
  the same soft wash.

## 0.18.14 — 15 December 2026

### Game videos
- Controller themes can wait a moment before a game's video starts, fade it in and play it a set number of times.
- **Your choices for the controller theme** (Settings → Appearance, and Settings → Visuals in controller mode) has **Game
  background** (experimental): the theme's choice, the game's video when it has one, the background picture or the
  cover. One game can follow that, always play its video or show pictures only (Edit Game Details → Media → Video).
  The blurred background behind a game on a theme's games screen follows it too, as a picture. The built-in themes
  look as before until you choose.
- Themes say once what the game's background is (`[backdrop]`, see THEMES.md), and the theme creator has a Game
  background page for it.

### Controller mode
- **Blur the background** is now **Blurred backgrounds** (experimental; Settings → Visuals, and desktop Settings →
  Controller): blurred as the theme draws them, sharp, or hidden.

## 0.18.13 — 15 December 2026

### Controller mode
- The menu is grouped so it no longer scrolls: Theme, Library, updates, Settings, Switch to desktop mode, Power and
  Quit Lodestar. Library holds Rescan, hiding and showing categories, Show hidden games and Random game. Power holds
  the power options, each asking first. Settings has a new Lodestar tab with updates, going back a version and About.
- **Random game:** press the right stick in (or R on the keyboard) to pick a random game. It asks first, with a
  "Don't ask again" choice; the question can be turned back on in Settings.

### Game videos
- A game can have its own video: add it in Edit Game Details → Media → Video, or add many at once from the Add
  videos screen, which matches files to games by name and lets you place the rest yourself. Lodestar keeps its own
  copy, so moving or deleting the original file doesn't lose it.
- Controller themes can play the selected game's video (`video:{art.video}` in a theme; see THEMES.md). The
  built-in themes don't change.

### Fixes
- Games, clients and emulators that Lodestar starts show in the taskbar under their own name and icon, instead of as a
  second Lodestar. A Steam, Lutris or Heroic that an older Lodestar started keeps showing as Lodestar until it is
  closed and opened again once.

## 0.18.12 — 12 December 2026

### Metadata (based on patches by MagicOtto, made with Claude)
- **Show store descriptions with their pictures and clips** (Settings → Metadata, off by default): a Steam game's
  page shows the store's full description, with its headings, lists, pictures and short clips, instead of the short
  summary.

### Fixes
- In the Grid and List views, Arrange in the details panel can hide a game's logo (or its name), like on the game
  page. It is one choice per game: a logo hidden on the game page is hidden in the panel too.
- Edit Game Details shows the age rating an add-on gives a game, instead of an empty field.
- In the theme creator's panels, Ctrl+X takes the text out of a field, and text typed with an input method (such as
  fcitx or ibus) goes in.
- The theme creator no longer offers a game's pictures or "＋ Value" for the window picture and the console pictures,
  which can only be picture files of the theme.
- Controller mode lists the games an add-on brings under the add-on's own name and icon, one category per add-on,
  instead of together under "Add-on". If you had hidden the Add-on category, every add-on stays hidden until you
  show it in Settings → General → Categories.

## 0.18.11 — 11 December 2026

### Controller
- **Button prompts can show keyboard keys.** With "Show keyboard keys when the keyboard or mouse is used" on
  (Settings → Controller → Button prompts, and in controller mode's own settings), the hints name the keys that do
  the same as the buttons (Enter, Esc, F, /, F1, Tab, Q / E, Z / C) while you use the keyboard or mouse, and go
  back to the controller's buttons at its first press. It is off by default.
- In controller mode, Q and E page through the lists like the shoulder buttons, and Z and C jump by letter like the
  triggers.
- The "Quit Lodestar?" card keeps its buttons inside it, with its margin on both sides, in small windows and with
  large text.

### Desktop
- On the game page, Settings → Appearance can now show just a game's logo, never its name, over the background, or
  nothing there. The details panel beside the Grid and List views gets the same choice. Nothing changes until you
  pick something.

### Themes
- Theme conditions can group their parts in brackets, test whether a list holds an item (`contains`) or a value
  is one of several (`in`), and texts can show one item of a list, such as a game's first genre. Built-in and
  imported themes look as before.

### Theme creator
- The Check page points out a condition Lodestar can't read and a "!" that doesn't do what it seems to, with the
  fix, and the condition's own setting is marked too; Show goes straight to it.
- The line under a condition says whether it holds for the game in the preview and what each value in it is, and
  the values list says "empty" where it showed a dash.
- The values list offers a game's store key, players, ProtonDB rating and a few more, and the Check page no longer
  calls them typos.
- A value chosen with "＋ Value" in the settings panel now goes into its field (the list used to close with nothing
  happening), and one undo takes it out again.
- A settings group no longer folds away when you clear its last setting (it stays open for that element until you
  select another), and Show opens a folded group to reach the setting.

## 0.18.10 — 10 December 2026

### Add-ons
- **Add-ons that bring games now appear as their own library, with their own name and icon.** An add-on can say
  what its games are called as a source ("DLsite" instead of "Add-on") and ship an icon. Its games show that
  name and icon on the game page, in the list, under the covers in the grid, in Group by Source, in the Sources
  filter (one entry per add-on) and in controller mode. Settings → Libraries lists each such add-on as its own
  row, with how many of its games you have and its own switch.
- **An add-on now says what it does** (lists games, describes games, installs games), and Lodestar shows only
  the buttons that match: Install and Uninstall appear for an add-on's games only when the add-on says it can
  install. Add-ons you already have keep working exactly as before, Install buttons included.
- **Add-ons can describe their own games fully**: release date, series, their store's tags (shown as Store
  tags on the game page, apart from your own Tags), an age rating, and links to the game's page on their store.
  Lodestar asks an add-on about its own games first, before looking them up anywhere else, and an add-on can ask
  that its games are never looked up elsewhere by name. An add-on can also hide Install for a single game its
  store no longer offers.
- **An add-on can now claim a game another library already lists**, such as a game of its store that you
  installed through Lutris: the game then appears once, as the add-on's game, keeps everything you gave it
  (favourite, playtime, tags, collections) and still starts through Lutris. Switching the add-on off brings
  Lutris's own entry back next to it.
- **Add-ons can add their own menu items**, such as "Open on DLsite" in a game's right-click menu and in its
  controller-mode menu, or "Sign in again" on the add-on's card. They appear after Lodestar's own items, only for
  that add-on's games and only while it is switched on.
- An add-on written for a newer Lodestar than yours is shown with "Needs a newer Lodestar" on its card and is
  never run.
- **Switching on an add-on now always explains what it can do**, also when it asks for nothing special: an add-on
  runs as you and can do anything you can, and Lodestar can't limit that. Common needs are put in plain words
  ("Connects to the internet", "Reads Steam's files"). When an update changes what an add-on asks for or does,
  it is switched off and asked about again, with what changed.
- The add-on's card shows where and when it was installed from, a link to its home page, its licence and a
  **View log** button with what the add-on reported lately, which you can copy when asking its author for help.
- Add-ons containing files that could run with other users' rights are refused at install.
- A third example add-on, `example-full`, shows the new manifest. The add-on guide (Add-ons → How to write an
  add-on) describes the new fields.

### Metadata (based on patches by MagicOtto, made with Claude)
- **Settings → Metadata → Metadata sources** lists where a game's description, genres, companies and release date
  come from, in the order they are asked, with a switch each. It holds Steam for now; more stores follow.
- **Also match non-Steam games by exact title** (Settings → Metadata, off by default): PC games from other
  stores, launchers and folders that lack details (a description, developer, genres or year) are looked up on
  the Steam store under their exact title too. Only one exact match counts, and a year in the name ("Doom
  (1993)") or one the game already has must agree. Switching it on also goes through the games you already
  have, once. While it is off, nothing is sent for games you didn't ask about.
- **Metadata from**, in Edit Game Details → General: pick the store one game's details come from, or leave it
  Automatic. Save asks the picked store for what the game still lacks; Download metadata… replaces what it has.
- Steam games get their play modes as Features (Single player, Co-operative, Split screen …) and, when IGDB
  gives no themes, the community's top tags as Themes. Your own Tags are never changed.

### Theme creator
- The Pinned to, Cell and Order settings of a box now say what they do when left unset, and the Check page says
  when a box size names a palette number the theme doesn't have, which is then sized as if it weren't set. A grid
  box keeps its first 256 rows and columns, and the Check page says when it had more.

### Fixes
- The Play row no longer shows "Not installed" for a moment when the arrow keys move to a game that can be
  installed (based on a patch by MagicOtto, made with Claude).
- A game started through a store link (such as itch or Lutris, or one you typed in) now ends when the game
  closes, not when the store app the link opened is closed, so its playtime no longer counts the time that app
  stayed open.
- Time the PC was asleep no longer counts as playtime for a game that was still running when Lodestar was
  opened again, and "Playing for" in controller mode leaves it out for games Lodestar started.
- A game or store client that runs out of memory no longer takes Lodestar down with it. Games, store clients,
  links and emulators opened on their own now each run apart from Lodestar, the way your desktop starts apps,
  so the system's monitor and logs show them by name instead of as Lodestar.

## 0.18.9 — 10 December 2026

### Emulation
- **Play starts a Switch game itself, not one of its DLC or updates.** Lodestar keeps a game's DLC and updates
  with the game, also when they are in a folder of their own, when their name gives only a version ("Celeste
  v1.4" beside "Celeste", or "[v131072]") or only their title id, and when an earlier scan listed them as games of
  their own. DLC or updates found without their game are one entry per game, which says that the game itself is
  missing.
- **You can choose which file Play starts.** Edit → Installation → ROM files says what each file is (Disc 2, DLC,
  Update) and which one Play starts. "Start this file" picks another one, and "Automatic" goes back.
- **A game of several discs is one entry in your library**, also when each disc is in a folder of its own (named
  after the game, or just "CD1" or "Disc 2", even when the discs' files are named differently), when the first
  disc has no number in its name, when only some discs have a revision tag such as "(Rev 1)", when a GameCube game
  is kept as game.iso and disc2.iso, or when Dreamcast discs are kept as disc.gdi in a folder per disc.
- **Every disc of such a game can be reached.** With DuckStation, Dolphin, PrimeHack and the RetroArch cores that
  read playlists (Beetle PSX, SwanStation, PCSX ReARMed, LRPS2, Beetle Saturn, Kronos, Flycast, Dolphin and Beetle
  PCE), Play starts the game from Disc 1 with all its discs, through a playlist Lodestar keeps in its own folder,
  never in your ROM folders. Dolphin changes discs by itself when the game asks; in the others you change the disc
  in the emulator's menu. RetroArch gets the playlist when it keeps saves and save states in its own folders. With
  other emulators, Play asks which disc to start, right under the Play button and in controller mode. A game kept
  with its own .m3u playlist starts that.
- **A .cue file finds its files when their names differ a little** (another case, "(Track 1)" or "(Track 01)", a
  .bin renamed like the .cue) or when they are in another folder of the console, and a .bin that a .cue lists is
  no longer an entry of its own. DuckStation and the RetroArch cores that can be given the right names start such
  a game; with other emulators Play says which name in the .cue file to correct.
- **A stray .cue whose files are missing is no longer a broken game of its own**: it shows in its game's ROM files
  as "lists a missing file". When there is no game for it, Play says which file it lists that isn't there. A
  second copy of a disc's .cue no longer hides the game's other discs.
- Play time and favourites of the extra entries that are now part of a game move to that game.

## 0.18.8 — 8 December 2026

### Desktop
- **Ctrl + mouse wheel, Ctrl + and Ctrl - make the whole desktop interface bigger or smaller**, as in a web
  browser, and Ctrl + 0 goes back to normal size. A small note shows the new size for a moment, and Lodestar keeps
  it as your UI scale (Settings → General). Over the covers, Ctrl + mouse wheel still changes the cover size.
- In the cover viewer, Ctrl + and Ctrl - zoom the picture instead of the whole window, and Ctrl + 0 fits it again.
- The favourite star has smooth edges, like the rest of the interface.

### Controller
- **On a new install, the button that opens Lodestar's menu also switches desktop mode to controller mode.** That
  is Home, or the button combination you choose the first time you press Home. That first question has a line to
  turn the switch off, and Settings → Controller has it too. Existing settings are not changed.

### Fixes
- A theme whose conditions contain an accented letter or a symbol (a game name such as Pokémon Snap, or ★) no
  longer makes Lodestar crash.
- Lodestar's screenshots show again in software centres and app catalogues.

## 0.18.7 — 4 December 2026

### Epic Games Launcher
- **Games installed with Epic's new Epic Games Launcher for Linux now appear in your library** under Epic Games,
  with their developer and install size. Play starts them through the launcher, and Lodestar follows the game
  while it runs, so its play time counts.
- **One entry for a game you have in Heroic and in the Epic Games Launcher.** The game you already had from Heroic
  keeps its play time, pictures and details. When both have it installed, Heroic still starts it unless you choose
  the Epic Games Launcher in Edit → Installation → Starts with. The install folder and size follow your choice,
  and Uninstall stays while Heroic has the game installed. A game Heroic only owns but the Epic Games Launcher has
  installed starts through the launcher.
- A game you had only in the Epic Games Launcher, not in Heroic, has an Open in Epic button once you uninstall it
  there (on its page, in its right-click menu and in controller mode). It opens the launcher so you can install
  the game there again, and the game shows as installed after the next scan.
- An app menu shortcut that starts an Epic Games Launcher game is part of that game instead of a second entry.
- Pictures the Epic Games Launcher or Heroic have already saved on your computer are used for its games.
- Settings → Libraries lists the Epic Games Launcher under Epic Games and says where it was found, or that its
  folder was set by you. If the launcher keeps its data somewhere other than ~/.local/share, add that folder there.
- If the Epic Games Launcher's list of installed games can't be read, your other Heroic, GOG and Amazon games still
  update. The Epic Games row in Settings → Libraries says in plain words what went wrong, and the launcher's games
  keep what the last good scan found.

### Settings
- Long folders in the Settings → Libraries lists show their end, so folders that start the same can be told apart.
  Hover over one for the whole path.

## 0.18.6 — 3 December 2026

### Keys and passwords
- **Keys and passwords are kept in your desktop's keyring.** Your Steam Web API key, RetroAchievements Web API key,
  SteamGridDB, IGDB and TheGamesDB keys, your RomM login or API token and add-ons' secret settings are no longer
  saved in Lodestar's settings file (config.toml). Lodestar keeps them in your desktop's keyring (KDE Wallet or
  GNOME Keyring), where you can see them as "Lodestar: …", and moves the ones already in the settings file there by
  itself the next time it starts. If your desktop has no keyring, or it stays locked, isn't set up or doesn't
  respond, they are kept in a separate file only your account can read until the keyring can take them.
- Settings → Libraries, Metadata and Achievements say under the key fields where your keys are kept. When the
  keyring can't be used, they offer to unlock it, set it up or try it again.
- The settings file can now be read only by your account, and Lodestar's log never shows a key or password.
- **A settings file Lodestar can't read gives up no keys.** If your settings file can't be read, Lodestar takes no
  key or password from it, and keeps no copy of a settings file it couldn't read while that copy mentions a key.
  The copy an earlier version kept of such a file (config.toml.bak) loses its keys, and is removed if it still
  mentions one. Settings names the keys to type again, or you can dismiss the note; keys already in your keyring
  keep working.
- If you go back to an older version, it starts with your settings but without your keys, so type them again
  there. When you update again, they move into the keyring.

### Library: sort and search
- **Search results follow the sort you chose**, in the desktop window and in controller mode.
- **After you change the sort, reverse it, pick a filter or a sidebar entry, or search, the list starts at the
  top.** The selected game stays selected. Clearing a search or opening a collapsed group selects the game you had
  selected before again, and changing or reversing the sort keeps a selection of several games.
- Names that start with an accented letter (Ōkami, Élan) sort among their letter instead of after Z, numbers in
  names sort by their value (Crystal Sky 44 before Crystal Sky 120), and searching without accents finds accented
  names ("pokemon" finds Pokémon).
- A search for a whole word no longer lists unrelated games through loose initials ("dead" no longer finds DRAGON
  QUEST XI), while initials alone ("tlou", "bg3", "ff") still find their games. Punctuation no longer gets in the
  way ("half life" finds Half-Life), and a search shows matches inside collapsed groups.
- Games you have never played stay at the end of Last played, Play time and Play count, also reversed, and games
  with the same value stay in A to Z order when you reverse a sort.
- Sort by Source is A to Z by the store's name, and Sort by User score follows the stars a game shows, also those
  from a star rating without a score.
- When the groups follow the sort (years under Release date, for example), reversing the sort reverses the groups
  too. Group by Play time uses the same ranges as the sidebar.
- When Recently played, Recent or Most played sets the order, the Sort control says "(locked)" and its tip says how
  to choose the sort again.
- **An open collection is a place, not a filter.** It no longer has a removable "Collection" chip: chips are only
  for filters you add on top, Clear all and Clear filters keep you in the collection, and the status bar names it.
  An empty collection offers Show all games.
- A plain click on a sidebar entry or a link on a game's page shows that value across the library. Ctrl+click adds
  it to the Library entry you are in (Installed, Favourites and the others), which stays highlighted.
- Show: Installed says "(overridden)" when the sidebar's Not installed wins over it, Statistics' Current filter
  counts the Show: choice (Most played, Recent, Favourites), and when a search finds nothing, Clear search keeps
  your other filters.
- The List view shows the values of sorts that had no column (Install size, Release date, Added and the others),
  and keeps the sorted column when the window is narrow. The Platform and Installed headers no longer light up as
  if they sorted.
- At Steam Deck size the search box no longer covers the List view button. On a very small window Group, Show and
  Random game move into a More menu, and the search popup closes after Enter.

### Controller mode
- A new sort, a reversed sort, a new search or a cleared search starts at the top of the list. The sort is
  remembered between launches and the Sort by menu opens on it.
- LB and RB between a theme's tabs keep the search, and Hide category asks first.
- Next and Previous on a game opened from a home row go to the row's next cover.
- The Classic theme shows the Last played label for games never played.

### Theme creator
- **Every setting a theme can hold now has a place in the theme creator.** The settings panel beside the preview
  lists the selected element's settings in groups (its own, Items, Look, Place, When it shows, Motion), so nothing
  needs the Theme file page any more. With nothing selected it lists the theme's own settings: details, palette,
  fonts, the desktop window, sounds, music, colour schemes and console pictures.
- Find a setting (Ctrl+F) by its name, by words from its help, by its key in the file or by the value it holds.
  With nothing selected, a search also lists the elements on the screen whose settings it finds.
- A group first shows what the element sets and the settings used most for its kind; All settings shows the rest.
  The header says how many settings the element sets, and where it sits on the screen.
- A setting that isn't set shows the value in use, dimmed. A setting that does nothing where the element is says
  why, and a number outside its range says what is used instead.
- Click a setting's name for its key in the file, its help and range, where its value comes from and how to take
  it back. Copy an element as TOML, paste over one, or put it back to its kind's defaults in one step.
- While a variant, screen shape, console look or colour scheme is being edited, the panel marks what it changes and
  what another layer overrides, and its reset takes back only what that layer sets.
- Lengths can be read and typed in pixels of the preview's screen, or as shares of the screen.
- A value Lodestar can't read, and any key it doesn't know, is kept in the file as it was. The panel marks it, says
  why, and lets you change or remove it; the Check page's Show goes straight to it.
- When a theme uses a setting newer than its format, saving records which Lodestar it needs.

### Fixes
- In the Details view's game list a favourite's star now follows the game's name, so the console icons at the end
  of the rows line up whether a game is a favourite or not.
- Use on a theme that can't be loaded now says so and keeps your saved theme, instead of switching your choice to
  Lodestar and saying "Theme changed". The theme install report stays open when "Use this theme" can't load the
  theme.
- While your saved theme can't be loaded, picking colours or another theme that can't be loaded no longer replaces
  your choice with Lodestar.
- With Collections hidden in the sidebar, Lodestar no longer opens the collection you had open last time when it
  starts.

## 0.18.5 — 1 December 2026

### PS Vita
- **PS Vita games with their update applied are listed again.** A PS Vita game whose update is installed, or a copy
  of it with the update merged in, carries the update's details, so Lodestar took it for an update without its game
  and left it out, both in Vita3K's installed games and in a ROM folder. Such games are listed again and start in
  Vita3K.
- **One entry for a game that is in Vita3K and in a ROM folder.** A game Vita3K has installed that you also keep in a
  ROM folder (as a folder, a .vpk or a .zip) is listed once, and Play starts the game Vita3K has installed. If an
  earlier version listed the copy as a game of its own, its play time is added to the game's, and its favourite,
  tags and collections are kept. This works even when Lodestar doesn't scan Vita3K's own folder.
- **A .vpk or .zip of a game Vita3K has installed starts it straight away.** Vita3K installs an archive again every
  time it is given one, so Lodestar now starts the installed game by its title id instead.
- Update and DLC archives (.vpk or .zip) are listed with their game instead of as games of their own. An archive
  named only by its title id ("PCSG00291.vpk", say) shows the title stored in the game.
- Vita3K takes an archive or a game folder holding the game with its update merged in for an update, and installs
  it only over the game itself. For such a copy Play now says what to do instead: copy the folder as it is, or
  unpack the archive, into Vita3K's ux0/app folder (Play names the folder), then rescan the library. For an archive
  that holds only the update, it says to install the game in Vita3K first and the update over it.
- For a PS Vita game folder Vita3K hasn't installed, Play says to install the game in Vita3K and rescan the
  library, and how Lodestar then finds it: by itself, through the ux0/app folder you added to your ROM folders, or
  once you switch on the setting it names.

### Controller mode
- **Every achievement of a game.** Open the list from the game's menu (Achievements), or move right past Options on
  the game page and press A. LB and RB show all, unlocked or locked achievements, Y sorts them by unlock date, rarity
  or name, and LT and RT move a page at a time. Press A on a hidden Steam achievement to see what it is; it is hidden
  again when you close the list.

### Sidebar
- **Choose what the desktop sidebar shows.** Settings → Appearance has a new Sidebar block with a tick-box for each
  Library entry (Installed, Favourites, Recently played and the others) and for each section below them
  (Collections, Sources, Platforms, Tags, Genres and the rest). You can also right-click a section's header and
  choose Hide this section, or right-click a Library entry and choose Hide from the sidebar. A section header's menu
  also has Sidebar sections…, which opens the block. Only the sidebar changes: no game is hidden by it, and All
  games is always there. Hiding a section or an entry also lets go of anything picked in it, so it no longer
  narrows the list.

### Themes
- **Each theme list shows the themes made for its mode.** The desktop theme pickers and Add-ons → Desktop themes now
  list only desktop themes, and the controller theme pickers and Add-ons → Controller themes only controller themes.
  Themes made for both, such as Lodestar and the themes you make in the theme creator, appear in both. The theme you
  use stays chosen, even if it was made for the other mode, until you pick another. While the theme lists can't be
  fetched, Add-ons → Browse → Installed also lists a theme made for both modes under Desktop and under Controller.
- A theme you chose that is saved under an older name of the theme, or with other capital letters, shows as chosen
  and "In use" everywhere, and its Theme options and Remove in Add-ons work. A chosen theme that can't be loaded
  shows Lodestar, which is drawn in its place, as chosen. Nothing in your settings is changed.

### Emulation
- **"Choose when playing" offers only what can start the game.** When an emulator action asks which profile to use,
  it lists only the profiles that can start that game, and with a choice of ROMs each ROM gets the profiles that
  start it. A PS Vita game installed in Vita3K now just starts.
- An emulator's own games folder that you switch off in Settings → Emulation keeps its name there ("RPCS3's
  installed games", say), also after a restart.
- An emulator installed as a plain program, shadPS4's Qt launcher included, now uses its usual folders even when a
  leftover "<name>.home" folder sits beside it. An AppImage still uses its own home folder, also when it is found in
  PATH, picked under a name without .AppImage or kept as "Vita3K" in a folder of the same name. RetroArch's settings
  and cores and DuckStation's settings now come from that home folder too, and a game installed into it starts with
  that copy of the emulator.
- When Lodestar couldn't tell in time whether a shadPS4 AppImage is the Qt launcher (on a busy disk, say), it now
  looks again the next time it starts, instead of taking it for the emulator until the file changes.

### Game actions
- **"Open a file" runs a program.** An "Open a file" action that points at a program, such as a game's AppImage, a
  Linux program or a script, once it is allowed to run, now runs it in its own folder with the game's launch options
  and game options, instead of handing it to the desktop, which on KDE refused to start it. A Windows .exe, .bat or
  .msi runs through Proton when the game's Wine prefix and a Proton build for it are known, and otherwise opens
  with the desktop's usual app as before. The same goes for a Link / URI action, or a game's own link, that points
  at a file on this computer. Documents and folders still open with their usual app.
- Edit → Actions says when such an action runs a program, and for a program that isn't allowed to run yet it offers
  Allow it to run.

### Fixes
- **Closing a game from Lodestar lets it save.** Lodestar asked the game and everything that started it to quit at
  the same moment, so the game could be told twice, or be ended by the program that started it (Steam's runtime, a
  Flatpak) before it had finished. RetroArch quits without saving its settings when told twice, so a change made
  inside it, such as an overlay, was lost. Lodestar now asks the game first, once, and what started it once the game
  has quit. A game that is still running after 3 seconds, because a helper program ignores the request or keeps
  starting again, has everything else asked then, so it can still save before it is ended. Gamescope and a
  Flatpak's helpers are asked only after the game has quit, so the game keeps its window while it saves.
- "Start it from Steam" no longer leaves a log that grows for as long as Steam runs, and big logs of programs opened
  from Lodestar are trimmed when Lodestar starts.
- Settings and other windows that were open while Lodestar sat in the tray come back safely on a busy or slow
  desktop, instead of Lodestar closing.
- "Update to …" in Settings shows What's new inside the Settings window, not behind it.
- Desktop shortcuts made while running the AppImage start the AppImage itself, so they keep working after Lodestar
  quits or updates.
- Settings → Games now says that its options don't reach games Steam or Heroic start with their own settings. For a
  library picked under "Applies to", it says what its values reach: for Steam games, only the line each game's
  Launch options give you to paste into Steam.

## 0.18.4 — 30 November 2026

### Emulation
- **Games installed in RPCS3 and Vita3K are found by themselves.** PSN games and other games you install inside
  RPCS3 live in its dev_hdd0/game folder, and Vita3K keeps the games it installs in ux0/app. Lodestar now looks
  there on its own, also when you moved those folders in the emulator's settings and when the emulator is an
  AppImage that keeps its files beside it (portable mode). Settings → Emulation lists these folders as "RPCS3's
  installed games" and "Vita3K's installed games" once they hold games. Game data and patches stay with their game,
  and the PS Vita's own system apps are never listed as games. If you have two copies of an emulator, a game
  installed into an AppImage's own home folder or a portable copy starts with that copy. A game you move from a ROM
  folder into the emulator keeps its place in your library; if the move leaves a ROM folder you added empty, remove
  that folder in Settings → Emulation.
- A ROM folder whose console is set to automatic now also recognises game folders by what is in them, so adding
  RPCS3's dev_hdd0/game or Vita3K's ux0/app by hand finds their games without choosing the console.
- **shadPS4's Qt launcher: games start with the version selected in it.** The launcher doesn't run games itself: it
  keeps the shadPS4 versions you download. Lodestar now reads that list and starts the selected version directly,
  so Start fullscreen works again. With more than one version downloaded, you can pick the version in shadPS4's
  Start options or for one game in Edit → Installation. Versions downloaded in the Flatpak's launcher start inside
  the Flatpak, and an AppImage launcher with its own home folder passes it on, so games keep their settings and
  saves. Until you download a version, games start through the launcher as in 0.18.3. shadPS4 settings… still
  opens the launcher.
- Picking a program for an emulator now warns when it doesn't look like that emulator (a PKG extractor picked for
  shadPS4, say). The program is used anyway. A tool named after an emulator is no longer found as that emulator.

### Fixes
- **shadPS4's launcher starts games under its current name too.** Current shadPS4 releases ship the Qt launcher as
  Shadps4-qt.AppImage. Lodestar took that file for an older shadPS4 build and gave it a fullscreen option it refused
  ("Unknown argument: -f"). It is now recognised as the launcher.
- Lodestar now gives shadPS4 its fullscreen setting as `--fullscreen true` or `--fullscreen false`, the form
  shadPS4's documentation uses.
- "shadPS4 settings…" now opens shadPS4 in its Big Picture mode, where its settings are, when Lodestar starts the
  emulator itself (Shadps4-sdl.AppImage). Before, it only showed a message saying shadPS4 is a command-line
  program.

## 0.18.3 — 29 November 2026

### Fixes
- **PS4 games start again with shadPS4's Qt launcher.** Newer shadPS4 releases ship the launcher as a program of
  its own, and when Lodestar found that launcher it started games with a fullscreen option the launcher refused,
  so nothing started. Lodestar now starts the game through the launcher, which uses its own fullscreen setting.
  The SDL build of shadPS4 and the Flathub version start as before.
- **PS Vita games installed in Vita3K are PS Vita games.** Lodestar listed them as PS4 games and offered shadPS4
  for them. They now show up as PlayStation Vita games and start in Vita3K. Games already in your library as PS4
  games are corrected the next time Lodestar scans their folder.
- Vita3K can only start the games it has installed. For a PS Vita game folder Vita3K hasn't installed, Play now
  says so in plain words: install the game in Vita3K first, then add Vita3K's ux0/app folder in Settings →
  Emulation with PlayStation Vita as its console.

## 0.18.2 — 28 November 2026

### Start at login
- **Start Lodestar when you log in**: turn it on in Settings → General (in either mode) and choose whether Lodestar
  opens in desktop mode, in controller mode or hidden in the system tray. "Hidden in the tray" is offered while
  Lodestar's tray icon is showing; if no tray turns up within 30 seconds, the window opens instead.
  `lodestar --tray` starts it hidden in the tray the same way.

### Updates
- **Go back a version**: when Lodestar updates itself, it now keeps the version it replaced beside the AppImage
  until the next update. Settings → General → Updates, and controller mode's quick menu, then offer **Go back to**
  that version: it is put back without a download, and **Restart now** starts it. Your library and settings stay.
  A theme saved with the newer version may show gaps until you update again, and a setting only the newer version
  knew can be lost if you change settings meanwhile. Going back skips the version you left, so the daily check
  doesn't offer it again; Check now still does. This starts with your next update: updating to 0.18.2 leaves
  nothing to go back to.
- From your next update on, **Restart now** brings Lodestar back in the mode you were using, not the one it was
  started in.

### Emulation
- **RetroArch from Steam works**: Lodestar used to start it in a way that closed it straight away. It now starts
  it the way Steam does, in the Steam Linux Runtime Steam uses for it, also for ROMs outside your home folder.
  Settings → Emulation labels it "Steam", also one whose settings you changed before. If the runtime it needs
  isn't installed, or Steam is set to run its Windows version, Lodestar says what to do instead.
- **Pick a console's emulator in controller mode**: with more than one emulator for a console, an emulated game's
  menu has "Emulator for <console> games". It is the same choice as Settings → Emulation, so both modes use the
  same emulator. In desktop mode the console picker now also lists the automatically chosen emulator by name, so
  you can keep it even if Lodestar would later choose another.
- **Play with lists every emulator** for a game, also ones that can't start yet, marked as not allowed to run,
  can't start yet or program not found instead of being left out. In controller mode, choosing one that isn't
  allowed to run yet allows it and starts the game, and Play with can put a game back on the emulator it would
  use automatically.
- **An emulator you added whose program is gone** is marked "program not found", is never chosen automatically,
  and Play says where the program was expected instead of quietly starting another emulator.
- **Removed emulators stay removed** after a restart, also one you added yourself that Lodestar finds on its own
  as well, and one installed more than once: Remove on its row now removes every copy (they stay installed).
  ROM folders that used a removed emulator go back to the automatic one. Deleting a profile always removes it now.
- If an emulator you open from Lodestar to change its settings fails straight away, Lodestar says so, with the
  last lines it printed and where to find its log. When a game or emulator can't start because your system blocks
  the sandbox it needs, Lodestar now says that in plain words.

### Fixes
- **Lodestar added to Steam no longer counts itself as a running game.** With Lodestar added to Steam as a
  non-Steam game (for Steam Input or Big Picture), the Steam wrapper that started it looked like a running Steam
  game, so the controller stayed off in desktop mode for the whole session. A real game running elsewhere still
  holds the controller back, as it should.
- **Steam's leftover programs no longer keep the controller off.** When Lodestar had started Steam and was then
  closed and opened again, some of Steam's own background programs, such as a web helper left running after Steam
  closed or crashed, could still count as a running game, so the controller stayed off in desktop mode. Lodestar
  now recognises them as Steam's.

### Themes
- **A theme Lodestar can't fully read still loads.** One value Lodestar couldn't read, or a part of a kind it
  doesn't know (from a newer Lodestar, say), used to cost the whole theme, and you got Lodestar's own theme
  instead. Now only what it couldn't read drops out and the rest of the theme draws; it stays in the file as it
  was. A theme.toml with a syntax error still can't be used.
- **Theme folders**: in Add-ons → Desktop themes and Controller themes, a folder holding several themes in
  subfolders, such as a cloned git repository, now gives you each of them under its own name. A folder Lodestar
  can't use, such as one whose theme.toml can't be read or one with no theme in it, used to be left out without a
  word; it is now listed under "Themes that can't be read" with the reason, and most can be removed from there.
- **Safer with themes from other people**: Lodestar reads every installed theme when it starts, so one broken or
  hostile theme folder could hang it or use up its memory, even if that theme wasn't in use, and a theme could ask
  for amounts that stalled drawing. Lodestar now reads a theme.toml only when it is an ordinary file of at most
  4 MB inside the theme's folder, and holds the counts, sizes, gradients and text a theme asks for to a sane range
  as it loads. Built-in themes and imported Playnite themes stay well inside these limits.
- **A theme uses only the files in its own folder** for its pictures, videos, fonts, sounds, music and console
  pictures. A path that leads elsewhere (an absolute path, one starting with `~` or holding `..`, a link out of
  the folder) and a file in a hidden folder are not used, just like a missing file. Lodestar's own artwork a theme
  shows, such as `{art.cover}` or `{collection.hero}`, works as before. If a theme you made yourself pointed
  outside its folder, copy those files into it; the theme creator's Check page names them.
- **Sharing a theme as a .zip leaves out Lodestar's own records**, such as where on your computer an imported
  theme was imported from. They used to go into the .zip, also from a copy of an imported theme. Adding a .zip
  someone shared leaves them out too.
- **Theme options of imported Playnite themes** (in Settings) are now offered only for themes imported on this
  computer: a theme folder copied in by hand from another computer shows no options until you import that theme
  here. Themes already in your themes folder when you update keep their options.
- **Palette names**: a theme's colours, sizes and spacings can name a palette entry instead of a value, such as
  `"@accent"`, `"@accent/80"` for the accent at a set transparency, or `font_size = "@big"` with `big` a name of
  the theme's own in `[palette]`. Changing the entry changes everything that names it. The built-in themes now
  name their palette colours this way.
- Much of this release is groundwork for a settled theme file format. The built-in themes and imported Playnite
  themes look as they did, and Lodestar reads older theme files without changing them on disk. A theme it writes
  from now on (saved in the theme creator, imported, or changed through its options) uses the new format, which
  earlier versions of Lodestar can't fully read. Many keys have new names and shapes; the older ones are still
  read, and the theme documentation lists both. A few older forms are no longer read: the key `licence` (write
  `license`), the Shortcuts library's old name Desktop in pictures and rules (`logos/Desktop.png`,
  `{game.source} == Desktop`), and a colour scheme's `swap` list.

### Theme creator (early preview)
The theme creator is an early preview; a much fuller version is being worked on.
- **Palette colours**: changing a palette colour now changes only the colours that use it: colours picked from
  the palette from this version on, and the colours of a copied built-in theme. Before, it also changed every
  colour that happened to match, so the "Elements in a palette colour change with it" switch is gone. Themes made
  or imported before keep their own colours. A colour scheme recolours the same way, so in a theme made with an
  earlier version, element colours stay as they are under a scheme until you pick them from the palette.
- **Renaming an element keeps its edits**: changes made for one variant, screen shape or console followed the
  element's name, so renaming the element quietly stopped them applying, and two elements with the same name were
  both changed. Each element now has its own id and those changes follow it. Themes made with earlier versions
  keep their edits, and the Check page flags two elements that share an id.
- **The Check page says what Lodestar couldn't use**: the parts and settings it couldn't read, with the reason
  (they stay in the file as they were), the values it brought into range, and the files a theme names outside
  its folder. Select such a part and the panel shows a set-aside setting with a "Use the default" button, or a
  part Lodestar can't read as read-only text.

## 0.18.1 — 27 November 2026

### Game pages
- **Just the background at the top of game pages**: Settings → Appearance → Game page → "Show the logo or name over
  the background" turns off the game's logo, or its name for games without one, on game pages in the Details view.
- **Hide it for one game**: in Arrange mode (the four arrows on a game's page), **Hide logo** leaves that game's logo
  off its page. **Show logo** or **Reset logo** brings it back.

### Fixes
- **The controller works in desktop mode again after Lodestar starts Steam.** When a Steam game launched from
  Lodestar also had to start Steam, Steam kept counting as a running game, so the controller stayed off in desktop
  mode until Steam was restarted.
- Steam Remote Play is now treated as game streaming, so the controller waits while you stream.

## 0.18.0 — 25 November 2026

### Controller
- **Use a controller in desktop mode**: move through the library and the sidebar with the D-pad or left stick, A to
  play or press, B to go back, X for the game's menu, Y to search, Start for the main menu, View to switch between
  Details, Grid and List, LB / RB for All, Installed, Favourites and Recent, and the triggers to jump a page. Menus,
  dialogs and Settings work too, with a clear highlight showing where you are. It only responds while Lodestar is in
  front and no game is running, so presses meant for a game never reach it. Turn it off in Settings → Controller →
  "Use the controller in desktop mode".
- **Choose what controller mode shows**: Settings → General → Categories lists every filter, platform, store and
  collection. Hide the ones you don't want, or add ones your theme doesn't show, such as **PC Games** with PC (Linux)
  and PC (Windows). Highlight a category and open the menu to hide it in one step. Mouse users find the same list in
  desktop mode under Settings → Controller.

### Library
- **Games no longer in your Steam library** (for example ones you played through EA Play after the subscription
  ended) are marked "Not in your Steam library" and offer **Open in Steam** instead of an install that fails. Find
  them under Not installed. This needs your Steam Web API key in Settings.
- The "Desktop" library is now called **Shortcuts**: games from your app menu that belong to no other launcher.
- Leftover second copies of games from before 0.17.2 are folded into the real game, keeping their play time and the
  pictures you picked.
- A game's right-click menu now also has Links, Open install folder, Create desktop shortcut and Calculate install
  size.

### Artwork
- **A welcome step on the very first start** recommends a free SteamGridDB key, so covers, backgrounds and logos show
  up for all your games, including emulated games and shortcuts, from the start. It appears once, never after
  updates, and "Skip for now" says where to add the key later.
- **Far more covers for emulated games without a key**: when GitHub's hourly limit runs out during a big download,
  Lodestar still finds libretro's console covers by the game's exact name.
- New installs ask IGDB before GOG for PC game artwork and details.

### Themes
- **Improved theme creator imports**: imported Playnite themes look much closer to their originals. Desktop themes
  get their selected rows, panels, list columns, facts boxes and darkened art. Fullscreen themes get their own
  buttons, game pages, filter strips and hint rows.
- Imported Playnite fullscreen themes have a **Show game titles** option, off by default as in Playnite.

## 0.17.2 — 25 November 2026

### Fixes
- **No more second copies of games** added to Steam or the app menu by another launcher (Faugus, Heroic, Lutris):
  they showed up again after Lodestar finished looking up Steam game names.
- **The right pictures for new games**: a newly found game could show the pictures of a game you had removed. Lodestar
  tidies this up by itself, and games that got someone else's pictures fetch their own again.

### Themes
- **Delete your own themes** in the theme creator: the bin next to Edit in "Your themes".
- A new theme started from one of yours is called "My Northline 2" instead of "My My Northline".
- Settings → Appearance → **Get more themes** opens the theme list straight away.
- Imported Playnite themes with filter tabs show "LB Tabs" in the help bar, and their tabs no longer run under the
  theme's LB / RB pictures.

## 0.17.1 — 25 November 2026

### Updates
- **Lodestar updates itself** when you run it as an AppImage: it tells you when a new version is out, shows what's
  new, and installs it in one click (the download is checked before it replaces anything; your library and
  settings stay as they are). Updater apps such as Gear Lever can update it too.
- **You decide**: switch automatic checks off in Settings → General → Updates, check whenever you like with menu →
  Check for updates…, or skip a version you don't want.

### Steam
- **Works with the new Steam beta**: Steam games keep their details, and games you haven't installed show again.
- Steam games you haven't installed now show even when Steam's own files don't name them; Lodestar looks their names
  up in the background.
- With your Steam Web API key (Settings → Libraries → Steam, or Settings → Achievements), Lodestar lists every Steam
  game you own, including ones you never started on this PC.
- With several Steam accounts on one PC, Lodestar uses the account that owns your installed games.

### Dialogs
- **Every dialog has its buttons in the same place**: the main button at the bottom right next to Cancel, other
  actions on the left, with room under them. In their own windows the buttons are never cut off, at any size.

## 0.17.0 — 24 November 2026

**First public release (alpha).**

Lodestar is a game launcher for your whole library, from desk to couch, built for Linux.

### Your library
- Finds your games by itself: Steam (with non-Steam shortcuts), Heroic (Epic, GOG, Amazon), Lutris, Bottles,
  Faugus, itch, Minecraft launchers, Moonlight, store launchers inside Wine prefixes (Battle.net, EA app, Ubisoft
  Connect …), desktop entries, your ROM folders and your own RomM server.
- Desktop mode in the spirit of Playnite: sidebar, cover grid, list and details views, search, filters, grouping,
  collections, statistics and full game editing, with artwork and descriptions from many sources.
- Achievements: Steam achievements read from the Steam app's own files, and RetroAchievements with your own Web API
  key; counts on covers, in the list and in controller mode.

### Controller mode
- Fullscreen and driven entirely by a gamepad, with an in-game menu while you play.
- Built-in themes with Lodestar's own console artwork: Lodestar, Shelf, Classic, Lodestar Ambient, Fullscreen,
  Top Bar, Single Row, Meridian, Atlas and Northline.
- The theme creator: make your own theme on a live preview of your library, with colour schemes, variants,
  layouts for other screen shapes and per-console looks, and share it as a .zip. Making themes by hand: THEMES.md.
- Playnite themes can be imported.

### Playing
- Emulation: finds your emulators, recognises ROMs, checks BIOS files, and lets you pick the emulator per console
  or per game.
- Launch options and game options (Gamescope, MangoHud, GameMode …), and store launchers kept out of sight while
  their game runs.
