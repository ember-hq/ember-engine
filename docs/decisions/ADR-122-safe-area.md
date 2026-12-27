# ADR-122: The safe area comes from the platform in window pixels, and the UI keeps inside it

Status: proposed 2026-12-27 (engine v0.5, round H2).
Move this page to the design notes' v0.5 decisions page when it is accepted.

## Context

Phones cover parts of their screen: a notch or a camera island, rounded
corners, a home bar. A HUD anchored in a corner lands under them. Ember
games reach phones through the web build now and through exports later
(rounds H4 to H6), and must be built and tried without a phone (Xcode and
the Android SDK come with the exports). How a virtual resolution fills a
screen of another shape is already chosen (`fit`, `max_canvas`, ADR-041
and v0.4 H2); this round adds the safe area and the orientation.

Browsers give the covered parts as CSS `env(safe-area-inset-*)` when the
page asks for `viewport-fit=cover` (the player's page does). iOS and
Android give the same four numbers natively. Desktop windows have none.

## Decision

1. **Insets in window pixels, from the runner.** `MainLoop::set_safe_insets`
   gets `Insets { top, right, bottom, left }` (a new `ember_core::math`
   type) in the pixels of `resize`, once before the first frame and when
   they change. The macroquad runner asks its `Platform` each frame: on
   the web the `ember_platform.js` plugin (version 4) reads the four
   `env()` values from a hidden probe element, again after a resize, an
   orientation change or fullscreen, and scales them from CSS pixels to
   the canvas's (high DPI); natively they are zero. A phone export's
   runner gives its own the same way.
2. **The loop makes it a rectangle in screen units.** `SceneLoop` takes
   the window less the insets through the letterbox camera into canvas
   units, inside the viewport (`safe_area::safe_rect`), and sets it on
   the tree each frame (`NodeTree::safe_area`, `None` for the whole
   screen). A canvas inside bars may already be clear of the notch; then
   the safe area is the whole canvas. Nodes read
   `NodeContext::safe_area()`, scripts `window.safe_area()` (position,
   size, and how far in each side is) and `window.orientation()`.
3. **The UI keeps inside it by itself.** `UiRoot` gets `safe_area` (on by
   default): it lays its controls out in the safe area instead of the
   viewport, so anchors, touch sticks and their touch zones move in with
   no change to a scene. A backdrop that should reach under the notch
   goes under a second `UiRoot` with `safe_area` off, or in the world.
   On a desktop the safe area is the whole screen, so nothing moves:
   every approved picture stayed the same.
4. **A pretend phone to try it.** The project's `safe_area_preview`
   (`Off`, `Phone`, `PhoneSideways`, or `Insets(top, right, bottom, left)`
   measured on the project's window size) adds a phone's insets (a 393 ×
   852 point phone: a 59-point notch band, a 34-point home bar, 21 held
   sideways, as shares of the screen) and draws its black corners, notch
   and light home bar over the game. It is used in a run from the folder
   (`ProjectRun::dev_run`), the editor's Play, and `ember-editor play`
   and `render` (so a picture test can show it), never in an export. In
   a desktop browser, `?ember_insets=t,r,b,l` (CSS pixels) stands in for
   the browser's own insets.
5. **Orientation is asked, not forced.** The project's `orientation`
   (`Any`, `Portrait`, `Landscape`) is sent once as
   `PlatformRequest::Orientation`. The web page asks
   `screen.orientation.lock` when it goes fullscreen (browsers allow it
   only then, and an iPhone's never); desktops ignore it; phone exports
   will write it into their manifests.

## Not decided here

A signal when the safe area changes (scripts read it each frame; the
`UiRoot` follows by itself). A per-control opt-out under a `UiRoot`. A
"turn your phone" screen when a game is held the wrong way. The
editor's edit view shows the pretend phone only in Play.

## Consequences

A HUD made on a desktop keeps clear of a phone's notch in a phone's
browser with no change. The safe area costs one rectangle a frame. The
platform plugin's version moved to 4: an old `ember_platform.js` next to
a new wasm fails at load, as with every plugin change.
