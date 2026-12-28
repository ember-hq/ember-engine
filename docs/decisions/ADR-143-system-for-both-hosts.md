# ADR-143: What a window asks of the system, the same under both hosts

Status: proposed 2026-12-28 (engine v0.4.x; the first piece of stage 5
of ADR-134: the editor and the player on wgpu).
Move this page to the design notes' decisions page when it is accepted.

## Context

The wgpu backend has a window of its own since ADR-139: a winit window
with keys, mouse, wheel, touches and gamepads. What a game asks of the
system around its window (ADR-093) it left for "the editor's stage",
and the editor uses all of it:

| | macroquad's window | the wgpu window, before |
|---|---|---|
| `PlatformRequest::CopyText` | copies | dropped |
| `Input::pasted` | Cmd or Ctrl+V | never filled |
| `Input::files` (dropped files) | yes | never filled |
| `PlatformRequest::SaveFile`, `Input::exported` | the Downloads folder | dropped, never filled |
| pointer shapes | 12 | 8, the other 4 shown as the arrow |
| window icon | 16, 32 and 64 px | the 32 px one |
| `Input::touch_screen` | a phone's build | never set |

ADR-136 had already said where the code behind the left column
belongs: reading gamepads, the clipboard, the file dialogs and the
Downloads folder "are in the macroquad crate and are not macroquad's.
They move to where a second host can use them when there is one."
Gamepads moved with ADR-139 (`ember-gamepads`). This page moves the
rest and gives the wgpu window the left column.

## Decision

### A crate for what is no window library's

`crates/ember-platform` holds the calls to the system that have nothing
to do with which library opened the window, and both hosts use it:

- `files`: the Downloads folder, a safe file name, a path that never
  writes over a file, the save itself (`save_in`, `save`), a file's
  bytes as text under 4 MB (`as_text`), and a dropped path read
  (`read_dropped`). All of it moved from the macroquad crate's
  `platform.rs` with its tests, except the last, which is new: miniquad
  hands a dropped file's bytes over, winit only its path.
- `clipboard`: the clipboard itself (below) and the rule for a paste.

It depends on `ember-core` and `ember-input`, like `ember-gamepads`
beside it, and `make gates` knows it: both hosts may use it, and it is
the one crate that may name the clipboard library.

What stays in each host is what is that window library's: fullscreen,
the pointer's shape, miniquad's list of dropped files, and the whole
web side (the `ember_platform.js` plugin and its bindings), which is
the macroquad host's until the web moves (ADR-134, stage 7). The
macroquad crate still exports the names that moved.

### The clipboard is arboard's

Three ways were looked at.

