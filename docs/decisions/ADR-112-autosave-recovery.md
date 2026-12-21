# ADR-112: Autosave keeps recovery copies in the editor's folder, never in the game

Status: proposed 2026-12-21 (engine v0.5, round D9).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

The editor holds unsaved work in memory: one scene and the scripts being
typed. A crash or a forced quit loses it. Autosave must fix that without
ever changing a game's own files behind the user's back (a game is
usually in git; a surprise change to `main.escene` is worse than a loss).

## Decision

1. **Copies, not saves.** An autosave writes a *recovery copy* in the
   editor's own folder, `<config folder>/recovery/`, next to
   `settings.json`. It never writes under the game's folder, and never
   changes the document's saved state, so the title and Save keep their
   meaning.
2. **No second format.** A scene's copy is `Document::to_scene().to_ron()`,
   the text a Save writes. A script's copy is its text. Restoring a scene
   reads it like any scene (`Document::open_recovered`), marked unsaved.
3. **Layout and ownership.** `recovery/<project key>/<session>/` holds
   `manifest.json`, `lock` and the `.copy` files. The key is a hash of the
   project's path. A *session* is one running editor; its folder exists
   only while it has unsaved work, and its `lock` holds the process id.
   A session folder found at start whose process is gone is a crash's
   leftover and is offered; one whose process runs (a second window) is
   not. On systems without a process check the lock's time is a heartbeat.
   Each editor only ever writes its own session folder, so work waiting
   behind a "Later" is never overwritten.
4. **When.** Every N seconds (`general.autosave_seconds`, default 30, 5 to
   600) while something is unsaved, and about 2 seconds after a change
   settles. A scene is serialised only when its revision moved, a script
   only when its text did; with nothing unsaved a frame costs a few
   comparisons and no file is touched. Every write is a temp file renamed
   (`ember_assets::storage::write_file`).
5. **When copies go.** Saving, dropping work on purpose (Don't save), a
   quit, turning autosave off. Back to the start screen with unsaved
   scripts keeps their copies (the editor drops those silently), and
   releases the lock so the next open offers them.
6. **The question** (the editor's existing small alert): Restore, Discard,
   Later. It says which files, when, and if a file changed on disk since
   the work began (the file's time and size are recorded when the work
   first became unsaved). It never shows a path. A damaged manifest is set
   aside (`.bad`) with a status line; a damaged copy is skipped.
7. **Moved and deleted games.** A copy whose game folder is gone is
   offered to a game of the same name opened from another place; else it
   is kept 30 days and removed.

## Not decided here

The Sprites and Tiles drafts, and the undo history, are not copied. The
editor is desktop only, so there is no web variant.

## Consequences

An autosave cannot damage a game. The cost is a small folder of copies in
the editor's folder, and a process-id check that can be wrong only if a
crashed editor's id is reused by another program (the copy then waits
until that program ends).
