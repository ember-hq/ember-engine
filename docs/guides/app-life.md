# Away and back: the app's life

Players leave a game in the middle: they switch tabs, minimise the window,
press the phone's home button, close it. Ember tells your game when that
happens, so it can **save before it is gone**, **pause and go quiet**
while nobody looks, and **know how long it was away** when the player
comes back (a garden that grew overnight).

You can try all of it on your computer: in a browser tab, and with the
game's window.

## Save when the game leaves

Add these functions to any script. Each is called on every node that has
it, at the start of the frame after the change, even while the game is
paused.

```lua
function app_paused(self)            -- the game went to the background
  storage.set("garden", garden)
end

function app_resumed(self, away)     -- back, after `away` seconds
  grow(away)
end

function app_focus(self, focused)    -- the window or tab got or lost the keyboard
end

function app_quit(self)              -- the window is closing: its last frame
  storage.set("garden", garden)
end
```

**Save in `app_paused`.** A phone or a browser may close a game that is in
the background without giving it another frame. `app_quit` comes only when
the player closes the window on a desktop; a browser tab that is closed
first hides, so it gets `app_paused`.

What "in the background" means:

| Where | Paused when | Focus |
|---|---|---|
| Browser | the tab is hidden, the page is left | the tab has the keyboard |
| macOS | the window is minimised or fully covered | the app is in front |
| Windows, Linux | never (only the focus is known) | the window is in front |
| Phones (later exports) | the home screen, a call, the screen locked | — |

## Grow while away

`app.time_away()` is how long the game was last away, in seconds of the
real clock:

- in `ready`, **the time since the game last ran** (0 the very first
  time), even if it was closed for a week;
- after a pause, the time from the pause to the return (also given to
  `app_resumed` as `away`).

So two lines cover both cases:

```lua
function ready(self)
  load(self)
  grow(app.time_away())     -- closed since the last time
end

function app_resumed(self, away)
  grow(away)                -- back from the background
end
```

Ember remembers when the game was last seen in the game's own saves
(`storage`, the key `ember-last-seen`): at start, on a pause, when it
closes, and every minute. Do not use that key yourself.

For a time to keep in a save, `app.now()` gives the clock: seconds since
1970. A player can set the clock back; treat a time earlier than the one
you saved as no time at all (`app.time_away()` already does).

## Pause and mute while hidden

Two project settings, both off by default, in `game.eproject`:

```ron
pause_when_hidden: true,   // only `always` nodes run while hidden
mute_when_hidden: true,    // every sound and music goes quiet
```

Your nodes hear `app_paused` first, then the game pauses and goes quiet;
on the way back the game wakes and the sound returns before they hear
`app_resumed`. If your game was paused already (its own pause menu), it
stays paused. While paused, `process` does not run, so grow by `away` in
`app_resumed`, not frame by frame.

A browser stops drawing a hidden tab anyway; these settings matter most
on desktops (a minimised window keeps running) and phones.

The frame after the game comes back always has a `dt` of 0: physics does
not jump a whole night ahead.

## A shake

`app.vibrate(ms)` shakes the phone for `ms` milliseconds (40 if left out).
It works in Android browsers today; it does nothing on desktops and
Safari.

## Other things you can ask

| Call | |
|---|---|
| `app.is_paused()` | the game is in the background now |
| `app.is_focused()` | the window or tab has the keyboard now |

## In the editor

Playing in the editor, your scripts hear the editor's window lose and get
the focus, and hide (macOS). Play neither pauses nor mutes for it. The
editor itself copies your unsaved work (autosave) as soon as its window
loses the focus.

## In Rust

A Rust node gets the same events in `Node::app_event(event, ctx)`
(`AppEvent::Paused`, `Resumed { away }`, `FocusChanged(bool)`,
`Quitting`), and reads `ctx.tree().app_life()`. A test plays them with
`Input { app: AppState { hidden: true, .. }, .. }` and a clock of its own
(`tree.app_life_mut().set_clock(...)`).

## Try it

`crates/ember-player/appcheck` is a clearing whose saplings grow a ring a
minute, while it plays and while it is away. Space or a click plants a
sapling.

- Natively: `make player PROJECT=crates/ember-player/appcheck`. Minimise
  the window (macOS) or close it, and come back a few minutes later.
- In a browser: `make player-web PROJECT=crates/ember-player/appcheck`,
  then `make player-serve PROJECT=crates/ember-player/appcheck` and open
  http://localhost:8000. Switch to another tab and back.

See ADR-123 for how each platform reports it.