| | our own code, moved | arboard 3.7 | copypasta 0.10 |
|---|---|---|---|
| licence | ours | MIT or Apache-2.0 | MIT or Apache-2.0 |
| what it brings (licences) | nothing new | clipboard-win and error-code (BSL-1.0), wl-clipboard-rs (MIT or Apache-2.0), tree_magic_mini, nom, os_pipe (MIT), petgraph, fixedbitset (MIT or Apache-2.0) | clipboard-win and error-code (BSL-1.0), smithay-clipboard, x11-clipboard and two Wayland protocol crates (MIT) |
| entries added to `Cargo.lock` (389 before, and one for the new crate) | 0 | 4 for text alone, 10 with Wayland's own protocol | 10 |
| of which second copies of a crate already here | 0 | 1 (objc2-app-kit 0.3 beside winit's 0.2) | 3 (smithay-client-toolkit, calloop, calloop-wayland-source) |
| macOS | yes (NSPasteboard) | yes (NSPasteboard) | yes (NSPasteboard) |
| Windows | no code to move | yes | yes |
| X11 | no code to move | yes, on a connection and a thread of its own | yes, the same way |
| Wayland | no code to move | the data-control protocol where the compositor has it, else X11 through XWayland | the core protocol, on every compositor |
| what it needs of the window | | nothing | on Wayland, the window's own display |

(Counted by adding each to this workspace and reading the lock file,
which covers every system. Of arboard's ten, a macOS build uses two:
arboard itself and the second objc2-app-kit.)

**Our own code is macOS only.** The macroquad crate reaches
NSPasteboard through miniquad's Objective-C macros, because miniquad
0.4.11's own macOS clipboard is empty functions. A shared crate may
not name miniquad; written again on objc2 (which winit already brings)
it would add no crate. But on Linux and Windows there is nothing to
move: the macroquad host calls miniquad there, and miniquad's
clipboard is reached through its own open window (on X11 the text
copied is also served from that window's event loop). A winit window
cannot borrow it. Selection code of our own for X11 and
Wayland is a library's worth of work, and none of it could be tried on
the one machine this was written on.

**arboard is taken**, text only (its pictures are a feature left off),
with its `wayland-data-control` feature.

- One library answers on the three desktops, behind three calls. It
  needs nothing of the window: it can serve both hosts, and a tool
  with no window at all.
- Its licence and those of what it brings are all permissive. BSL-1.0
  is new to the tree; it asks for nothing in what is shipped.
- copypasta's Wayland is the better one where it works: the core
  protocol every compositor has. It needs the window's display
  pointer, which only the winit host could give, and its lock entries
  are mostly second copies of what winit already brings at another
  version. If arboard falls short on a Wayland desktop (see Open),
  smithay-clipboard on winit's display is the way, behind the same
  trait.

It is named by `ember-platform` only, kept there by the same kind of
gate as winit, wgpu and gilrs.

**Which host uses it where.** The wgpu window: everywhere. The
macroquad window: on macOS, in place of its own NSPasteboard calls, so
there is one copy of that; on Linux and Windows it keeps miniquad's
clipboard, which works through miniquad's window and is not ours to
move. On the web nothing changes.

The clipboard is opened at its first use and kept for as long as the
window lives. On Linux what was copied is served by the program that
copied it, so a clipboard dropped at once would take the text with it.

### A paste is a rule, written once

A desktop window is sent no paste event: the player presses Cmd+V
(macOS) or Ctrl+V and the window reads the clipboard itself. The rule
was in the macroquad host, read from macroquad's keys. It is now
`ember_platform::pasted(input, board)`, read from the frame's `Input`,
which both hosts have:

- V pressed this frame, with Command (macOS) or Control held. Held is
  down, or pressed or released this frame: a quick Cmd+V can press and
  let go of Command inside one frame.
- Then the clipboard is read, and an empty one is no paste.

So `Input::pasted` is filled on the frame V goes down, under both
hosts, and the editor's fields and its shell see it as they did.
`board` is a trait of two methods (`TextBoard`); the tests use one of
their own, and the real clipboard is touched by one test only, which
runs when asked for and puts back the text it found.

`Platform::pasted` (the macroquad crate) now takes the frame's input.

### Dropped files and saves

winit tells of each dropped file in an event of its own, with its
path. The wgpu host keeps the paths until the next frame, reads each
as text (`read_dropped`) and puts them in `Input::files`, oldest
first. A file that is not text, is over 4 MB, is a folder or cannot be
read is left out and said why in the log. A file too big is told from
its size, before it is read.

`PlatformRequest::SaveFile` writes to the Downloads folder under a
safe form of the name, never over a file, and the next frame's
`Input::exported` says where it went or why it did not, once. The
same code as under macroquad.

The wgpu host matches a game's requests one by one, with no
catch-all: a new request cannot be dropped without a word.

### Shapes, the icon, touch screens

- **Every pointer shape has winit's namesake.** Both sets follow CSS.
  The diagonal resizes, busy and help were shown as the arrow. A
  request for the shape already shown is not sent again, as under
  macroquad.
- **The icon is one picture for each place winit has.** miniquad took
  the three sizes and gave each system all it wanted. winit takes one
  picture for the window and, on Windows, one more for the taskbar.
  So: on Windows the 16 px picture in the title bar and the 64 px one
  in the taskbar and the window switcher, which is what miniquad did;
  on X11 the 64 px one for every use, scaled down by the window
  manager, where miniquad handed over all three. macOS and Wayland
  show no window icon under either host (the Dock shows the
  application's). The 32 px picture has no place under winit.
- **A touch screen is known from the first finger.** winit has no way
  to ask whether a desktop's screen takes touches, so
  `Input::touch_screen` turns true at the first touch event and stays;
  a phone's own build says it from the start. The macroquad host says
  it only on a phone's build.

### What stays as it was

- `PickFile` does nothing on a desktop: files are dropped on the
  window.
- A desktop window has no safe area: the wgpu host answers the trait's
  default, none, as macroquad's does there.
- The editor and the player still open macroquad's window. Making the
  wgpu window the default, the facade's `run` functions, a native file
  picker and typing with an input method are the rest of stage 5.

## What was checked

### Tests with no window

None of these opens a window, reads the real clipboard or writes to
the real Downloads folder.

- `ember-platform` (8): a safe name, a path that never writes over a
  file, a save that says where it went or why not, the Downloads
  folder and the home folder without one, text under 4 MB, a dropped
  path read by its name (a folder, a missing file and one too big left
  out, the last without being read). The paste rule for each system's
  keys: the command key held, V alone, both held since an earlier
  frame, the command key let go within the frame. A paste reads the
  clipboard only when asked, and an empty one is no paste.
- One more there runs only when asked for
  (`cargo test -p ember-platform -- --ignored`): it copies a line to
  the real clipboard, reads it back through a second clipboard, and
  puts back the text it found. It passes on macOS.
- `ember-host-winit` (13, where it had 8): text copied is pasted on
  the frame of the shortcut and not on the next; winit's dropped-file
  events become `Input::files` once, in order, the text ones only; a
  save lands in a folder of the test's own, is told on the next frame
  once, goes beside a file of the same name, and says why when the
  folder is gone; the twelve shapes have twelve different winit
  shapes; the icon's picture for each system; a finger seen makes the
  screen a touch screen for good.
- `make gates` and `make check-web` pass. GitHub's CI runs clippy and
  these tests on Linux, Windows and macOS.

### By hand, on one Mac

A scratch game whose script prints what `input` receives, played with
`ember-editor play <game> --window --backend wgpu`. The keys were
pressed and the files dragged through the system's own input (the
desktop's automation, not events made inside the program).

- **Copy.** C made the script call `clipboard.copy`: the system's
  clipboard then held the line (read back with `pbpaste`).
- **Paste.** Cmd+V, twice: `input.pasted()` gave that line, on one
  frame for each press.
- **Save.** E made the script call `files.export`: `files.exported()`
  answered on the very next frame with a path in the Downloads folder
  and no error.
- **Dropped files.** A text file dragged from the Finder onto the
  window: `files.opened()` gave its name and its 37 bytes. A file of
  64 random bytes: left out, and the log said "left out, not text".

The same game with `--backend macroquad`, since its macOS clipboard
changed: copy, paste and save gave the same, and the second save was
written beside the first as `… (2).txt`.

A scratch program on the winit host asked for each of the twelve
shapes in turn, the pointer resting on its window, while the system's
current cursor was sampled: twelve different pictures, and the arrow
for the default.

What the clipboard held was saved before each trial and put back
after, in all its forms.

### Not tried

- **Linux and Windows.** Nothing was run by hand on either. CI
  compiles the code and runs the tests there; that the clipboard
  answers on X11, on Wayland and on Windows is arboard's word, that a
  drop arrives is winit's, and the icon was seen on neither.
- **A touch screen.** There was none: the test hands the host winit's
  own touch event.
- **The icon on macOS**, which shows none.
- **A drop on macroquad's window** was not tried again after the move.
  Its code changed only in where `as_text` lives.
- **The saved files were not read back.** The shell the trials were
  run from may not read the Downloads folder: that the files are there
  is the write's own answer and the path it gave.

## Open

- **Wayland.** arboard's own way needs a compositor that has the
  data-control protocol (its README names which); elsewhere it goes
  through X11, and so through XWayland. A desktop without the protocol
  is the one to try by hand before the editor opens the wgpu window by
  default, GNOME's first. If it falls short there, smithay-clipboard on
  winit's display is the way, behind `TextBoard`.
- **Two clipboards on Linux and Windows.** The macroquad window keeps
  miniquad's there, the wgpu window uses arboard. One is left when
  the desktop opens the wgpu window only.
- **Text copied is lost when the game quits** on a Linux desktop with
  no clipboard manager, as under miniquad: the program that copied it
  serves it.
- **The shortcut is told by where V sits**, as under macroquad: a
  host's keys are places on the keyboard, and the editor renames them
  by the layout afterwards (v0.4.2). A game on a layout that moves V
  pastes with the key where QWERTY has it.
- **X11 gets one size of the icon**, and the 32 px picture is used
  nowhere. Giving a window manager all three would be code of our own
  on the window's raw handle.
- **Found on the way, and fixed after this page:** a wgpu window that
  is covered by others is not paced by the display, and the loop spun:
  the scratch game drew about 3,900 frames a second for twenty minutes
  behind another window, on most of a core. This page first said macOS
  tells such a window nothing. That was wrong: macOS says it is
  hidden, and ADR-139's wait was meant for it. The wait never
  happened, because the loop asked for a redraw each turn and on macOS
  the asking wakes the loop at once. The loop now asks only when a
  frame is due, every 16 ms. A scratch window on this Mac, counted
  each second: 120 frames seen (the display's rate), then hidden about
  19,000 before the fix and 60 after, at 2 to 4% of a core in a debug
  build. Not tried: a sleeping screen, a minimised window, Linux and
  Windows, where the same code runs.
- The rest of stage 5: the editor and the player on this window by
  default, a native file picker, typing with an input method.
