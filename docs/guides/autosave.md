# Autosave and crash recovery

The editor does not lose your work. While something is unsaved, it keeps
a **recovery copy** of it. If the editor crashes, or you force quit it,
the next time you open that game it asks if you want the work back.

An autosave **never writes your game's files**. The copies live in the
editor's own folder, and your scenes and scripts change only when you
press Save.

## What you see

After a crash, opening the game shows a small question:

- **Restore** opens the scene and scripts again, as unsaved changes. The
  title shows them as changed, and nothing is written until you Save.
- **Discard** deletes the copies.
- **Later** (Esc) keeps them. The editor asks again at the next start.

The question says which files were not saved, when, and if one of them
**changed on disk** after the work began (for example you edited it in
another program). Saving after a restore then replaces that newer file, so
look first.

A normal Save, closing the game with Don't save, or a clean quit removes
the copy. A copy is never kept for work you saved.

## Settings

Editor Settings (⌘, or Ctrl+,) › General › **Saving**:

| Setting | Default | |
|---|---|---|
| Autosave a recovery copy | on | Off keeps no copies (and deletes the ones held). |
| Copy every | 30 s | 15 s, 30 s, 1 min or 5 min. |

A change is also copied about two seconds after you make it, so a crash
loses very little. Nothing is written while nothing is unsaved, so an idle
editor costs nothing.

In `settings.json` (the editor's folder) these are `general.autosave` and
`general.autosave_seconds` (kept between 5 and 600).

## What is covered

- The open **scene**, and every **script** with unsaved typing.
- Not covered: the Sprites and Tiles tabs' sheets, and undo history (after
  a restore, Undo starts from the restored state).

## Good to know

- **Two editor windows** on the same game: a copy made by a window that is
  still running is never offered to the other one.
- **Moved game**: copies made under the old folder are offered when you
  open a game of the same name from its new place.
- **Deleted game**: its copies are kept 30 days, then removed.
- **A damaged copy** is skipped with a short message; the editor does not
  crash and the other files are still restored.
- Only one scene is open at a time. If two scene copies are waiting (you
  chose Later once), the newest is restored and the other stays for the
  next start.
- The editor is a desktop program; there is no web editor, so there is no
  web autosave. (A game exported for the web is not affected.)

## Where the copies are

In the editor's folder, `recovery/`, next to `settings.json`:

```
recovery/<game>/<session>/manifest.json   what the copies are
                          lock            the editor's process id
                          <hash>.copy     a scene (its normal saved text) or a script
```

A scene's copy is the same text a Save would write, so you can open it
in a text editor if you ever need to rescue it by hand. The editor's
folder is `~/Library/Application Support/Ember` on macOS, `%APPDATA%\Ember`
on Windows and `~/.config/ember` on Linux (or `$EMBER_EDITOR_HOME`).

See ADR-112.
