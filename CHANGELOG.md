# Changelog

All notable changes to the Ember engine and its editor. Entries up to
0.2 also cover the games, which shared its repository then. The decisions
(ADR-nnn) are kept in the project's design notes, with a public digest in
the starter kit.

## [Unreleased]

### Added

- **Questions to the physics** (ADR-165): `physics.at_point`,
  `physics.in_circle` and `physics.in_rect` list the nodes at a place;
  `physics.cast_circle` and `physics.cast_rect` say what a circle or a box
  meets first on its way, as `physics.ray` does for a line. Bodies, tile maps
  and matter answer, and areas when asked; the options are `mask`, `areas`,
  `except` and `angle`. In Rust they are on `NodeContext`, with
  `QueryOptions`.
- **Areas meet areas**: `Area2D` has the signals `area_entered` and
  `area_exited`, with the other area, and `overlapping_areas()`. A script
  that declares a signal of its own with one of these two names has to rename
  it.
- **A map to walk on** (ADR-165): the node `NavMap2D` knows where one can
  walk and finds the way round the walls, over a grid of cells or inside an
  outline (`mode`). In a script: `path`, `path_near`, `can_walk`, `nearest`,
  `refresh` when something moved, and `set_cost` for mud and roads. Static and
  rigid bodies, tile maps and matter block; areas and kinematic bodies do not.
  See `docs/guides/finding-a-way.md`.
- **Nodes that walk** (ADR-165): a `NavAgent2D` under a node takes it round the
  walls to a place (`go_to`) or after another node (`follow`), clear of the
  other agents, and finds a new way when the map changes. Signals `arrived`
  and `blocked`; `moves_parent` off gives only the `velocity`.
- **Maps in the editor**: a selected `NavMap2D` shows where one can walk and
  has corners to drag; Shapes, over the Game tab, draws maps, agents and their
  ways.
- **Why is there no way?** `find_path`, for an AI over MCP, and
  `editor.find_path`, for editor scripts, give the way between two places or
  nodes, or name the nodes that close it.
- Three more demos on the start screen and in the Help menu: Work with an
  AI, Find a Bug, Write Code Faster. `demo.ai(tool, args?)` lets a demo
  script play the part of a connected AI.

- **State machines for scripts** (ADR-166): a `StateMachine` node runs the
  states drawn in the Timeline tab for its parent's script, which has
  `enter_`, `update_` and `exit_` functions named after them. Conditions are
  those of an animation's machine, and `time`, the seconds in the state.
  `state_changed` tells of every change. See `docs/guides/state-machines.md`.
- **Tasks** (ADR-166): `task.start` runs a function that can wait, for some
  time, for a signal or until something is true. Luau's `coroutine` library is
  open too. See `docs/guides/tasks.md`.
- **Drawing from scripts** (ADR-166): a script's `draw(self)` draws lines,
  shapes, text and pictures with `paint`, in its node's space or a control's.
  See `docs/guides/drawing.md`.
- **Two nodes**: `Line2D`, a line with a width through points (round or sharp,
  dashed, thinner or another colour at its end), and `Polygon2D`, a filled
  shape with corners to drag.

### Changed

- A state of an animation machine may have no animation (what plays goes on),
  and its conditions can use `time`, the seconds in the state, unless a script
  sets a parameter of that name.
- A script with a function named `draw` has it called once a frame now, and
  `task` and `paint` are names of the engine's.

### Fixed

- A dark band crossed the state machines' view where the bottom dock begins.
- The guide on physics said that a turned rectangle counts as the box round
  it. It counts as if it was not turned, except under a `RigidBody2D`.
- A `CollisionShape2D` whose size is not a number no longer stops the game
  when its corners are needed, as to draw the collision shapes.
- A click in the Debug or AI changes panel also clicked the Scene tree or
  the file list hidden behind it.
- Rejecting an AI's change to a scene could leave the scene marked as not
  saved.
- The line a script is stopped at is lit when the text cursor is on it too.

## [0.6.41] — 2027-01-02

What was planned for 0.6.4 and was missing from it: find and replace in the
whole game, and folding and several cursors in the code editor. No game has
to change anything.

Rust code that matches every `EditorCommand` of the editor by name has one
more: `FindInProject`.

### Added

- **Find and replace in the whole game** (ADR-164): Shift+Cmd+F (Ctrl+Shift+F)
  opens Search, also Find in Project in the Edit menu. It looks in scripts,
  shaders, notes, scenes and data, with the text not saved yet in open
  scripts. Replace shows each change first and covers scripts, shaders and
  notes; one Undo Replace puts all the files back. MCP has `find_in_project`
  and `replace_in_project`, and editor scripts `editor.find_in_project` and
  `editor.replace_in_project`. **Scene Only moved** from Shift+Cmd+F to
  Opt+Cmd+F (Ctrl+Alt+F).
- Several cursors in the code editor: ⌘D (Ctrl+D) selects the next place the
  selection appears, ⌥-click and ⌥⌘↑ / ⌥⌘↓ add one. Typing, deleting, moving,
  pasting and Tab apply to all of them, as one undo step.
- Text can be selected in the code editor, with Shift and the arrows, a drag
  or a double click, and cut or copied. Tab and Shift+Tab indent and outdent
  the selected lines; ⌥ (Ctrl) with the arrows goes by words.
- Functions, blocks and tables fold in the code editor, by the arrow beside
  the line's number or ⌥⌘[ and ⌥⌘]. A fold opens by itself for a search, a
  problem or a breakpoint's stop.
- `Key::BracketLeft` and `Key::BracketRight`, and
  `Control::on_mouse_down_with`, a press with the modifiers held;
  `Winit::smallest_window`, for a tool's window; `TextEdit` has `select`,
  `select_next`, `add_cursor`, `fold`, `unfold` and `replace_lines`.

### Fixed

- A click on the editor's own buttons no longer reaches the game playing in
  it, nor does a wheel turned over its panels.
- A click that picks a node in a running game stays the editor's when Cmd or
  Ctrl is let go before the button.
- Deleting a script deletes its breakpoints.
- The editor's window cannot be made smaller than 900 × 560, where its panels
  were cut.

## [0.6.4] — 2027-01-02

You and an AI, working on the same game: an editor with a new look, a
debugger, type checking, replays, and an AI that can play the game and whose
changes you keep or reject. No game has to change anything.

Rust code that builds or matches the editor's own types may have to: many of
them have new variants and fields.

### Changed

- **The editor's new look**: every panel redrawn, in Ember Dark and Ember
  Light. A rail at the left holds Scene, Project, Debug and AI changes, files
  are tabs over the view, and the bottom dock opens with Cmd+J. One colour
  has one meaning: orange is yours, green is running, amber is held or
  changed, violet is an AI's, red is broken, blue is a name. Text is in
  Inter, values in JetBrains Mono. A `theme.json` still works, and games look
  the same. An editor demo script now opens the bottom dock with
  `demo.key("cmd+j")` before it clicks one of its tabs.

### Added

- **For a game's UI, in Rust**: `UiRoot::set_tooltip_style` and
  `Switch::with_track`.
- **Collision shapes and a free camera while playing** (ADR-164): two
  buttons over the Game tab, and in the View menu. See what bumps into what,
  look away from the game's camera, pick a node and drag it. MCP's
  `viewport_picture` takes `shapes` and `camera`, and scripts have
  `editor.show_shapes`.
- **Debugging** (ADR-163): click a line number to stop the game there; the
  call stack, variables, watches and stepping (F5, F10, F11), in Play, in a
  window and in replays. MCP tools `set_breakpoints`, `debug_state`,
  `debug_step` and `debug_eval`, and `editor.breakpoints()`.
  `ember-editor debug-adapter` for other editors, with a VS Code extension
  in `editors/vscode`, and `ember-player --debug` for another computer.
- **Type checking and completion** (ADR-162): the Script view underlines
  mistakes as you type, completes names, shows signatures and types. `check`
  fails on a script's errors, the new `check_scripts` MCP tool and
  `editor.check()` report them, and `ember-editor types` writes
  `ember.d.luau` for other editors. Help lists a game's own `---` comments.
  A script that calls something that does not exist now fails `check`.
- **Replays** (ADR-161): Play records each run. Hold the game, drag the
  time bar back, play from there; save a run and open it again. A shipped
  game can save one (`replay.record()`, `replay.save()`), a test scene can
  play one (`test.replay`), and MCP has `save_replay`, `open_replay` and
  `seek`.
- **Keep or reject an AI's changes** (ADR-160): a chip in the top bar and
  a window list what changed since its task began. MCP tools `start_task`
  and `review_changes`, and `editor.changes()`.
- **An AI can play the game** (ADR-159): the MCP tools `pause_game`,
  `play_frames` (exact steps with input) and `test_game`, and `held` on
  `play_game`.
- **Test scenes press buttons**: `test.press`, `release`, `tap`, `hold`
  and `click`.
- **Run > Run Tests** and **Step Ten Frames** (Shift+F8).
- **Rename and reorder in the Timeline tab**: rename a state, put a
  transition earlier or later, and rename or delete an animation (**Edit**).
  Scripts have `editor.rename_animation`.
- **`skeleton_change`**, an MCP tool: make a bending mesh, paint its
  weights, save a skin, import from Spine.
- **A day and night example** for `Dissolve2D`,
  `crates/ember-player/dissolvecheck`.
- **Four more demos** in the Help menu and on the start screen: the timeline
  and states, Aseprite, the sound mixer, and looking inside a running game.

### Fixed

- An animation's keys on a whole-number or true/false shader setting did
  nothing, with no warning.
- Stepping a held game (F8) ran however long the screen's last frame
  took, so on a fast screen it could run no physics at all. A step is now
  exactly 1/60 s.
- An animation that a state machine plays can no longer be removed, which
  left the machine broken.
- **Editor, AI changes**: Reject no longer undoes what you changed yourself
  since, puts back a scene opened half-way through a task, and can be
  restored after a second Reject.
- **Editor, scene tree and inspector**: folds stay when a scene reloads, the
  selected node scrolls into view, and a name being typed goes to the node it
  was typed for.
- **Editor, animation and sound**: a file that cannot be read is never saved
  over, a condition's text keeps its quotes, faders keep their places, Cmd+Z
  in the mixer undoes the mix, and ducking skips a group's own children.
- **Editor, small windows**: the tile and sprite editors, the States view and
  the bottom dock's tabs fit at 1100 x 700.
- **Scripts**: `require` reads a file whose `return` comes first, and a watch
  in the debugger has two seconds to answer.
- **Editor, scripts**: "Stop on errors" stops. Undo, caret and scroll stay
  with each open script, the Script tab's buttons work while a game plays,
  Find goes on with Enter, a click picks a name from the list, breakpoints
  follow their lines and their file, an error in a required script is shown
  as that script's, warnings are amber, and Windows line ends are kept.
- **Editor, play and replay**: the time bar replays the scene as it was
  played, saved or not, works with Pick and the free camera on, keeps the
  phone preview's safe area, and says where a recording ended. Stepping an
  opened replay prints. A saved instance restarts Play. F7 on the Scene tab
  lets the game go on.
- **`ember-editor test`**: `test.replay` runs the recorded steps and canvas
  of each frame, and the longer of two `test.hold` on one action wins.
- **Editor, windows**: F5 no longer starts the game behind a dialog, keys no
  longer reach the scene under an open menu, long file names are cut, an
  action's keys take as many lines as they need, the code follows a theme
  change, and Cancel puts `theme.json` back after an import.
- **Editor, typing**: leaving a value with Tab or a click keeps what was
  typed, and Escape puts it back. While a game plays, a text field you click
  takes the keys, such as a new sound group's name; they went to the game.

## [0.6.3] — 2027-01-01

Living worlds and animation: matter made of live pixels, loose grains, a
timeline with state machines, bones, and sound in groups and places. No
game has to change anything.

Rust code that builds or matches the editor's own types may have to: enums
such as `EditorCommand`, `Command`, `BottomTab` and `Handle` have new
variants, and structs such as `Panels` and `Shoot` new fields.
`ember_physics::World` has a new field, `ground_tops`.

### Added

- **State machines drawn in the editor**: **States** in the Timeline tab
  shows states as boxes and transitions as arrows, built and changed with
  the mouse, with the running game's state lit.
- **A dissolve between two looks** (`Dissolve2D`, ADR-158). Its first child
  turns into its second as `progress` goes from 0 to 1, keyed on the
  timeline or tweened. The `dissolve` shader gains a wipe and a circle
  (`pattern`).
- **The Sound tab, and sound in the editor's Play.** A strip for each volume
  group with volume, mute, solo, a play button, effects and ducking, written
  to `sound.emix` with undo. Play in the editor is no longer silent, and
  `volume_group` is a list in the inspector.
- **The mix for scripts and AI, and a sound report.** `editor.sound_mix`,
  `editor.set_group` and their like, the MCP tools `sound_read` and
  `sound_change`, and `ember-editor play --sound out.wav`, which writes
  what a player would hear and reports every sound.
- **Echo, filters and ducking.** A group in `sound.emix` can have `Echo`,
  `LowPass` and `HighPass` effects, and `ducking` rules turn one group
  down while another sounds.
- **Sound from a place.** A group or a sound node with a reach is quieter
  farther off and to the side it is on; `at` in `audio.play` and
  `sound:set_position` for scripts, `AudioListener2D` to say where it is
  heard from, and two circles to drag in the scene view.
- **Volume groups.** `music`, `effects`, `voice` and your own, in a
  `sound.emix` file that also says which folder plays in which. `volume_group`
  on the sound nodes, `group` in `audio.play`, `audio.set_group_volume` for a
  player's settings. See `docs/guides/sound.md`.
- **Bones demo.** A third built-in demo, *Bones and Meshes*, on a fox
  added to the sample game.
- **Filming demos.** `demo --record` saves frames again (it saved none),
  and with `--check` films off screen, with no window.
- **Game tab.** A small game is shown scaled up by whole times (2x, 3x),
  no longer at most at its own size.
- **Fixes.** Cmd+S saves the scene while the Timeline has the keys, and the
  Scene tree follows after **Make Mesh** (its row kept the old sprite). A double click opens a file low in the
  Project list: the details card waits for it.
- **Spine import.** `ember-editor import-spine <game> <skeleton.json>` and
  `editor.import_spine` turn a JSON export into a skeleton, meshes,
  animations and skins.
- **Animations inside animations.** `AnimationPlayer` has an `animation`
  property that a timeline can key. Value keys of equal-length lists now mix
  item by item.
- **Bending.** `Mesh2D` draws a picture as triangles that follow bones.
  Edit > Make Mesh builds one from a sprite with its weights, and Edit >
  Paint Weights corrects them. `RenderingServer::draw_mesh` is new, with a
  default.
- **Reach, springs and skins.** `Reach2D` makes a limb reach for a point,
  `Spring2D` makes a bone lag and settle, and a `.eskin` file holds outfits
  a `Skeleton2D` wears. Edit > Save Skin and `editor.save_skin` write one.
- **Bones.** `Skeleton2D` and `Bone2D` make cut-out characters: pictures
  and hitboxes hang on bones, and a skeleton's parts are drawn together. The
  editor draws the bones, turns and shapes them by dragging, draws new ones
  from a tip (Ctrl or Cmd) and keeps a rest pose. See `docs/guides/bones.md`.
- **Animation state machines.** An `.eanim` file can hold machines: states
  that play animations, and transitions taken on a parameter, a trigger or
  an animation's end. A player runs one with its `machine` property or
  `start_machine`; scripts `set_param` and `trigger`, and editor scripts and
  AI tools write them with `set_machine`.
- **A Timeline in the editor.** The new tab of the bottom dock shows an
  `AnimationPlayer`'s keys on lanes: scrub and play in the scene view, drag,
  add and remove keys, pick eases and shape curves. Rec turns what you change
  in the view or the inspector into keys.
- **Animations can be written by scripts and AI tools.** `editor.set_key`,
  `editor.animation` and their siblings, and the MCP tools `animation_read`
  and `animation_change`, edit `.eanim` files. Each change is saved at once.
- **`AnimationPlayer`: keyed animations on one clock.** An `.eanim` file
  holds named animations: tracks that move any node's properties (shader
  parameters too) with an ease or a curve of their own, call script methods
  and play sounds, once, looping or back and forth. A scene sets `file` and
  `autoplay`; scripts `play`, `pause`, `seek` and `stop` it and hear
  `animation_finished`. `play` crossfades with `blend`, and layers above
  the base cover it by a `weight`. See `docs/guides/animation.md`.
- **Ask what is under a tree.** `Matter2D.top_y(x, from)` and
  `press_snow(x, width, from)` start at a height you give: snow that lies on a
  body is not taken for the ground below it.
- **`Matter2D`: a world of live pixels.** Snow falls, packs, melts and
  freezes, water runs, wood dries, burns and leaves embers, every pixel by
  itself, at the pace of real heat. Scripts fill it (`put`, `pour`), dig it
  (`dig_circle`, `press_snow`) and ask what is there (`matter_at`, `top_y`).
  See `docs/guides/matter.md`.
- **Bodies stand on `Matter2D`.** Kinematic and rigid bodies rest on soil,
  stone, wood, ice and lying snow (`collision_layer`), and leave tracks in the
  snow (`stride` apart). A `KinematicBody2D` wades out of loose snow and gets
  up edges of up to `matter_wade_height` pixels (8) without a jump; higher edges and
  slopes steeper than a floor stop it. `physics.ray` meets matter by its
  pixels. Only the ground near bodies has collision. `press_snow` now presses
  as deep as a body sinks: up to 3 pixels in fresh snow.
- **The ground of a `Matter2D` is real earth.** Frost is a layer over warm
  ground (`ground_temperature`, `frost_depth`): it grows on cold nights, slower
  under snow, and thaws. Thawed soil that is dug away slumps, frozen soil
  holds, and dug soil can be poured into a heap. `layer_soil` gives it roots,
  clay, gravel and stones; new names `loose soil`, `turf`, `clay`, `gravel`.
  A lump of frozen soil that is cut free falls in one piece, whatever its size.
- **The fires of a `Matter2D` light the dark.** In a scene with a
  `Darkness2D`, embers and flames give a warm, flickering light
  (`glow_color`, `glow_energy`, `glow_radius`, `glow_lights`). In Rust, a node
  can give several lights: `Node::lights`.
- **Snow takes the colour of the sky**: `snow_light` tints the top of a
  `Matter2D`'s snow and `snow_shade` its body, with no new picture.
- **A `Matter2D` tells what happened in it**: the signal
  `matter_event(kind, at, amount)` for what caught fire, hissed, melted,
  froze, splashed, slumped or collapsed, a few times a second at most.
- **`Matter2D` scrolls over a world without edges, and can be saved.** With
  `scrolls` on, the box follows a node (`follow`) or the camera, asks for new
  ground with the `matter_needed` signal, keeps what it leaves and lets it
  catch up with the weather when it comes back. `edits` is what a game saves:
  only the blocks that were changed, packed.
- **Matter and bodies touch both ways.** `Matter2D.collision_mask` names the
  layers whose bodies hold matter back: snow lies on roofs, logs and the
  branches of a `CarvableSprite` and slides off steep ones, falling trunks and
  sleds push it and loose soil aside, and water carries what is lighter than it. Ice breaks
  under what is too heavy for it, after a creak: the signals `ice_creaked` and
  `ice_broke`, and `KinematicBody2D.matter_mass`. Off until a game sets the mask.
- **`Grains2D`: sand, a hundred thousand grains of it.** Small round
  bodies that fall, pile up at a slope, run through gaps, turn wheels and
  carry crates, all in one node, on all of the processor's cores. Scripts
  pour, push, take away and count them: `fill_grains`, `pour_grains`,
  `push_grains`, `blast_grains`, `remove_grains`, `count_grains`. See
  "Sand and other loose grains" in the physics guide (ADR-154).
- **The hourglass demo**, `crates/ember-player/hourglass`: 100,000 grains
  in a glass that turns over, with wheels, crates, lanterns and 200
  hopping critters, at 60 frames a second.
- `RenderingServer::draw_dots` draws many circles of one picture at once.

### Fixed

- **What lies on a `Matter2D` falls asleep.** A few grains that shifted
  rebuilt a whole block of ground, and what rested on it was shaken awake,
  for ever. Now only the pieces of ground that changed are swapped. A large
  carved body that moves also costs less: its boxes keep their places in the
  physics list.
- **Rigid bodies slide over a `Matter2D` as over one plain floor.** They
  caught on the hidden sides between the pieces of its ground, and stopped or
  tumbled on flat soil, snow and ice. Gentle slopes are straight for them, not
  stairs, and packed snow carries what slides on it.

## [0.6.2] — 2026-12-30

Bug fixes, and a few small things scripts and tools were missing. No game
has to change anything.

### Added

- **Moving and copying nodes from a script:** `h:reparent` keeps a node
  where it is, `h:duplicate` copies it with its children, and
  `h:to_local`, `h:to_global` and `h:global_rotation` answer in the right
  space.
- **`tree.after(seconds, fn)`** runs something later, with no `Timer` node.
- **For button prompts:** `input.last_device` and `input.bindings`.
- **A sound a script can hold.** `audio.play` gives back the sound:
  `stop`, `set_volume` and `is_playing`. In Rust,
  `AudioServer::is_playing`.
- **`h:disconnect(source, signal, method)`** takes back a connection, one
  from the scene file too.
- **`h:has_property(name)`** says whether a node has a property or its
  script exports it.
- **`audio.is_ready(clip)`** says whether a sound can play now: the web
  decodes in the background.
- **`tree.keep(node)` and `tree.kept(name)`** keep a node through scene
  changes, without a plugin.
- **`camera:shown_center()`** says where the view is, limits and framing
  included.
- **Wood under the bark.** A `CarvableSprite` can take an `inner_texture`:
  what a cut shows on the pixels beside it, `inner_depth` deep.
- **`make perf-game` finds a game's slow frames.** Its report ends with
  the ten slowest frames, by number, and where their time went: scripts,
  physics, process, UI, draw, allocations and the slowest scripts, next
  to a usual frame's. Runs are compared frame by frame, so a frame slow
  in all of them is told from one the computer was busy in. `--slow N`
  sets how many, and turns it on for the suite's cases.

### Fixed

- **A crash when a body was put to sleep.** Setting `sleeping` on a
  `RigidBody2D` that had just left another could stop the game with
  `swap_remove index (is 18446744073709551615)`.
- **A hit-stop keeps no pushes.** A force or torque given while time stood
  still (`time_scale` 0), the wind's too, was kept and acted all at once
  when time went on, which could throw a body across the screen.
- **An endless map stutters less when a new part of it loads.** The
  collisions of a `ChunkedTileMap`'s ground are read about seven times
  faster: a row reads its chunks directly, where it looked every tile up
  on its own. The collisions themselves are the same.
- **A lost answer between scripts is said.** When what `node:call` should
  return holds a function or a node, the caller still gets `nil`, and the
  log now says why, once.

## [0.6.1] — 2026-12-29

Bug fixes only. No game has to change anything.

### Fixed

- **The editor kept asking only for a moment before it closed.** With
  unsaved changes, the window's close button asked to save them, and the
  editor quit in the next frame anyway, without a recovery copy. The same
  held for any game with `confirm_close`: it was told of one click in
  every frame. One click is one request now.
- **Cmd+Q on a Mac asks and saves** as the window's close button does. It
  ended the program at once: the editor did not ask about unsaved work,
  and a game had no last frame to save in. Quitting from the Dock or
  logging out gives a game that last frame too.
- **Shortcuts on other keyboard layouts.** On AZERTY, Ctrl+A was Ctrl+Q,
  which quits, and Ctrl+Z was Ctrl+W; on a Mac, so was Cmd until the
  letter had been typed once. A shortcut is named by the letter its key
  types.
- **The editor asks about all unsaved work, each time.** Closing or
  switching the game drops no tile set, sprite set or script without a
  word, and "quit again to drop them" no longer covers a script changed
  since, or another one.
- **Recovery after a crash.** A restored script was emptied when the
  editor quit, saved or played before its tab was opened. A copy that
  does not open is kept, not deleted.
- **`play`, `render`, `test` and `perf` use the game's own settings.** They
  ignored `physics` (pixels per metre, gravity, sub-steps) and
  `mouse_touch` from `game.eproject`, so rigid bodies moved otherwise than
  in the game itself. `play --window` also ignored what hiding the game
  does. A game with its own `physics` may see its test pictures, scene
  tests or perf numbers change: they show what players had all along.
- **Saves.**
  - Failed saves no longer push the backups out. With the disk full, each
    try moved the backups one place down, until all were copies of the
    same save.
  - Scene files, the project's own files and `save_to_file` are written
    beside the old file and then put in its place, as `storage` was: a
    crash leaves the old one or the new one, never half of one.
  - A table with `r`, `g`, `b` and other fields is kept whole by
    `storage.set`, `saves.write`, signals and calls. It became a colour
    and lost the rest. A list with a `nil` in it keeps its places.
- **Files that ended the game or did not load.**
  - `.mp3` files load; the documentation listed them, the loader refused
    them.
  - A picture larger than the graphics card takes is an error, and a
    window larger than it takes still opens, drawn a little smaller and
    stretched.
  - A damaged `.fnt` font is an error with its line. Its page number could
    ask for all the memory there is.
  - Text larger than 2048 pixels is made at that size and grown, and
    camera limits exactly as wide as the view hold the camera: both ended
    the program.
  - A file mended after a failed first load gets its uid, and a path can
    be loaded as another type once nothing holds the first.
- **Drawing.** `draw_arc` with a negative sweep is round, and a clip with
  no end clips as it says. A shader's parameters can have any legal name
  (`t`, `at`, `inside`, `sample`…), and `/* */` comments in a shader are
  comments.
- **Nodes.**
  - Decals, the places a camera frames and falling snow stay where they
    are when a large world moves its origin, and a wide view no longer
    makes the same chunks again and again.
  - A `Tween` with a duration of 0 sets its end value and says it is
    finished, and an `AnimatedSprite` whose `frames` is set while the game
    runs loads them.
  - A focused control that is hidden or disabled is told that it lost the
    focus. A tile set's `one_way` is no longer called unknown.
- **Scripts.**
  - A script that keeps its own `self` no longer stays in memory after its
    node is gone.
  - A script that failed at the start runs as soon as it is mended, and
    its mistake is said once.
  - Generation over a range with no end finds nothing; it froze the game.
  - A wrong argument is reported with its line, and `print` takes part of
    a letter.
- **Input and sound.** A quick tap on a gamepad's button is never missed,
  and a sound told to stop stops, however much is asked at once. On
  Windows and Linux (X11), coming back to the game presses no key, and
  minimising on Windows no longer gives the game a window of 0 by 0.
- **On the web.** Files with a `#` or a `%` in their name load, a key no
  longer sticks when another part of the page takes the focus, and leaving
  fullscreen no longer loses a copy, a save or a file to pick.
- **`build-web.sh`** empties no folder that is not a web build, and works
  with `CARGO_TARGET_DIR` set.
- **The editor and a game's files.**
  - Files with an apostrophe in their name work everywhere.
  - Project Settings writes no project that cannot be opened again, keeps
    the comments after its fields, and replaces no `actions.ron` the
    project does not name. An `import.ron` that does not read is kept.
  - A script, sprite sheet or tile set renamed while it is open is saved
    under its new name, and a folder in `leave_out` stays left out when it
    is renamed.
  - The scene picker leaves out the copies in `export/` and `dist/`, and
    the Project tab shows folders named `tools`, `export` or `target`
    inside others. A folder import copies all of its files or none.
  - A game opened by a relative path plays in its own window and stays in
    the recent list, and New Game refuses a slug that cannot be opened.
- **In the editor.** Play uses a scene's own `<scene>.actions.ron`, as the
  player does. A scene saved by the bridge is no longer shown as unsaved,
  the bridge's `measure_game` answers, and a slip in a clip's frames
  (`0-4000000000`) is refused.
- **`ember-editor check` and `export`.** `check` finds a missing icon,
  which stops the game from starting, and no longer reads the copies in
  `dist/`. An export that leaves out its icon is refused; the game it made
  did not start.

### Documentation

- The README is new, and `docs/architecture-v0.4.md` is now
  `docs/architecture.md`, corrected for wgpu on every system.

## [0.6.0] — 2026-12-29

One renderer everywhere. Web games draw with wgpu, as desktop games have
since 0.5.0, and macroquad is gone from the engine. Plugins can add to
the editor, and be fetched from a git address.

**Coming from 0.5.** A game made in the editor opens as it is; its
scenes and scripts need no change. What may look, sound or build
differently:

- A web game needs a browser with WebGPU or WebGL 2.
- On the web, a sound's `pitch` is heard now, and a volume or a stop is
  for that one sound, as on the desktop since 0.5.0.
- On the web, lines and shapes whose edge lies exactly on the centre of a
  pixel may move by that pixel.
- An exported web game has other files, and `make export-players` must be
  run again to make them.
- A game built in Rust that uses `run`, `run_window`, `run_window_with`
  or `MacroquadRenderer` no longer compiles, and one with a web page of
  its own needs the new page (see Changed and Removed).

### Added

- **Plugins can add to the editor** (ADR-147). A plugin's
  `editor/main.luau` adds commands to a **Plugins** menu, panels to a
  Plugins tab in the right dock, and sections to the inspector for the
  nodes of a class. A panel's `draw` function lists rows (`ui.number`,
  `ui.choice`, `ui.color`, `ui.button`…) and the editor shows them as it
  shows its own. Everything one click does is one undo step, undone
  whole if the script fails. Loading a plugin or drawing its panel
  changes nothing in the game. Scripts load again when they are saved,
  and `ember-editor check` says when one does not load. Editor scripts
  can also read and set the selection: `editor.selection()` and
  `editor.select(nodes)`.
- **Plugins from a git address** (ADR-148). Paste a repository's address
  on the Library page of the Plugins window, or give it to
  `ember-editor plugins <game> add`. The game gets its own copy, and
  `plugins.lock` keeps the address and the exact commit. **Check for
  updates** shows what changed in a newer version, and which files the
  game changed itself, before anything is replaced. **Restore** gets a
  lost folder again at the same commit. It uses the `git` program and
  the sign-ins of your computer, and asks nothing on its own.
- **`make perf` counts late frames.** A new column, *Over 16.7 ms*, says
  how many frames in a hundred a 60 Hz screen would show late, for each
  case and each step of a ramp. The bridge's `measure_game` gives it as
  `over_60`.

### Changed

- **Web games are drawn with wgpu too** (ADR-150, ADR-151): with WebGPU
  where the browser has it, else with WebGL 2. File > Export, `make
  export-players`, `make player-web` and `scripts/build-web.sh` all make
  the new player. Games need no change and players keep their saves. Sound
  is played by the browser as the desktop plays it: `pitch` is heard, and
  a volume or a stop is for the one sound (ADR-149). A game of thousands
  of files loads in seconds, and a file the connection loses is asked for
  again. A copy of the demo is 2.2 MB zipped.
  - An export now holds `ember-player.js` and `ember-player_bg.wasm`;
    `ember-player.wasm`, `mq_js_bundle.js`, `ember_storage.js` and
    `ember_platform.js` are gone from it.
  - If your game has a page of its own, start it again from
    `crates/ember-player/web/index.html`: `scripts/build-web.sh` refuses
    a page that loads `mq_js_bundle.js`, and says so. Its option
    `--no-opt` is gone.
- **A frame is sent to the GPU once**, on the desktop too, where every
  pass had a send of its own.
- **A web page no longer needs `wasi_shim.js`.** What Luau's C++ runtime
  asks of the browser is inside the wasm now. If you keep your own copy
  of `web/wasi-env.sh`, take the new one, which no longer exports
  `__wasm_call_ctors`.
- `ember-editor perf` reads and saves a baseline as
  `<machine>-<backend>.json` for every backend.
- Building a game on Linux no longer needs `libx11-dev`, `libxi-dev` and
  `libgl1-mesa-dev`.

### Removed

- **macroquad** (ADR-152), which drew every game up to 0.4 and the web's
  up to 0.5.0. A game made in the editor needs no change. In a game built
  in Rust:
  - `run`, `run_window`, `run_window_with` and `MacroquadRenderer`,
    deprecated in 0.5.0, are gone: use
    `ember::open_window(config, |renderer, audio| game)`. The prelude's
    `MacroquadAudio` is gone too: the window hands the game its audio.
  - The crates `ember-render-macroquad` and `ember-audio-macroquad`, and
    the `macroquad` feature of `ember`, are gone. A game that called
    macroquad itself asks the engine instead (`PlatformRequest` for the
    window's fullscreen, for one).
- `--backend macroquad` in `ember-editor play`, `render`, `test` and
  `perf`, and `EMBER_BACKEND=macroquad`: `wgpu` and `headless` are left.
- The GLSL ES 1.00 form of a shader (`ShaderCode::glsl`, `glsl_for`,
  `lines_before`, `compile_error`): the engine checks and compiles
  shaders through `glsl450` and `wgsl`. `.eshader` files are written as
  before. A `MockRenderer`'s `refuse_shaders` takes a line and a message.
- `RenderStats`' `model_draws`, `material_changes` and `target_switches`,
  which only macroquad counted.

### Fixed

- On the web, what a game built in Rust logs before its window opens
  reaches the browser's console, and the profiler has its clock there.

## [0.5.0] — 2026-12-28

The desktop has a new renderer. Games, the player and the editor draw
with wgpu (Metal, Vulkan, Direct3D 12) in a window of winit's, and play
their sound through the engine's own mixer; web builds still draw with
macroquad. With it: rigid-body physics, worlds made from a seed, endless
tile maps, snow, wind and weather, carvable sprites, normal maps, touch
controls, plugins, and a game's own tests.

**Coming from 0.4.** A game made in the editor opens as it is; its
scenes and scripts need no change. What may look, sound or build
differently:

- On the desktop, a sound's `pitch` is heard now, and a volume or a stop
  is for that one sound (see Changed).
- Lines and shapes whose edge lies exactly on the centre of a pixel may
  move by that pixel on the desktop.
- `ember-editor check` compiles a game's `.eshader` files, so it may
  find a mistake no driver had told you about. A shader can no longer
  declare a `varying` of its own, nor hand a picture from one macro to
  another.
- A desktop game needs Metal, Vulkan, Direct3D 12 or OpenGL ES 3. A CI
  machine that draws games needs a Vulkan driver (Mesa's software one
  will do) in place of Xvfb and OpenGL.
- In a game built in Rust, `run`, `run_window`, `run_window_with` and
  `MacroquadRenderer` are deprecated: use
  `ember::open_window(config, |renderer, audio| game)`. A few names of
  the backend crates changed too (see Added, *A window that names no
  backend*, and Changed).

### Added

- **`ember-editor play <game> --window`** plays a game in a real window
  from the command line, with its sound and your saves of it, as
  `ember-player` does. The other tools never touch your saves.
- **Plugins** (ADR-144). A plugin is a folder of Luau scripts, scenes,
  shaders and assets that more than one game can use: a dev menu, a
  pause screen, a set of helpers. A game keeps its plugins under
  `plugins/<id>/`, each with a `plugin.ron` (name, version, the oldest
  Ember it needs, settings, a scene to start with the game, scenes to
  offer in Add Node), and a `plugins.ron` beside `game.eproject` says
  which are on. In the editor, **File › Plugins…** lists the game's
  plugins with a switch and their settings, and a Library page adds
  plugins from folders you name once for every game, and updates them;
  a copy that is replaced or removed goes to the trash. In a script,
  `require("plugins/<id>/…")` loads a file of a plugin that is on, and
  `plugins.enabled`, `plugins.settings` and `plugins.list` read them.
  An export takes only the plugins that are on, never one marked
  `ships: false` and never a plugin's `editor/` or `tests/` folder, so
  a tool for making the game stays out of what players download.
  `ember-editor plugins` does the same from the command line, and
  `ember-editor check` reads the plugins that are on, and says when a
  scene of the game leans on a plugin a build would not have. Nothing is
  compiled: plugins work the same on the desktop and on the web. See
  `docs/guides/plugins.md`.
- **CI tries what nobody can try by hand.** Ember is made on one Mac,
  so the wgpu window had never been opened on Linux or Windows, no
  sound had reached a Linux sound device, and no real gamepad had ever
  been plugged in. Three new CI jobs do it on every push. `wgpu window`
  opens a small game in a real window on Linux (a virtual display,
  software Vulkan), Windows (software Direct3D 12) and macOS (Metal):
  the game must end by itself, and screenshots of the screen must show
  its picture changing, compared with the same frames drawn off screen.
  `sound device` plays a tone into a PulseAudio null sink on Linux and
  judges the recording: the pitch, the level on both sides, no
  clipping, no noise. `virtual gamepad` makes an Xbox 360 pad through
  Linux's `/dev/uinput` and checks that its buttons, sticks, triggers
  and d-pad reach a game's script, with the pad pulled out and plugged
  back in. On Windows and macOS the renderer's own pixel tests now
  must find an adapter instead of passing without drawing. Three small
  games (`ember-player/windowcheck`, `tonecheck`, `padcheck`) and
  `make window-check`, `make tone-check` and `make pad-check` run the
  same checks on your machine. See `docs/guides/untouched-platforms.md`
  for what each job proves and what it does not.
- **A renderer and a window of their own for the desktop: wgpu and
  winit** (ADR-134, ADR-139 to ADR-143). Two new crates,
  `ember-render-wgpu` and `ember-host-winit`, draw and open what
  macroquad did: everything a game can draw, on Metal, Vulkan, Direct3D
  12 or OpenGL ES 3, and everything a window owes it (keys, mouse,
  wheel, touches, gamepads, clipboard, dropped files, saved files,
  every pointer shape, the icon). It is held to the approved pictures
  macroquad drew: on macOS thirteen of the twenty are the same to the
  pixel, and the others differ where an edge lies exactly on a pixel's
  centre, by a share each picture's test bounds. The snow check has a
  picture of its own. On an Apple M2 Pro a frame of 4000 sprites takes
  half the time it took and one of 50,000 a tenth less, small games up
  to 0.2 ms more, and a game holds about 65 MB less memory. The window
  waits where the display does not pace it, and draws 60 frames a
  second when nobody sees it. `EMBER_SCREENSHOT=out.png` saves a frame
  of it. Shared by both windows, and new crates too: `ember-gamepads`
  and `ember-platform` (the clipboard, saves and dropped files).

- **A shader is checked with no window, the same on every system**
  (ADR-138).
  `ember-editor check` now compiles every `.eshader` of a game and says
  a mistake at its line, in plain words
  (``shaders/glow.eshader:3: `UVV` is not declared``); until now only a
  GPU's driver could say it, when the game drew, each driver in its own
  words. A game that draws says it the same way. `.eshader` stays the
  one language a game writes: the engine translates it for wgpu (GLSL
  4.50, then WGSL through naga). Two things a shader can no longer
  count on: a picture handed to a macro that hands it to another macro,
  and a `varying` of its own. The check reads GLSL 4.50, so what only
  GLSL ES forbids (`float k = 1;`) is still the driver's to say. The
  web build does not carry the check.

- **Text is the engine's** (ADR-137). Fonts are read, measured and rasterized by the
  engine (`ember_servers::text::Fonts`); a backend only draws the
  glyphs. A line of text is then the same width whatever draws it, and
  the built-in font is a file of the engine's own (ProggyClean, as
  before). Text looks as it did: the editor's is the same to the pixel,
  and in four of the approved pictures one to three letters of the
  built-in font moved by one pixel, where the GPU used to round a
  letter sitting exactly between two pixels either way. The engine now
  places that font on whole pixels itself, so it is the same on every
  GPU. The editor holds about 20 MB less memory.

- **A window that names no backend** (ADR-136). For a game built in Rust:
  `ember::open_window(config, |renderer, audio| game)` opens the window
  and hands the game what draws and what plays, so the game names
  neither (the older `run_window` is deprecated, see Changed). Inside the
  engine, the rules of a frame (a new window size, the close button,
  coming back from a hidden tab) are now the engine's own and tested
  with no window (`ember_servers::host`: `Host`, `HostWindow`,
  `FrameDriver`), and `WindowConfig` is the engine's type. Two names
  of the macroquad crate changed with it: `WindowConfig::to_conf()` is
  `conf_of(&config)`, and `run_window_fetching` is `Host::run_fetching`.

- **The tools choose what draws** (ADR-135). `ember-editor play`, `render`, `test` and
  `perf` take `--backend <name>`, or read the `EMBER_BACKEND` variable:
  `wgpu` (the default), `macroquad` (as the web draws) or `headless`,
  which runs the game and its scripts with no GPU, no window and no
  pictures.
  `ember-editor test --backend headless` runs a game's test scenes on a
  machine with no display, and `perf --backend headless` times the
  engine's own work with nothing drawn. For an engine built in Rust:
  `ember_servers::Backend` is the trait the tools are written against,
  `RenderingServer` gains `wait_for_gpu` and `frame_stats`, and
  `RenderStats` is now in `ember-servers` (the macroquad crate still
  exports it).

- **Notes and pictures in the editor** (ADR-130). The Project tab lists
  Markdown notes (`.md`); a note opens rendered in a tab of the Script
  view (properties, headings, lists and task lists, tables, callouts,
  code, pictures) and Edit shows its text to change and save. Wikilinks
  (`[[Note#Heading]]`) and paths open the note, picture, script or scene
  they name. A picture opens in its own tab: the wheel zooms in whole
  steps, a drag pans, a double click shows its true size.

- **Performance numbers, part two** (ADR-131). `make perf` gains six
  cases: four *ramps* that grow their tree in steps and say how many fit
  in a 60 FPS frame (`ramp-sprites`, `ramp-movers`, the same sprites
  moved by one Luau script, `ramp-nodes` and `ramp-deep`, up to 100,000
  plain nodes), `calls` (single calls between Luau and the engine, timed
  in loops) and `micro` (a signal's `emit`, a node made and removed).
  Every case now says how many allocations a frame makes (the editor's
  program counts them) and where the CPU's time goes (scripts, physics,
  process, UI, draw, the slowest script), and `--compare` checks the
  allocations and the small costs too. `ember-editor perf --game
  <folder>` (`make perf-game PROJECT=…`) times a game of your own the
  same way, and keeps the numbers its scripts print as `perf: <name>
  <value> <unit>`. The bridge has a `measure_game` tool: an MCP client
  times the open game and reads the numbers as JSON. See
  `docs/guides/performance.md`.

- **Polish for the demo game** (ADR-129). `SurfaceLayer2D.smooth_top`
  draws snow as slopes between columns and `smooth_collision` lets a
  capsule glide over footprints (a new sloped `Shape::Ramp` in the
  kinematic world, convex pieces in the rigid one). `ParallaxLayer.lit`
  and `CanvasLayer.lit` keep far layers out of the lights (they take the
  ambient only). Autotiles with 47 edges are blob sets that look at the
  corners too. One-way platforms: a tile with `one_way: true` or a
  `CollisionShape2D` with `one_way_collision` stops a kinematic body only
  from above.
- **What the demo game needed** (ADR-128). Luau gets keys, pad buttons
  and mouse buttons by name, outside actions (`input.key_down("F")`,
  `key_pressed`, `key_released`, `button_*`, `mouse_*`), the text typed
  this frame (`input.typed()`), `tree.focus(control)` to give a
  `TextInput` the keyboard, and gamepad rumble (`input.rumble(strength,
  ms)`: gilrs force feedback on Linux and Windows, the Gamepad API in
  Chromium browsers, nothing elsewhere; `app.vibrate` still shakes a
  phone). A scene can bring its own actions in `<scene>.actions.ron`,
  laid over the project's map while it runs. `tree.new(class, props?,
  parent?)` and `node:add_child(child)` make nodes without a scene file,
  each property checked. `time.real_delta()` and `time.real_now()` keep
  going through a hit-stop (`NodeContext::real_delta` in Rust).
  `app.platform()` (`"web"`, `"macos"`, `"windows"`, `"linux"`, `"ios"`,
  `"android"`), `app.is_touch()` and `assets.exists(path)`. The sandbox
  opens `bit32`, `buffer` and `utf8`, and `procgen.hash` takes text keys.
  See `docs/guides/scripting-extras.md`.
- **`ember-editor test`**: a game's Luau tests. Every `*.test.luau`
  file runs without a window (`test(name, fn)`, `check`, `check.equal`,
  `check.near`, `check.fails`), and every `*.test.escene` plays hidden
  until it calls `test.pass()` or `test.fail(msg)`. One line per test,
  `--filter`, `--frames`, `--json`, exit code 0, 1 or 2; `make
  game-test`. See `docs/guides/testing-games.md`.
- **Pixel fonts, a NinePatch node and UI skins.** A BMFont `.fnt` loads
  wherever a TTF does (`Label2D`, the theme, a `Label`'s or `Button`'s
  `font`), drawn sharp at whole scales; `scripts/make-pixel-font.py`
  makes one from a grid sheet. `NinePatch` draws a box of any size from a
  picture cut in nine (stretched or tiled, middle optional), and
  `UiSkin`s draw buttons, panels and fields the same way, with hover,
  pressed, disabled and focus pictures. `ember-player/fontcheck` shows
  them. See `docs/guides/pixel-fonts-and-skins.md`.
- **Particles2D shapes, ground and bursts**: emission `Point`, `Line`,
  `Rect` or `Circle`, a middle colour stop, square pixel dots, ground
  collision (a flat `ground_y` or a tile map or snow layer by path; stop,
  bounce or die) and `burst(count, at)` / `restart(keep)` that keep the
  live particles. All off by default. See `docs/guides/particles.md`.
- **A Light2D that glows on its own**: `glow` adds the light's colour
  additively, no `Darkness2D` needed (`z` places it). See
  `docs/guides/lights.md`.
- **Sprites that bend and wave**: `bend`, `bend_curve`, `wind_bend` and
  `wave_*` draw a sprite as strips of `strip_height` rows shifted by
  whole pixels (a tree in the wind). See `docs/guides/weather.md`.
- **Camera2D and Decals2D**: `camera:shown_zoom()` gives the zoom on
  screen, `nudge` moves the view past its limits like the shake (offset
  stays inside them), and `decals:stamp(texture, pos, rotation, scale)`
  stamps scaled or mirrored marks.

- **Faster sprites and lights** (ADR-126). Sprites of one texture now
  share GPU draw calls even when other sprites are drawn between them,
  as long as they do not overlap those (overlapping sprites keep their
  order, so every picture is the same, pixel for pixel), and sprites
  under a turned or flipped parent no longer cost a draw call each.
  Normal maps are written in one draw call instead of flushing for each.
  On an M2 Pro the 4000-sprite benchmark went from 22.9 ms to 3.8 ms a
  frame and the lights benchmark from 41.7 ms to 1.1 ms (270 ms to the
  60 Hz floor in WebKit). The renderer counts what each frame sends the
  GPU (`RenderStats`), and `make perf` writes a draw call guess per case.

- **Snow layer** (ADR-127): the new `SurfaceLayer2D` lies on a `TileMap`
  or `ChunkedTileMap` as a smooth layer of snow (or sand, mud, ash) with a
  depth per 2 px column, in eighths of a pixel. It follows the map's chunks
  and origin, starts from seeded noise (or a Rust generator, or a Luau
  `surface_needed` handler), and saves only what the game changed
  (`edits`). Scripts `dig`, `add`, `press` (footprints: loose snow packed
  down, drawn darker), `set_depth`, `fall` (snowfall, the hook for weather)
  and read `depth_at`, `packed_at`, `surface_y`, `ground_y`. Snow slides
  down when it stands too high (`repose`), falls when the tile under it is
  dug, and is lifted by a tile placed on the ground. Kinematic and rigid
  bodies stand on it (`sink` for soft snow, `collision_slope` turns small
  steps into ramps); only changed chunks rebuild their collision and mesh.
  `surface_changed` tells scripts what changed, once a frame. The edit view
  shows it over the map. `ember-player/snowcheck` is an endless snowy strip
  with a walker leaving prints, mouse digging and building, and snowfall.
  See `docs/guides/snow-layer.md`.
- **Snow that settles in the wind**: a `Snowfall2D` with `surface` naming a
  `SurfaceLayer2D` builds snow on it at `surface_rate` × intensity² pixels a
  second (light snow slow, a blizzard fast), and the `WindZone2D` wind drifts
  it by `drift`: deeper on the lee side of rises, thinner on slopes facing
  the wind, the same on every machine. From Rust,
  `SurfaceLayer2D::fall_drifted`.
- **Procedural generation** (ADR-121): worlds made from a seed. Four new
  nodes: `WorldSeed` holds one number for the whole world (with a short code
  to show and share, `"3F7K-Q2M"`); `NoiseLayer` gives smooth noise in 1D
  and 2D (value or gradient, octaves, ridges, warp, flat stretches) and
  draws a preview as a line, filled ground or a field, so you tune it by
  eye; `Scatter2D` places things with spacing by the rules of its
  `ScatterKind` children (height, slope, crest or hollow, depth, a noise
  mask, ages), on a `NoiseLayer`'s ground. The same seed makes the same
  world, native and web, and any stretch can be made alone, so an endless
  world is made chunk by chunk without seams. Luau gets a `procgen` table
  (`noise`, `scatter`, `random`, `hash`, `cover` for snow by slope and wind,
  `flattest` for a cabin's spot) and `layer:sample(x)`,
  `scatter:points(x0, x1)`, `world:code()`. In Rust: `ember_core::procgen`.
  `ember-player/procgencheck` is an endless snowy forest to walk through.
  See `docs/guides/procedural-generation.md`.
- **Tile edits and endless maps** (ADR-120). Scripts change tile maps while
  the game runs: `map:set_cell(x, y, "stone")`, `get_cell`, `erase_cell`,
  `fill_rect`, `cells_in_rect`, `world_to_cell`, `cell_to_world` and
  `cell_center`, with autotiles fixed around each change (Rust: `place`,
  `fill_rect`…). A change only re-registers the collision of its row. The
  new `ChunkedTileMap` has no edge: it is made in chunks around the camera
  by a Luau handler of `chunk_needed` or a Rust `ChunkGenerator`, a few
  chunks a frame so nothing stutters, and drops chunks far behind. Only
  the cells a game changed are saved (`edits`, per chunk). Collision and
  shadows run on over chunk borders, and far from the start the world
  moves back near the camera (`rebase_distance`), so positions stay
  precise on a long walk. The edit view shows the chunks around it.
  `ember-player/chunkcheck` is a small endless snowy strip to try it. See
  `docs/guides/tile-editing.md`.
- **Rigid-body physics** (ADR-118), Ember's own library `ember-physics`
  (forked from box2d-rust, a Rust port of Box2D; MIT, credits kept). New
  nodes: `RigidBody2D` falls, bounces, rolls, piles up and sleeps (mass or
  density, friction, bounce, damping, gravity scale, continuous collision
  for fast things); Luau pushes it with `apply_impulse`, `apply_force`,
  `apply_torque` and `apply_torque_impulse`, and its `body_entered` /
  `body_exited` signals say what it touches. `HingeJoint2D` (limits,
  motor) and `WeldJoint2D` pin two bodies, or one to the world, and break
  past `break_force` / `break_torque` with a `broken` signal; `force()`,
  `torque()` and `angle()` read them. `CollisionShape2D` gets `Capsule`
  and convex `Polygon` kinds (up to 8 corners); several shapes make one
  body. Static and kinematic bodies and tile maps hold rigid bodies up.
  Project setting `physics.pixels_per_metre` (32 by default), with
  `gravity` and `sub_steps`; one fixed step, deterministic.
  `ember-player/physicscheck` fells a tree on a breaking hinge, piles logs
  and tips a seesaw. See `docs/guides/physics.md`.
- **Carvable sprites** (ADR-119): a new `CarvableSprite` node is a picture
  you cut pixel by pixel while the game runs. Luau cuts it with
  `bite(point, direction, depth, width)` (an axe stroke from one side),
  `carve_line` (a saw), `carve_circle`, `carve_polygon` and `carve_wedge`
  (a felling notch), in world positions, and reads what is left with
  `area()`, `pixel_solid(x, y)`, `count_solid` and `to_pixel`. Its normal
  map is cut with it, so lights still shade the cut faces. A cut that goes
  all the way through splits it: the node keeps the biggest piece, and
  each other piece becomes a new `CarvableSprite` beside it. The `carved`
  and `split(pieces)` signals tell your script. Under a `StaticBody2D`,
  `KinematicBody2D` or `Area2D` it collides along its cuts. An optional
  `carved_mask` picture makes it start already cut. Cuts made while
  playing are not saved in the scene. The geometry (masks, cuts,
  outlines, convex pieces in metres for rigid bodies) is in
  `ember_core::carve`. `ember-player/carvecheck` is a small game to try
  it: chop a trunk, saw a log. See `docs/guides/carving.md`.
- **The four new pieces work together.** A `CarvableSprite` under a
  `RigidBody2D` is the body's shape, rebuilt after each cut, and a piece
  split off gets a rigid body of its own (a saw cut through a fallen trunk
  makes two logs); carvables under static bodies hold rigid bodies too,
  turned or not. `ChunkedTileMap` chunks hold rigid bodies as they load.
  Luau gets `body:set_pieces(pieces)`. Project Settings has a Physics
  card (pixels per metre, gravity, sub-steps). In Rust, `NoiseGround`
  fills a `ChunkedTileMap` from a `NoiseLayer` and
  `ScatterSetup::chunk_points` gives a chunk's scattered points.
  `ember-player/fellcheck` fells a tree on a procgen ground with all four.
- **Procedural previews in the editor** (ADR-121): tune a generated world
  without pressing Play. The edit view draws `NoiseLayer`s and `Scatter2D`
  trees with the scene's `WorldSeed`, over the part of the world you look
  at, and they follow inspector sliders while you drag. A `NoiseLayer` shows
  a thumbnail in the inspector; a `WorldSeed` shows its code with Copy, New
  seed and a field for a code or any word. `Scatter2D.preview_rules` tints
  where each kind may stand and the keep-out ranges.
- **Away and back** (ADR-123). A game hears when it goes to the background
  and comes back: scripts define `app_paused(self)` (save here),
  `app_resumed(self, away)`, `app_focus(self, focused)` and `app_quit(self)`
  (the window is closing; it now gets that last frame). A hidden browser
  tab still gets one frame to save in. `app.time_away()` says how long the
  game was away, also since it was last closed, so a garden can grow
  overnight; `app.now()` is the clock, `app.vibrate(ms)` shakes an Android
  phone from the browser. Project settings `pause_when_hidden` and
  `mute_when_hidden` pause the game and silence it while hidden. The frame
  after coming back has no time, so physics does not jump. The editor
  copies unsaved work as soon as its window loses the focus.
  `ember-player/appcheck` is a small game to try it. See
  `docs/guides/app-life.md`.
- **Safe area** (ADR-122). A `UiRoot` now keeps its controls clear of a
  phone's notch, rounded corners and home bar (its new `safe_area`, on by
  default; off for a backdrop that should reach under the notch). On the
  web the player reads the browser's `env(safe-area-inset-*)`; on a
  desktop the safe area is the whole window, so nothing moves. Scripts
  read `window.safe_area()` and `window.orientation()`, nodes
  `ctx.safe_area()`. Project Settings › Touch gets *Phone preview*
  (`safe_area_preview`): Play, a run from the folder and picture tests
  draw a pretend phone over the game, never an export; in a desktop
  browser `?ember_insets=t,r,b,l` pretends too. *Which way up*
  (`orientation`) asks the phone's browser to keep to it in fullscreen.
  `ember-player/safecheck` is a small game to try it. See
  `docs/guides/safe-area.md`.
- **Performance numbers** (ADR-124). `make perf` plays fixed benchmark
  scenes for 300 frames each, window hidden, real renderer: many sprites,
  lights with normal maps, particles, a big TileMap, Luau-heavy scripts
  (small games in `perf/`), the editor on a game of 2000 sprites, and the
  kit games. It writes mean, p95 and max frame time (the GPU done), the
  engine's CPU time, the time to open the scene and peak memory, to
  `target/perf/results.json` and a table in `target/perf/perf.md`.
  `make perf-compare` compares with this machine's baseline in
  `perf/baselines/` and fails when a case got 25% slower (p95: 50%) or
  bigger; `make perf-baseline` saves one. Not part of `make ci`, since the
  numbers depend on the machine. `make perf-web` plays the same scenes in
  headless Chromium and WebKit through the browser matrix. Behind them:
  `ember-editor perf`. See `docs/guides/performance.md`.
- **A winter world** (ADR-125): wind, weather, marks, a zooming camera and a
  night sky, for any outdoor game. `WindZone2D` blows a seeded wind with gusts
  that roll across the world and swirls, everywhere or in a box; zones add up,
  and `physics.wind_at(pos)` / `physics.gust_at(pos)` read it (Rust:
  `NodeTree::wind_at`). `Particles2D.wind_factor` carries particles with it,
  and a shader `vec2` parameter named `wind` gets it: the new **`sway`**
  material bends trees and grass by whole pixels. `Snowfall2D` snows in
  layers of depth wherever the camera looks, from light snow to a blizzard
  (`intensity`, blended), one batch a frame, and drives the new **`whiteout`**
  screen pass; **`frost`** grows ice in from the screen's edges.
  `Particles2D::breath()` and `snow_puff()` are presets. `Decals2D` keeps
  marks stamped from Luau (`stamp(texture, pos, rotation)`): footprints that
  can fill in, drawn by chunk. `Camera2D` gets `zoom_to(factor, seconds,
  ease)`, `frame(targets, margin, seconds)` / `release` and `whole_zoom`
  (1x to 8x close-ups and 1/2 pull-backs with sharp pixels). `Sky2D` turns
  through night, dawn, day and dusk with twinkling seeded stars and sets a
  `Darkness2D` to the hour's light. A `RigidBody2D` with `wind_drag` above
  0 (0 by default) is pushed by the wind too. `ember-player/wintercheck`
  shows it all. See `docs/guides/weather.md`.
- **Help in the editor** (ADR-117), offline. F1 opens it; with a node
  selected, on that node's page (its properties, signals and methods).
  Help › What's New and All Changes show the release notes, and the
  first game opened after an update shows What's new once
  (`help.last_seen_version` in the editor's settings). A searchable list
  holds every node, the Luau API, the guides and the changes; links,
  Back (Alt+←) and the arrows move between pages. The node pages are
  made from the node classes, so a new node gets its page by itself; a
  test fails when a built-in node has no summary or a property no
  description. `make help-docs` (`ember-editor docs <folder>`) writes the
  pages as Markdown files with an `index.json`, for the website. See
  `docs/guides/help.md`.
- **Touch controls and gestures** (ADR-115). Two new UI nodes press your
  actions from a touch screen: `TouchButton` holds an action while a finger
  is on it, and `TouchJoystick` holds left, right, up and down as it leans
  (fixed, or floating where the thumb lands, with a dead zone) and gives its
  `value` to scripts. Anchor them in the corners; the same game code then
  plays with keys, a pad or a phone. A stick and buttons work at once, one
  finger each, and `touch_only` hides them on a desktop. Luau reads
  gestures from the other fingers: `input.gestures()` and
  `input.gesture(kind)` give taps, double taps, long presses, swipes (with
  direction and speed), drags, pinches (with a scale) and two-finger pans.
  Project Settings › Touch › *Mouse plays a finger* (`mouse_touch`) lets you
  try it all with the mouse, in Play, on the desktop and in a browser; real
  touches work on the web build. `ember-player/touchcheck` is a small game
  to try them. See `docs/guides/touch-controls.md`.
- **Pixel-perfect camera** (ADR-112). Project Settings gets a *Whole-number
  scale* (`scale: Integer`): the canvas is grown by 1x, 2x, 3x… only, centred,
  with bars, so every art pixel is the same size. `Camera2D` gets `pixel_snap`
  (the camera lands on whole art pixels: nothing swims or shimmers) and
  `smooth_scroll` (the sub-pixel rest is shown by moving the picture in whole
  screen pixels, the HUD stays still). All off by default; see
  `docs/guides/pixel-perfect-camera.md`. For backends and games:
  `Camera2d::letterbox_integer(_rect)`, `Camera2d::snapped_offset`,
  `SceneLoop::with_canvas_scale`, `DrawPass`.
- **Screen passes** (ADR-112): four built-in materials for a `ScreenEffect`:
  `grade` (a colour table, tint and saturation), `dither` (an ordered dither
  with a 2, 4 or 8 pattern), `grain` and `edges` (a line where colours change).
  They stack by `z`, show their parameters in the inspector, and are set,
  switched and tweened from Luau. Off until a scene adds the node; same look
  on desktop and on the web (GLSL ES 1.00). See `docs/guides/screen-passes.md`.
- **`palette_swap`**, a sprite material: a sprite's palette is swapped for a
  row of a small palette picture; `variant` picks the row and blends between
  two, so a tween can fade day into night.
- **A picture as a shader parameter.** An `.eshader` can declare
  `uniform sampler2D lut;`: the scene gives its path (inspector, scene file,
  `set_material_param("lut", "art/x.png")`), the shader gets `lut_size`.
- `ember-player/passcheck`, a small game that shows all of these (keys 1 to 6),
  native and on the web.
- **Parallax layers** (ADR-114). A new node, `ParallaxLayer`, moves its
  children slower or faster than the camera: `scroll_factor` 0 keeps a sky
  still, 0.5 makes far hills glide, more than 1 rushes bushes past in front.
  `repeat_size` repeats a strip of art without end, `fog_amount` and
  `fog_color` fade a far layer into the mist, `scroll_offset` lets a script
  make clouds drift. A layer draws as one block at its `z`. In the editor it
  stays where you put it; with `pixel_snap` it lands on whole pixels too.
  Same look on desktop and on the web. See `docs/guides/parallax.md`, and
  `ember-player/parallaxcheck`, a small game with five layers.
- **Autosave and crash recovery** (ADR-113). While scenes or scripts are
  unsaved, the editor keeps recovery copies in its own folder (every 30 s
  and a moment after a change; Editor Settings › General › Saving turns it
  off or sets the time). After a crash or a forced quit, the next start
  asks: Restore (the work opens as unsaved changes), Discard, or Later. It
  says if a file changed on disk since. An autosave never writes your
  game's files; a Save, a clean quit or Don't save removes the copy. Two
  editor windows, a moved game, a deleted game and a damaged copy are
  handled. See `docs/guides/autosave.md`.
- **Aseprite files, read by Ember.** `.aseprite` and `.ase` files work as
  sprites with no Aseprite program and no export. Drag one from the
  Project tab onto the scene: an `AnimatedSprite` plays its first tag, and
  the inspector lists its clips and slices. Tags are clips with the time of
  each frame and their direction (forward, reverse, ping-pong); a tag that
  repeats plays that many times. Hidden layers stay hidden, and blend
  modes, opacity, linked cels and the indexed, grayscale and RGBA colour
  modes are read. Saving the file updates the sprite, in Play and in
  the editor's scene view. Slices give hit boxes: `sprite:slice(name)` in Luau
  (and `AnimatedSprite::slice_rect`, `fit_collision_shape`) gives the box
  at the frame shown, with nine-patch margins when the slice has a centre.
  The reader is a new small crate, `ember-aseprite`, which also writes
  small files for tests. See `docs/guides/aseprite.md`.
- **Normal maps** (ADR-111). `Sprite`, `AnimatedSprite` and `TileMap` have
  a `normal_map`: an image laid out like their colour picture, frame for
  frame and cell for cell. A `Light2D` shades them by the angle between
  each pixel's normal and the light, so lit pixel art shows relief, on
  the web (GLSL ES 1.00) as on desktop. Nodes without one are lit exactly
  as before, and a scene with no normal map draws as before. The
  encoding is tangent space, green up (guide: `docs/guides/normal-maps.md`).
- **`height` on `Light2D`**: how high the light hangs over the picture, in
  pixels (default 24). Low shows more relief, high lights flat.
- **Light preview in the editor.** L (Tools › Preview Light) puts a lamp
  under the pointer in the edit view, to see a normal map lit without
  building a scene. The inspector's Normal Map field is a picture
  picker; the file reloads when it changes.
- `RenderingServer::draw_normal_map`, and `Light::height`, for backends.
  `ember-player/litcheck` is a small game that shows a stone with and
  without a normal map (`ember-editor render crates/ember-player/litcheck`).
- **Picture tests.** Approved pictures of every demo and kit game (the player
  demo, the lit and web checks, the Platformer and Empty templates) are
  drawn in CI (Linux) with the headless `play` and compared. A difference fails and
  uploads the actual, expected and diff pictures. `make pictures` runs them;
  `make pictures-approve` approves new ones after an intended change. See
  `docs/guides/picture-tests.md`.
- **Browser matrix.** Web builds of four games (the player demo, the look
  and lit checks, the Platformer template) are played in headless
  Chromium, Firefox and WebKit in CI. A console error, a page error or a
  blank canvas fails the job; a table of frame times goes to the job's
  summary (software GL there, so not real-device numbers). `make browsers`
  runs it on your computer. See `docs/guides/browser-matrix.md`.
- **Frame times in the web page** (ADR-116). Every web build's page keeps
  its frame times in `window.__ember`: type `__ember.stats()` in the
  browser's console to see the mean and p95 frame time.

### Changed

- **Desktop games draw with wgpu** (ADR-145).
  `ember-player`, every exported desktop game and every game that opens
  its window with `open_window` now has the wgpu window, on Metal,
  Vulkan or Direct3D 12, with OpenGL ES 3 where there is none of them.
  Web builds are as before. A game changes nothing for it. The older
  `run`, `run_window`, `run_window_with` and `MacroquadRenderer` are
  deprecated: they still open macroquad's window, and go when macroquad
  does. With no window to open, a game says why and ends with exit code
  1, and so does `ember-editor play --window`.
  `EMBER_FRAME_STATS=1` works in the new window too, and leaves out the
  wait for the display.
- **The editor and its tools draw with wgpu** (ADR-146). The editor's window is the one desktop games
  have, so Play shows a game as its export will. `play`, `render`,
  `test` and `perf` draw with wgpu unless told `--backend`, and so need
  no display any more, only a graphics adapter; `--backend macroquad`
  draws as the web still does. A CI machine that ran `ember-editor test`
  under Xvfb needs a Vulkan driver instead (Mesa's software one will
  do). `make pictures` follows, `make pictures-macroquad` draws the
  web's.
- **Sound on the desktop is the engine's own** (ADR-142). A desktop game, the player and the editor now play through
  a mixer of the engine's (`ember_servers::mixer`) on the system's
  sound device (a new crate, `ember-audio-cpal`, on cpal), in place of
  macroquad's sound. WAV, Ogg Vorbis and MP3 are decoded by one
  library. A game hears three things differently on the desktop:
  - `pitch` is heard (`AudioPlayer`'s `pitch`, `audio.play`'s third
    argument). It was accepted and ignored: a game that set it will
    now hear it.
  - A volume or a stop is for the one sound. It reached every sound
    playing the same clip.
  - The master volume is followed by what is already playing. It was
    applied to the next sound only, so music stayed as loud until its
    own volume was set again.

  A change of volume and a stop now take 5 ms in place of a cut, so
  they do not click. With no sound device the game runs silent, as
  before; if the device goes away, sound goes on unheard and comes
  back with it. At most 64 sounds play at once: one more takes the
  place of the oldest that is not looped. **A web build sounds as it
  did**: the browser decodes and plays, `pitch` is ignored there, and
  a volume or a stop is for the clip. `supports(PitchShift)` tells the
  two apart. Building on Linux needs ALSA's development files
  (`libasound2-dev`), as it did. cpal is under the Apache-2.0 licence.
- **`ember-audio-macroquad` is the web's sound only.** It calls the
  audio of macroquad's JavaScript bundle by bindings of the engine's
  own, and macroquad's `audio` feature and `quad-snd` are out of the
  build. `MacroquadAudio::adopt_clip` and the crate's `mq_audio`
  re-export are gone with them. `ember::prelude::MacroquadAudio` is
  kept as another name for `ember::host::Audio`.

### Fixed

- **`ember-editor check` finds a file with an apostrophe in its name.**
  It said `art/anna's_room.png` was not there when it was: it asked the
  editor's rule for new names, which takes no quotes.
- **The game's dev console drew its prompt as a box.** The console is
  drawn with the built-in font, which has Latin-1 and the euro sign and
  nothing more, and its prompt was `›`. The prompt is now `>`, and what
  the engine itself writes there with characters the font has not (the
  helpers' `→`, a table cut short with `…`) is spelled plainly (`->`,
  `...`). `Fonts::draws` tells whether a font has a character.
- **A volume that is not a number could stop a web game.** The browser
  refuses such a gain, and the error ended the page's frame loop. A
  volume or a master volume that is no number is now silence.
- **Two small leaks in a web build's sound.** A clip destroyed while
  the browser was still decoding it was kept by the page once decoded,
  and every sound ever played was remembered for a later `stop`. The
  clip is now let go when the browser is done with it, and only the
  last 256 sounds played once are remembered (and every looped one).

- **A normal map is cut by its sprite, the first one too.** The first
  sprite with a normal map in a frame was not cut by its own picture,
  so a normal map saved opaque lit the floor in the sprite's clear
  corners as if it were the sprite. Normal maps saved with their
  sprite's alpha, as the kit's were, did not show it.
- **A sprite with a normal map drawn after a shape keeps its relief.**
  With two or more such sprites in a frame and a shape or a plain
  sprite between them, the one after it could be lit flat.

- **A shader's mistake is told at the right line in a Multiply or
  Screen blend.** The line that chooses the blend's variant pushed the
  file's lines down by one, so the message named the line after.

- **A picture in the Project card shows whole** (ADR-130): fitted to the
  card's width at whole scales when it fits, smoothly smaller when it is
  large, centred, on a checkerboard when it has see-through pixels; it
  was drawn at its own size and cut by the card. A long file name is cut
  with "…" and no longer runs into its size.

- **Drawing a large tree no longer asks for its whole list again each
  frame** (ADR-133). `NodeTree::draw` built its list of draws from
  nothing every frame and sorted it with a second one: 63 MB asked of
  the allocator a frame for 100,000 nodes, and a peak of 1.4 GB of
  memory. The list is kept and sorted in place, only when needed: the
  peak is 147 MB (826 MB to 186 for 50,000 sprites). The 4000-sprite
  stress case asks for 107 kB a frame, from 2.6 MB.
- **The clock is no longer read for every draw and every node callback**
  (ADR-133). The profiler's timing of UI nodes read it whether the
  profiler was on or not: for nodes that draw nothing it was most of the
  draw's time.
- **A script that writes to many nodes in one frame no longer slows
  down with the square of their number** (ADR-132): 50,000 sprites moved
  by one Luau script took 566 ms a frame and take 40. About 21,200 fit
  in a 60 FPS frame, from 6,700.
- **The script time limit costs less** (ADR-132). The editor's Play,
  `ember-editor play`, `test` and `perf` stop a callback that runs for
  five seconds; the check read the clock at every turn of a Luau loop
  and now reads it once in 64. An empty loop turn went from 20 ns to 9,
  the `luau` stress case's work from 4.65 ms to 4.01. Exported games set
  no limit and were not affected.

- A `CarvableSprite` made or given a texture by a script has its pixels
  in that same call (no frame of 0); a split-off piece keeps the texture
  name and the groups. A hinge or weld whose motor, limits or springiness
  change is changed in place, so a hinge's angle no longer starts again
  from 0. Rectangles and meshes drawn over a normal-mapped tile are lit
  flat instead of by the tile's bumps (ADR-129).
- **A CanvasLayer drawn after a UiRoot stays on the screen.** A UiRoot
  leaving screen space put the world camera back even inside a
  CanvasLayer, so a later layer moved with the `Camera2D` (on a notched
  phone it looked shifted). Screen space now nests (ADR-128).
- **Centred `Label2D` text is sharp** in a `sharp_pixels` game: its lines
  sit on whole units instead of half a pixel off.
- **`perf.frame()` in a headless or two-pass run**: a snapped, smoothly
  scrolling pixel camera draws in two passes, and the profiler closed a
  frame after each, so `perf.frame()` showed zero script, physics and
  process time. The passes now add up into one frame.

- **A PNG saved while the game plays shows the new picture.** `Sprite`,
  `AnimatedSprite` and `TileMap` kept the id of the texture they first
  loaded, and a reload makes a new texture and destroys the old one, so
  the node drew nothing or a wrong picture. They now follow the reload
  and keep a `Nearest` filter. The editor's scene view looks twice a second for saved PNGs
  and shows them too. A UI `Image` loaded by path follows the reload too.
- **Aseprite files play and look as in Aseprite.** Each way of a
  ping-pong tag is one repeat, and its turning frame shows once. A group
  with opacity is drawn whole, then laid at its opacity. Frames too wide
  for one row pack into a near-square sheet; a sheet over 8192 pixels on
  a side is refused with a message.
- **A normal map saved fully opaque covers only where its sprite
  shows**: the colour picture's alpha cuts the normal map's.

- **No sound device is said once in the log.** With no device to open,
  desktop sound went silent without a word, so a log could not tell a
  game with no sound from a playing one. The game still runs; the
  engine now warns once (`... (the game runs on without sound)`).

## [0.4.3] — 2026-12-20

A faster editor for big games, and a clean web console. Nothing a 0.4
game uses has changed.

### Fixed

- **The editor stays fast with big games.** The frame passes skip nodes
  that do nothing each frame (built-in nodes and UI controls with no
  script), text measures are kept, and the Scene and Project tabs make rows
  only near the view. On a large game the editor's frame went from about
  3 s to under 10 ms. `Node::wants_process` and `wants_physics_process`
  let a node type say it has no `process`; `EMBER_FRAME_STATS=1` prints
  frames a second and frame work (desktop). Debug builds now optimise the
  crates Ember depends on.
- **No WebGL error when text needs new letters.** When text used letters
  or a size not drawn before, the web console showed "glBindTexture called
  with an already deleted texture" (Moon Gate, on opening a level): the
  font atlas grew and miniquad bound its deleted texture again. The
  renderer now draws what is queued and binds another texture before the
  atlas grows. Nothing changed on screen.

## [0.4.2] — 2026-12-20

Small additions for touch and portrait games, softer light and text on
several lines, shortcuts for every keyboard layout, and a texture fix.
Nothing a 0.4 game uses has changed.

### Added

- **Fingers in `ember-editor play` and `render` input files.** A `touch`
  line moves a finger as a phone's screen reports it, so touch games can be
  tested with no window: `touch down 100 50`, `touch move 120 50`, `touch
  drag 140 50 8` (slides there over 8 frames), `touch up`, `touch cancel`,
  `touch tap 30 40` (down for one frame) and `touch hold 30 40 20`. An id
  first tells fingers apart (`touch down 2 60 50`, `touch up 2`), so two can
  pinch. Games see them through `input.touches()` (started, moved, held,
  ended), and a drag fires the action map's swipes. A finger that lifts
  before it touched, or touches twice, is an error naming its line. The
  mouse does not follow a finger. `play --help` lists the forms.
- **A limit to how far the canvas grows.** `max_canvas: Some((830, 1280))`
  in `game.eproject`'s `window` (Grow up to, on the Canvas card) stops a
  `Wider`, `Taller` or `Both` canvas at that size; past it the window shows
  bars, or the `backdrop`. A portrait game can show more scenery at the
  sides of a desktop window without an ultra-wide screen running past its
  art.
- **The Screen blend.** `blend: "Screen"` on sprites, shapes and
  particles, beside Alpha, Add and Multiply: it only lightens, so mist and
  lantern haze stay soft where Add burns to white. Project shaders lay it
  too.
- **`Label2D` lines.** A line break in `text` starts a new line (it drew a
  space), `wrap_width` breaks lines wider than it at spaces, and
  `line_spacing` sets how far apart they are (1.25 times the font size).
  Every line aligns on the origin. The inspector shows a line break as
  `\n`, and `\n` typed there is one.
- **Editor shortcuts follow the letter typed.** On an AZERTY or QWERTZ
  keyboard Cmd/Ctrl+Z is the key that types `z`, not the one where a US
  keyboard has it; the same goes for every letter shortcut and the move,
  rotate and scale tools. The editor learns the layout from typing, and a
  shortcut teaches its own key, so the first press is right. Games,
  in the editor too, still read keys where they sit.
- **`input.to_world(point)`** in Luau: any point in screen units, like a
  finger's `position` from `input.touches()`, in world units through the
  camera, as `input.pointer_world()` does for the pointer.

### Fixed

- **A texture a script sets shows in that frame.** A `Sprite` whose
  `texture` a script changed drew the old picture for one more frame
  when the script ran after it; it now loads before the frame is drawn.
  A `Label2D`'s `font` set from a script now loads at all (it loaded only
  when the scene started).

## [0.4.1] — 2026-12-19

A fix for blurred text. Nothing else has changed.

### Fixed

- **Centred and right-aligned text is sharp.** A line an odd number of
  pixels wide started on a half pixel, so a loaded font's strokes spread
  over two pixels at half strength ("Floor 7/7" soft beside a sharp
  "Floor 1/5"). The renderer now starts every line of text on a whole
  pixel of what it draws on: a game pixel in sharp pixel mode, a physical
  pixel on a high-DPI window. Labels, UI widgets and the editor all
  benefit; rotated or flipped text is drawn as before. With a smooth font
  whose letters are a fraction of a pixel wide, single letters can still
  fall between pixels; pixel fonts are fully sharp.

## [0.4.0] — 2026-12-19

v0.4, "Play Anywhere": lights and shadows, shaders, gamepads, fullscreen
and the clipboard, a save kit, and an editor that can be driven without a
mouse (a Luau API, commands with no window, a console, a profiler, a live
inspector, a shell and a bridge for MCP clients), in a new editor look,
with demos the editor plays by itself. Nothing a v0.3 game uses has
changed. Its decisions are ADR-088 to ADR-109, on the design notes'
v0.4 decisions page; each entry names its own.

### Added

- **Demos of the editor** (`docs/guides/demos.md`). A short Luau script
  plays the editor by itself, on its real UI: a pointer glides to each
  button, fields fill one character at a time, shortcuts show as key
  chips and captions explain, in both themes. Targets are named by what a
  person sees (`"Play"`, `{ tooltip = "Add a node" }`, `{ tab = "Console" }`,
  `{ row = "Position", field = 2 }`), and a missing or doubtful one stops
  the demo with its line and the closest texts. `ember-editor demo
  <script> [game]` or `make demo` plays one in a window (Space pauses,
  Escape stops, `+`/`-` change the speed); `make demo-record` saves it as
  an mp4 (with ffmpeg) or PNG frames; `--check` plays it with no window at
  full speed, for tests. The start screen offers the built-in demos under
  "Watch a demo", with their length, and Help lists them too.
  A demo works on a copy of the game; its Shell commands are listed and
  typed only if the viewer agrees; the bridge cannot start one.
- **The Grand Tour** (`demos/tour.luau`, Help › "Demo: Make a Game from
  Nothing"), about eight and a half minutes: from the start screen, New Game makes
  *Firefly Night*, a firefly you fly over a rippling pond at night. On
  the way it shows the docks and their shortcuts, Add Node and its
  search, the gizmo, the inspector (dropdowns, the colour picker, Process
  mode), a water shader and a Tween picked from its target list, a
  Light2D in a Darkness2D, particles, a Label2D, a script typed in the
  script view, Project Settings' input map, Play with the arrow keys, the
  Console in the game, the live inspector's Keep, the Profiler, the
  Shell, Export, and Editor Settings' Ember Light, accent and "Put back
  the defaults". `--check` plays it in about ten seconds, and a test
  checks the game it saves. Demos gained what it needed: `{ node =
  "Firefly" }` points at a node in the scene view (drag it to move it),
  `demo.key("right", 1)` holds a key, and `demo.type` presses Enter for
  `\n` (the script view indents the code itself). A built-in demo says
  whether it plays on the sample game or starts on the start screen.
- Demos play at a pace a first-time viewer can follow. A caption stays
  until it has been read (0.4 s a word and 1.5 s, at least 2.5 s) while
  the next steps play under it; the pointer glides calmly and rests on
  its target before it clicks; text is typed about ten characters a
  second; each step's result shows for about a second. `--speed` and
  `+`/`-` still scale it all, and `--check` still skips every wait.
  Captions are read on the viewer's clock, so a script hurrying through
  repeated steps with `demo.speed` does not hurry them. The first-scene
  demo now runs about 80 seconds.
- A demo's window opens as large as the screen allows (below the menu
  bar, beside the Dock; not fullscreen), through a new window request,
  `Maximize` (ADR-093). macOS only: elsewhere the window keeps its size.
  `--window editor` keeps the editor's own size and `--window WxH` asks
  for one; a recording starts once the window has its size.
- `make ui-shots PROJECT=<folder>` (`scripts/ui-shots.py`): pictures of
  every piece of the editor's UI in both themes (the bars, docks, scene
  view, floating bars, each dialog, each bottom tab, the Project tab,
  Play, the start screen), cut out with the rects the editor writes under
  the new dev aid `EMBER_EDITOR_PARTS`, with an `index.html` to look
  through them; the Console is also pictured with lines in it (typed with
  the dev aid `EMBER_EDITOR_CONSOLE`). Needs Pillow.

#### Looks: lights, shadows and shaders

- **Lights** (ADR-090). `Darkness2D` makes a room dark and `Light2D` lights
  it: round or a beam, with a colour, a radius and soft edges. What is
  drawn above the darkness's `z` stays bright. The editor's scene view
  shows them, with a handle for the radius.
- **Shadows** (ADR-101). A `Light2D` with `shadows` on is stopped by what
  casts a shadow: the colliding tiles of a `TileMap` that has a
  `collision_layer` (`casts_shadow`, on by default), and a `Shape2D` or
  `CollisionShape2D` with `casts_shadow` on. A wall is lit on the face
  that looks at the light and dark behind; a lamp set in a wall shines out
  of it. `tree.set_shadows(false)` (Rust: `NodeTree::set_shadows`) turns
  every shadow off, for a game's settings or a slow machine. Shadows are
  off on each light until asked for, show in the editor's scene view and
  work in the browser (WebGL 1). Measured: 64 lights with shadows over a
  map of 920 cells cost about 2.2 ms of CPU a frame, natively and in the
  browser.
- **`Occluder2D`** (ADR-105). A node that only stops light: a closed
  polygon of `points` in its own space, moved, turned and scaled like any
  2D node, for a shadow no sprite or shape gives (a roof's edge, a rock
  painted on the background). The game does not draw it. The editor lists
  it in Add Node, shows its outline faintly in the scene view and lets its
  points be dragged, as a `Path2D`'s. The polygon need not be convex.
- **Soft shadow edges** (ADR-105). `shadow_blur` on a `Light2D` is how
  big the lamp looks to what casts its shadows, in units: 0 (the default)
  keeps edges sharp, more gives each edge a soft band that widens away
  from the caster. It costs no extra pass or picture, one more shader made
  on first use, and works in the browser (WebGL 1). Measured with 64
  shadowed lights over 920 cells: about 0.7 ms more CPU a frame than sharp
  ones.
- **Tiles that let light through** (ADR-105). A tile in a tile set has
  `casts_shadow` (on by default): turn it off for a tile that stops bodies
  but not light, such as a low fence or glass. The editor's Tiles tab has
  a Casts shadow button beside Collides. `ember-editor check` now reads
  every `.etileset`, says which field it does not know (a mistyped
  `casts_shadow`), and finds a `tile_set` that names a missing file.
- **Shaders** (ADR-097). `material` on `Sprite`, `AnimatedSprite`,
  `Shape2D`, `Label2D`, `Particles2D` and `TileMap` draws the node through a
  shader: one of five built in (`outline`, `flash`, `dissolve`, `water`,
  `crt`) or a `.eshader` file of the game's. `material_params` holds the
  values the scene sets; the rest keep the shader's defaults. A new
  `ScreenEffect` node shades everything drawn before it, the HUD too when
  it sits on a layer above it: an old TV with `crt`. A shader file is a
  GLSL ES fragment with `vec4 fragment()`, and each `uniform float speed =
  2.0;` becomes a field in the inspector. The inspector has a Material
  section, a picker with the built-ins and "+ New shader"; Luau has
  `h:material_param(name)` and `h:set_material_param(name, value)`. A shader
  saved while playing reloads. One that does not compile is an error in
  Output (and in the browser's console), with its file and line, and the
  node draws as it would without it. `ember-editor check` reads shader
  files and material names.
- **A tween moves a shader's parameter.** A `Tween` whose `property` is
  `material_params/progress` moves the `progress` of its target's
  material: a toy that dissolves when found, a glow that pulses, with no
  script. It takes floats, `vec2`s and colours, starts from the value the
  scene set (else the shader's default) when `from` is empty, and keeps
  running when the shader reloads. The same path works in the scene file,
  in the inspector's `property` field and from Luau
  (`tween.property = "material_params/progress"`); in Rust,
  `Tween::to("", 1.0, 0.5).material_param("progress")`. In the
  inspector, the list button beside a tween's `property` offers what its
  target can move: its properties that are numbers, Vec2s or colours, its
  script's such exports, then its material's parameters
  (`material_params/…`), so no path needs typing.
- **Looks for sprites and shapes** (ADR-090). `blend` (`Alpha`, `Add`,
  `Multiply`) on `Sprite`, `AnimatedSprite`, `Shape2D` and `Particles2D`;
  `flash` and a one-pixel `outline` on the two sprites.
- **Sharp pixels** (ADR-090). `sharp_pixels` in `game.eproject` draws the
  canvas at its own size and then grows it whole, so pixel art stays even
  at any window size. Project Settings has the switch.
- **Windows of another shape** (ADR-090). `fit` shows more of the game in a
  taller or wider window, and `backdrop` puts a picture behind the canvas
  instead of black bars.

#### Input, devices and the window

- **Gamepads** (ADR-095). Pads now work, natively (gilrs: macOS,
  Windows, Linux, Steam Deck) and on the web (the Gamepad API, in
  `ember_platform.js`), plugged in or out while playing; every pad drives
  the same actions. Sticks and triggers bind to actions as `axes:
  [LeftStickLeft, …]`, past the map's `dead_zone` (0.2), and make
  `input.axis` and `input.vector` analog: a stick half pushed moves at
  half speed. New buttons `LeftTrigger`, `RightTrigger`, `LeftThumb`,
  `RightThumb`. Luau: `input.strength`, `input.stick`, `input.trigger`,
  `input.gamepads`. In Project Settings, "+ Pad" also binds a stick or
  trigger pushed past halfway. A Linux build needs `libudev-dev`.
- **Fullscreen and the clipboard** (ADR-093). `fullscreen: true` in
  `game.eproject` (or Project Settings) opens the game fullscreen on the
  desktop; `window.set_fullscreen(on)` and `window.is_fullscreen()` switch
  while playing. Fullscreen is borderless on every desktop OS, so there is
  no separate borderless mode. `clipboard.copy(text)` puts a save code on
  the clipboard, and `input.pasted()` is what the player pasted. Text fields
  take a paste (Cmd or Ctrl+V), in games and in the editor's fields and
  script view. On the web, fullscreen and copying wait for the player's
  next click or key when the browser asks for one.
- **Text files in and out** (ADR-093). `files.export(name, text)` saves to
  the player's Downloads folder, never over a file, or downloads it on the
  web; `files.exported()` says where it went. A file the player drops on the
  window comes in through `files.opened()`, natively and on the web;
  `files.pick()` opens the browser's picker (there is none on the desktop).
  Files over 4 MB or not text are left out.
- **Keys `Equal` and `Minus`**: the two keys left of Backspace (`=` and
  `-` on a US layout), physical like the rest, for action maps and
  `input.is_key_pressed`.

#### Saves

- **The save kit** (ADR-094). `saves.write(slot, data)` seals a save with
  a checksum and the data's version and keeps the ones before it as
  rolling backups; `saves.read(slot)` gives the newest whole one, brought
  up through the game's migration steps (`saves.setup`), and says when it
  fell back. `saves.code(slot)` is the save as one line to copy or keep
  as a file, and `saves.import(slot, code)` takes it back in another copy
  of the game (a demo's save in the full game). Rust:
  `ember_assets::save_kit::SaveKit`.

#### Scripts

- **More for scripts** (ADR-089). Nodes tell their name, parent, children,
  groups and place in the world; timers, tweens, animated sprites,
  particles, sounds, music and cameras get their methods
  (`sprite:play("run")`, `camera:shake(2, 0.3)`…); `physics.ray`,
  `input.touches`, `tree.view_size` and the master volume. A script's own
  field or function of the same name still comes first. See `API.md`.
- **Music in layers.** A `MusicPlayer`'s `volume` can change while it plays,
  and players with the same `sync` start together.
- **Pause one node** (ADR-109). A fourth process mode, `disabled`, stops a
  node and everything under it, paused tree or not: a `Tween` holds still,
  a `Timer` stops counting, a player plays nothing until it runs again.
  `ready` and drawing go on. Scenes save it (`process_mode: "disabled"`,
  written only when it is not `inherit`), scripts set it with
  `h:set_process_mode("disabled")` and read it with `h:process_mode()`
  (Rust: `ProcessMode::Disabled`, `NodeTree::is_process_disabled`).
- **A comment describes an export** (ADR-108). In an `export` table written
  over several lines, a `--` comment after a field, or on the lines just
  above it, is the field's tooltip in the inspector.

#### The editor

- **Zoom and pan the scene view.** The Scene tab opens with the game's
  screen fitted to the view, and fits again when the window or a dock
  changes size until you zoom or pan yourself. Cmd+scroll (Ctrl+scroll on
  Windows and Linux) zooms about the pointer, scrolling pans (Shift+scroll
  sideways), and Space+drag or the middle button drags the scene. Cmd/Ctrl+=
  and Cmd/Ctrl+- step through 10 % to 1600 %, Cmd/Ctrl+0 fits, Shift+1 shows
  actual size and F frames the selection (the whole scene with nothing
  selected). A small control in the view's corner (– 150 % + Fit) and the
  new View menu do the same; the status bar shows the zoom. Picking, the
  handles, snapping and the tile brush work at any zoom, and the handles
  keep their size. Each scene keeps its zoom while the editor is open;
  nothing is saved in the game. The Game tab still shows the running game
  fitted. F no longer toggles back to the screen: Cmd/Ctrl+0 does.
- **Docks you can resize and hide** (v0.4 D7.3). The left dock (Scene,
  Project), the right dock (Inspector, Signals) and a new bottom
  dock (Output, Console, Shell, Profiler as tabs of one panel) resize by
  dragging their inner edge; a double click puts an edge back. The
  toolbar's three dock buttons (lit while their dock shows), Cmd+B (left),
  Opt+Cmd+B (right), Cmd+J (bottom) and the View menu show and hide them
  (Ctrl for Cmd on Windows and Linux); Shift+Cmd+F shows the scene alone
  and again brings the docks back. A hidden side dock leaves a thin rail
  of its tabs' icons, the hidden bottom dock a strip of its tabs' names: a
  click shows the dock on that tab. The scene view takes the rest, and
  the bottom dock sits under it instead of over it, so the zoom control
  stays in sight. In a small window the docks shrink to their minimums
  before the scene view does, and nothing overlaps. Sizes, docks shown
  and each dock's tab are saved for you in the editor's `settings.json`
  (never in a game); View > Reset Layout puts them back. Run > Output,
  Shell, Console and Profiler and their keys still open each tab.
- **A quieter Play** (v0.4 D7.3). Errors no longer open the Output panel:
  they are counted on its tab until you look. The Output panel also
  lists, dim and stamped with the time, what the editor did: Play, Stop,
  a node picked in the game, a save.
- **The bottom dock's new look** (v0.4 D7.3). Tab chips on a header
  strip, Clear and close as icon buttons at the right of each tab, a long
  header cut with "…" instead of running into its buttons (Pause's hint
  is now its tooltip), the Profiler's frame bars stacked by part in the
  theme's colours with a labelled 16.7 ms line, and the zoom control's
  steps as icons.
- **The Console and the Shell in the new look** (v0.4 D7). Empty, the
  Console says what a line does (on the open scene through the `editor`
  table, one undo step a line; in the game while it plays) and offers a
  line or two to try: a click puts one in the line. A small chip in its
  head says where a line runs, Scene or Game (its tooltip says more),
  instead of a long note cut with "…". The line to type in belongs to the
  pane, its `›` inside and a short placeholder; what was typed shows dim
  after `›` (`▶` in the game), errors after a red `×`, code in the
  monospace font. The Shell lost its orange box: the terminal sits on the
  pane at its padding in the theme's colours (on Ember Light its sixteen
  colours turn darker so they read), and its cursor says whether it has
  the keys (a solid block, or an outline).
- **A new look** (v0.4 D7). Neutral dark greys with one ember orange
  accent for selection, focus and the main action (it was blue), rounded
  corners (6 px on fields and buttons, 7 on dock tabs, 8 on tooltips, 10
  on menus, popups and dialogs, which also get a soft shadow), the
  current dock tab as a warm chip, and 28 px rows. Every text colour reads
  at 4.5:1 or more on every surface it sits on. The selected node's
  outline in the scene view is orange; the running node picked in the
  game is gold. Games look exactly as before. The colours and corners
  are one palette of named tokens (`EditorTheme`, hex strings in JSON),
  ready for themes of your own.
- **Handles that answer** (v0.4 D7.5b). The handle under the pointer
  brightens and thickens, a node under it shows its outline, and the
  pointer takes the drag's shape (four arrows to move, resize arrows
  along a scale handle or a corner, a hand to turn). While dragging, a
  small label by the pointer reads out the change in scene units: "+12,
  −4" and the new position, "35°" (snapped with Shift), "×1.5, ×1.5",
  "32 × 18", "r 12", "Point 3: 40, 12". A small square between the move
  arrows moves on both axes. The handles and the collision and occluder
  outlines take their colours from the palette (new tokens `gizmo_shape`,
  `gizmo_point`, `gizmo_multi`, `collision`, `occluder`); collision
  shapes are now teal, apart from the orange selection.
- **One gizmo for a multi-selection** (v0.4 D7.5b). With two or more
  nodes selected, one gizmo sits at the centre of their combined box and
  moves them, turns them about that centre and scales them from it, each
  node in its own parent's space, as one undo step. Shift moves them by
  whole grid steps. A node without a position is left as it is and the
  label says how many moved. Arrow keys nudge every selected node by a
  scene pixel (a grid step with Shift), even inside a scaled or turned
  parent, as one step; a child of a selected node goes along with it
  once.
- **Tooltips in the inspector** (ADR-108). Resting the pointer on a
  property's name or its field shows what it does after half a second, with
  its unit or range when it has one. Every built-in property has a
  description (the lights' colour and strength fields will follow). A
  material parameter shows its shader comment, its range and its default; a
  script export shows its comment. The toolbar buttons say what they do and
  their keys. The tooltip never takes a click or a key.
- **Describe a shader parameter** (ADR-108). A `.eshader` uniform's comment
  is its description, as before, and `///` lines just above it now count
  too. A comment that starts with `[min, max]` gives its range:
  `uniform float progress = 0.5; // [0, 1] How much has gone`. The range
  is a hint; nothing clamps the value. The five built-ins are described.
  A range is for a float, an int or a vec2. One written wrong (`[0 1]`,
  `[1, 0]`, or a range on a bool or a colour) stays plain text, and
  `ember-editor check` tells it at its line.
- **`classes` describes each property** (ADR-108). `ember-editor classes`
  prints a description under each property, and `classes --json` gives
  every property a `description` (empty when none is known) and lists the
  built-in shaders with their parameters (`shaders`: kind, default,
  description, range). `API.md`'s property tables have the same text.
- **The editor without a window** (ADR-091). An `editor` table in Luau
  edits scenes as the editor's panels do, one undo step per call:
  `editor.add("Sprite", { parent = "Room", texture = "art/bone.png" })`,
  `instance`, `set`, `move`, `script`, `connect`, `save`… See `API.md`.
  `ember-editor run <game> <script.luau>` runs such a script,
  `ember-editor check <game>` finds unknown or refused properties, missing
  files, scripts that do not compile and broken connections, with the file,
  the line and a near name, and `ember-editor classes --json` lists every
  node class with its properties, signals and methods. Editor scripts go in
  a game's `tools/` folder, which exports leave out; `check` compiles them
  without running them. Make targets: `edit-script`, `game-check`,
  `classes`.
- **The editor table checks the files it is given.** `editor.set` and
  `editor.add` refuse a texture, tile set, shader, scene or other file
  that is not in the project, and name the nearest one: for
  `art/lmap.png`, "did you mean `art/lamp.png`?". An empty value still
  clears it. `ember-editor check` names the nearest file
  too, and now also finds a missing tile set.
- **`ember-editor check` reads what a `Tween` moves.** Its `target` must
  name a node of the scene, as a path from the tween (`..` is its
  parent), and its `property` one that node has, or its script exports,
  of a kind a tween moves: a number, a Vec2 or a colour. A bool or a
  string is told. `material_params/<name>` needs a material on the node
  whose shader has that parameter, as a float, a vec2 or a colour. Each
  problem names the nearest node, property or parameter: for `modulte`,
  "did you mean `modulate`?". What the scene leaves out, a node inside an
  instance and a tween with its own script are not checked.
- **`--print` shows more:** each node's script, the values its scene gives
  the script's exports, its groups, and the scene's connections. A scene in
  a game folder now prints with the game's instances.
- **A console** (ADR-098). Run > Console opens a tab beside Output and
  Shell with a line of Luau and its history (Up and Down, kept across
  Play). While the game plays, the line runs in the game: `root` is the
  scene's root, `tree.find("Player").position` answers `vec2(40, 200)`,
  and `x = 3` is kept for the next line without any script seeing it.
  Otherwise it runs on the open scene with the `editor` table, one undo
  step per call. Helpers: `scene(path)`, `spawn(what, at)`, `pause()`,
  `resume()`, `speed(scale)` and `help()`. Errors name the line
  (`console:1: …`). While the line has the keys, the game gets none;
  Escape gives them back. The same lines work in `ember-editor run`
  scripts.
- **Tab and several lines in the console** (ADR-106). Tab completes the
  word before the caret: globals, the helpers, `editor` and its functions
  while editing, the variables lines kept, and the fields of a table or a
  node after `.` or `:` (`root.ju` → `root.jumps`). When several names
  fit, it puts in the part they share and lists them; nothing runs to find
  them, so `f().x` completes nothing. A line that leaves a chunk open (an
  open `function`, `do`, `if`, bracket or long string) waits for the next
  one under a `…` prompt, and the chunk runs as one; Shift+Enter always
  adds a line, Escape drops the waiting lines. A chunk shows its last
  line's value and is one entry of the history.
- **A dev console in the player** (ADR-098). In `ember-player <folder>`,
  the key under Escape (`` ` ``, `²` on a French keyboard) or F1 opens a
  console over the game. Exported and web games have none unless
  `game.eproject` says `dev_console: true`. It runs in the game's Luau
  sandbox, like the editor's.
- **A profiler** (ADR-099). Run > Profiler opens a tab beside Console that
  shows, while the game plays, each frame's time for scripts, physics,
  process, UI and drawing, the frames per second, the draw requests and
  the node count, and the slowest scripts by file. Scripts read the same
  with `perf.frame()`, `perf.scripts(n)` and `perf.slowest()`, and time
  their own code with `perf.clock()`. In Rust: `tree.set_profiling(true)`
  and `tree.profile()`. Off by default, when it costs nothing you can
  measure; on, about 13% with 2000 scripted nodes. Times are the CPU's.
  On the web they are to the millisecond.
- **The profiler's last five seconds** (ADR-106). The Profiler tab draws
  the last 300 frames as bars, each stacked by part in the colours of the
  rows beside it, with the 16.7 ms line, and gives the slowest frame kept.
  Hovering a bar shows that frame's numbers and scripts; a click picks it
  and pauses the graph so a spike stays to be read; **Pause** and
  **Resume** hold and free it. The frames are kept only while the tab is
  open, so the profiler still costs nothing when it is off.
- **A live inspector** (ADR-102). While the game plays in the editor, the
  outline's first tab becomes **Game**, on a green strip like the status
  bar: the running tree, with the nodes the game made (marked `new`) and
  without those it freed. A click on one shows its values in the right
  dock as they change, its script's exports included, and a value typed
  there (Enter) changes the game at once. **Keep** writes the node's
  changes into the open scene, **Keep all** every change, each as one
  undo step; a changed value is marked, and × puts it back. Keep writes
  the value you set, not where the game took it since. Nodes the game
  made, nodes inside an instance and nodes of another scene can be
  changed but not kept, and the inspector says why. What is not kept is
  gone on Stop, and Output says how many.
- **Pick a running node in the game view** (ADR-106). The node the live
  inspector shows is outlined in the game, as the selection is in the
  scene view, also under the game's camera and in the HUD. **Pick**, over
  the game view while playing, turns pick mode on: a click in the game
  picks the node under it, and the game gets no click. Cmd+click (Ctrl+click
  on Windows and Linux) picks once without it. A plain click still reaches
  the game. A tile map, or a HUD box that draws nothing, is picked only
  when nothing else is under the pointer.
- **A shell in the editor** (ADR-096). Run > Shell opens your own shell
  (`$SHELL`, PowerShell on Windows) in a tab beside Output, in the game's
  folder: colours, 5000 lines to scroll back, full-screen programs such as
  `less` or `vim`, drag to select, Cmd+C (Ctrl+Shift+C) to copy, paste,
  several tabs. It keeps running while hidden or playing. Only you type
  there: nothing in a project starts a command, and no game or export
  contains it.
- **Pictures without a window** (ADR-100). `ember-editor render <game>
  [<scene>] -o shot.png` saves a picture of a scene as the player draws it,
  looks and lights included. `ember-editor play <game> --frames 120 --snap
  30,60 --input hands.txt` plays it and saves the frames asked for; the
  game's prints and errors, the pictures and what the game asked of its
  window go to stdout, each line with its frame (`[30] snap: main-0030.png`).
  A run is the same every time: one physics step a frame, `math.random`
  seeded (`--seed`), saves in a folder of its own. An input file says what
  the player's hands do, one line a frame (`10 press jump`, `40 hold right
  25`, `60 click 200 120`, `80 snap`); `play --help` shows it all. On macOS
  no window shows and the focus stays where it was; elsewhere a small window
  opens for the run. `--size` sets the picture's size. Make targets: `shot`,
  `test-pictures`.
- **An editor bridge for MCP clients** (ADR-103). Run > Editor Bridge (MCP)
  lets Claude, or any MCP client, work in the editor window you have open:
  read the scene tree and a node, get and set the selection, run Luau with
  the `editor` table, see a PNG of the viewport, read Output, play and stop,
  and use the console in the running game. Each Luau call is one undo step
  (Cmd+Z takes it back) and a line in Output. Off by default and for one
  window only; it listens on `127.0.0.1` with a new token each time, shown
  in the menu bar's chip, and goes off when the game closes. The client
  launches `ember-editor mcp` (`claude mcp add ember -- ember-editor mcp`),
  which finds the editor through a session file only you can read. No
  shell, no file outside the game, no script a file names. MCP `2026-07-28`
  and the `initialize` revisions back to `2024-11-05`. Setup:
  [`crates/ember-editor/BRIDGE.md`](crates/ember-editor/BRIDGE.md).
- **Icons** (v0.4 D7.2). The toolbar's Open, Save, Undo, Redo, Add Node
  and Delete are icons, with the same tooltips and keys; Play and Stop
  have theirs before the word, and Save turns orange while the scene has
  unsaved changes. Each row of the scene tree, and each class in Add
  Node, shows its class's icon in the colour of its kind (orange: draws,
  green: collides, violet: moves, grey: the rest). One set of 110 thin
  line icons on a 20 px grid, original and under the engine's license:
  SVG sources in `crates/ember-editor/assets/icons/`, drawn into a 1× and
  a 2× sheet by `make icons`, so the editor needs no SVG library; a
  high-DPI window gets the 2× sheet.
- **A new scene tree** (v0.4 D7.5). A filter field at the top keeps the
  nodes whose name or class matches, and their parents (Escape clears
  it). Nodes with children fold, and each scene keeps its folds while the
  editor is open. Each row has an eye that hides or shows the node (one
  undo step; a hidden node's name dims) and a lock, shown on hover or
  while set: a locked node is not picked or dragged in the scene view, the
  tree still selects it. Locks are the editor's, kept per scene in its
  settings folder, never in the scene. The class shows on hover, or always
  in a wide dock. The Move strip under the tree is gone: drag a row onto
  another to put it under that node, or between rows to move it there; a
  right click opens a menu (Rename, Duplicate, Delete, Copy, Paste, Add
  Child Node, the moves, Hide, Lock). Once a row was clicked, ⌥↑ and ⌥↓
  (Alt on Windows and Linux) move the node, Tab and ⇧Tab move it into the
  node above and out of its parent, ↑ and ↓ select, ← and → fold, Enter
  renames and Backspace deletes. The Node menu's moves are now "Move Into
  Node Above" and "Move Out of Parent". The editor's "…" now sits on the
  baseline (the font's was a centred CJK one).
- **Pause a node from the tree** (ADR-109). A node that draws nothing (a
  `Tween`, a `Timer`, a player, a plain `Node`) has no eye: a pause toggle
  takes its place, dim until hovered. A click stops the node and what is
  under it, while you edit and in the game, until you switch it back (one
  undo step, saved in the scene); a paused node's toggle is lit and its
  name dims, like a hidden one. Its tooltip says what it stops and why
  there is no eye; the row menu has Pause and Resume.
- **Every dialog closes with a ×** (v0.4). Add Node, New Game and the
  folder browser now have the cross Project and Editor Settings had, at
  the header's right, its × lined up with the content and "Close (Esc)"
  on hover; Esc does the same. A question that must be answered (save the
  changes?) keeps its buttons only. The New Game form's fields now reach
  the card's right edge.
- **Search fields hold their magnifier** (v0.4). Add Node's search, the
  Scene tab's and the Project tab's filters draw the magnifier inside the
  field, centred on the text, instead of a button beside it that sat off
  centre; the Scene tab's filter takes the whole strip. `ember-ui`:
  `TextInput::with_icon`.
- **A new inspector** (v0.4 D7.5). The card shows the class's icon on
  its kind's colour, the name as a field (Enter or leaving it renames,
  Escape puts it back; the Rename button is gone) and "Class · script".
  Values sit in sections that fold (Transform, the class, the material's
  shader, Script, Groups), each class keeping its folds while the editor
  is open. Names read as words ("Floor max angle"; the key and what it
  does in the tooltip), numbers show three decimals at most, `rotation`
  shows degrees. A bool is a checkbox, an enum opens a list, a colour is
  a swatch (it opens a picker with red, green, blue and alpha bars) and a
  hex field (`#CCC2DB`, `#RRGGBBAA` with alpha), a file has a folder
  button. Dragging a number's name (or a vector's X or Y) changes it,
  Shift for fine steps, Cmd or Ctrl for big ones, within a shader's
  range, as one undo step; a reset button on hover puts back the class's
  default. The live inspector uses the same rows, a changed value's field
  has an orange border, and it says in one line what Keep will do.
- **One top bar** (v0.4 D7.6). The menu row and the toolbar are one bar:
  the flame and "Ember", the menus, the file actions, **Play in the
  middle** with its ▾ menu, Pause (F7) and Step (F8) beside it, the
  scene's name and the dock toggles on the right. Stop takes Play's
  place while a game runs, and a "● Playing · 60 fps" chip shows the
  real frames a second.
- **One Play control** (v0.4). Play and its ▾ are one split button in
  the accent (a crease between them, square where they meet), Pause and
  Step icon buttons beside them, all one height inside a rounded track
  the toolbar buttons' height. Play takes the accent instead of its own
  green, so it matches the accent you picked in the dark and the light
  theme; Stop is red, its ▾ too. While a game runs a soft green chip
  says "● Playing · 60 fps" (an amber dot and "Paused" while held, Pause
  lit and showing ▶). Every part's tooltip names its key (F5, ⇧F5, F6,
  F7, F8). `ember-ui`: `Button::with_joined` squares the corners where
  buttons meet.
- **The Play menu** (v0.4 D7.6). Play in the editor (F5), Play in a
  window (⇧F5), Play this scene (F6) and "Default for the Play button…"
  (Editor Settings › General). F5 and the Play button play where
  `general.play_default` in the editor's settings says (`"editor"` unless set to `"window"`); F6
  plays the open scene there; the menu's items say where, and the
  default's carries the check mark.
- **Play in a window** (v0.4 D7.6). The game runs in its own
  `ember-player` window, found where Export finds the players; the scene
  and scripts are saved first. What it prints comes to the Output tab,
  stamped like the rest; Stop ends it, and a non-zero exit code is said.
  Without a player, Output says how to build one.
- **Quiet Play** (v0.4 D7.6). Nothing in the layout moves: the docks stay
  as they were, the Scene tab keeps the scene with a "Running" toggle for
  the running tree, and the scene's inspector stays until a node is
  picked (Pick, or a running row); the live inspector then has "Back to
  scene". No green strips or status bar: a thin green frame around the
  game says it runs.
- **Edit while playing** (v0.4 D7.6). The Scene tab no longer stops the
  game: the game holds (`general.pause_on_scene_tab`, on unless set to
  `false`) and the scene is edited as when stopped, with undo; nothing
  done there reaches the running game. The Game tab goes back to it, and
  Run › Restart (Cmd+R) plays again from the scene as it is now.
- **An animated flame** (v0.4 D7.6) in place of the ◆: drawn from shapes
  in the theme's `flame_outer`, `flame_mid`, `flame_core` and
  `flame_glow`. Still in the top bar while editing, flickering while a
  game plays, fully alive on the start screen (sway, breathing core,
  sparks). `appearance.reduce_motion: true` in the editor's settings
  stops every animation.
- **SemiBold and Mono faces** (v0.4 D7.6): subsets of Noto Sans SemiBold
  and Noto Sans Mono (OFL) beside the editor's font, for the brand, titles
  and main buttons, and for numbers. The editor's faces gained − ▾ and ⌥.
- **Sharp on a Retina screen** (v0.4 D7.6): the editor's window is
  high-DPI; games keep their own setting.
- **One dialog for every setting** (v0.4 D7.7). Project Settings and the
  new Editor Settings share one dialog: pages on the left with a search
  that filters pages and rows, a title and a hint at the top, a footer
  that counts what is not saved yet. Esc cancels (asking first when
  something changed), Cmd+S or Return saves, and the keyboard stays in
  the dialog.
- **Project Settings, rebuilt** (v0.4 D7.7). Every setting says what it
  does under its name; switches for Resizable, Open fullscreen and Sharp
  pixels; the shape of the window as 16:9 and the canvas's scale as ×3
  beside the sizes; four pictures for what a window of another shape
  shows. The Input map lists each action's keys and buttons as keycaps
  (× unbinds one), Add listens in place for a key or a pad button, and
  each action can be renamed or deleted. Export and Physics layers show
  as coming later.
- **Editor Settings** (v0.4 D7.7, Cmd+, or Edit › Settings…), saved for
  you, never in a game: what Play does by default (in the editor or in a
  window), whether the game pauses on the Scene tab, Ember Dark or the
  new Ember Light or your own `theme.json`, an accent of six, Reduce
  motion, whether the docks remember their sizes, Reset, and the dock
  shortcuts. Colours change at once. Open file makes `theme.json` from
  the colours you see (`{ "extends": "ember-dark", "colors": { … } }`),
  Import… takes a pasted one, Copy gives yours; a changed file is drawn
  with within a second, and a bad colour is named in the Output tab.
- Editor Settings › General and › Appearance end with **Put back the
  defaults**: that page's settings go back to how they came (Ember Dark,
  its accent, all the motion; Play in the editor, pause on the Scene tab),
  nothing else, and Cancel undoes it like any change.
- **One question before changes are lost** (v0.4 D7.7). Quitting,
  opening another scene, closing or switching games, or leaving Project
  Settings with changes asks "Save the changes to main.escene?" with
  what happens otherwise: Save (Return), Cancel (Esc) or Don't save
  (Cmd+Backspace). Esc no longer quits without saving.
- **The start screen's New Game and folder browser** use the same
  dialog look (v0.4 D7.7).
- **A new Project tab** (v0.4 D7). The left dock's files read like a
  file explorer: folders fold with chevrons, each file has an icon in its
  kind's colour (the theme's new `file_*` colours, Ember Dark and Light),
  its name with the extension dimmed, and, where it helps, an image's
  size or a sound's length at the end. The open scene is bold with
  "● open". A filter field keeps the files whose name holds the text and
  their folders, the match lit (Escape clears it). Four icons beside it
  make a scene, a script or a folder, or import a file or folder, in the
  selected folder (or the selected file's): the name, or the path to
  import, is typed in place in a new row, Enter makes it, Escape cancels.
  A right click opens a row's menu with only what that kind can do and
  its keys: Open, Place in scene, Play this scene, Play, an image's
  filter, a sound's loop, Convert to OGG, Project Settings, Rename… (in
  place), Duplicate, Copy path, Reveal in Finder (Explorer, Show in
  folder) and Move to Trash, which asks first; a folder's menu makes
  things in it. Once the list was clicked, ↑ ↓ select, ← → fold, Enter
  opens, F2 renames, Cmd+D (Ctrl+D) duplicates and Backspace moves to the
  Trash. A double click opens a scene or a script. The selection shows in
  a card under the list: an image's preview with its size, filter and
  path; a sound's player (play and stop, loop, a volume slider in 10 %
  steps); a scene's node count; the main action or two and ⋯ for the
  menu. The 16 buttons and the prompt under the list are gone; an image
  or a sound can now be placed with a click in the scene view, like a
  scene.
- **Add Node is a search dialog** (v0.4 D7.8). The toolbar's ⊕, Node >
  Add Node…, Cmd+A (Ctrl+A on Windows and Linux; a text field keeps it
  for select all) and a scene row's Add Child Node… open it over the
  editor. Typing finds a node by its name, letters in order (`kb` finds
  `KinematicBody2D`), or by words of what it does ("counts down" finds
  `Timer`); the best match comes first, its letters lit. With nothing
  typed it lists the nodes by group under Recent, the ones added this
  session. Each row shows the node's icon in its kind's colour and a line
  on what it does; a panel beside tells more, what it is based on, the
  signals it emits and where it will go ("Adds under Player"). ↑ ↓ move,
  Return or a double click adds (one undo step), Esc or a click beside
  closes.

#### Export and the web

- **Export guides**: [`docs/guides/export-desktop.md`](docs/guides/export-desktop.md)
  and [`docs/guides/export-web.md`](docs/guides/export-web.md) take a
  newcomer from the engine's source to a zip on itch.io: what to install,
  each step, what comes out, testing, saves, Gatekeeper and signing on
  macOS, Windows and Linux, the browsers, and what to do when something
  goes wrong. They also say where the game's name, version, icon and
  window come from (`game.eproject`, Project Settings) and what each
  does on the desktop and in a browser, and how to upload a desktop zip
  to itch.io.
- **`make export-players`** builds the release editor with both players
  beside it, which File > Export copies; the export's error messages
  name it.
- **Export from the command line** (ADR-077). `ember-editor export <game>
  --desktop` (or `--web`) does what File > Export does, with no window, so
  a CI machine can build a game's Windows and Linux exports. `-o folder`
  names the folder made; an earlier export there is replaced, and a folder
  with other files, or one the next export would ship, is refused. It
  prints the folder, its files and their size, and exits with 0, 1 when
  the export failed (a missing player says how to build it) or 2 for a bad
  command. The desktop export is for the system the command runs on. Both
  export guides have a "From the command line (CI)" section with a GitHub
  Actions example.
- **What export leaves out.** `export: (leave_out: ["vault", "scripts/dev"])`
  in `game.eproject` keeps files and folders beside the game (its notes, a
  dev menu) that Export, desktop and web, never copies. What the game needs
  to start cannot be left out.
- **`ember_platform.js`**, a new web plugin (fullscreen, the clipboard,
  files, gamepads). `build-web.sh` copies it and adds its `<script>` line
  to a page that lacks it, so v0.3 pages keep working; a page that is not
  built by `build-web.sh` needs the line after `ember_storage.js`.
- **`make web-check`** builds the player for the web with two games and
  plays them in headless Chromium, Firefox and WebKit (Playwright, through
  Node.js): the page loads with a clean console, frames run and draw, keys
  reach the game, a save survives a reload, the profiler, gamepads, a
  paste, fullscreen and the clipboard. Screenshots go to
  `target/web-check/`. See the README.
- **`ember-player`'s `headless` example** plays a project with no window, for
  a test robot. With `EMBER_EDITOR_PLAY` set, the editor plays the scene it
  opens.

#### For Rust code

- **Blended triangles** (v0.4 D7.6): `RenderingServer::draw_triangles`
  draws a list of `ColorVertex` triangles with a colour per corner,
  blended across each triangle by the macroquad renderer (the default
  fills each with its corners' average, `average_color`). Nothing draws
  with it unless asked.
- **Font roles** (v0.4 D7.6): `ember_ui::FontRole` (`Body`, `Strong`,
  `Mono`) on `Label` and `Button` (`with_font`), with `Theme::font_strong`
  and `font_mono`; unset, every role draws in the default font.
- **Another first scene** (v0.4 D7.6): `ProjectRun::first_scene` runs a
  project from another of its scenes; `ember-player <folder> --scene
  <path>` does the same from the command line.
- **Dialog widgets** (v0.4 D7.7): `Switch` (`Toggled`), `Segmented`
  (`SegmentPicked`), `Keycap` (closable: `KeycapClosed`), `Panel::scrim`
  and `ControlBase::traps_focus` (Tab and clicks keep the focus inside
  the last trap that shows), with theme colours (`knob`, `switch_off`,
  `keycap_bg`, `keycap_border`). Registered for Rust code; the classes a
  game's scenes see, and the default look, are unchanged.
- **Boxes that close up** (v0.4 D7.7): `VBox`/`HBox::collapsing_hidden`
  leaves hidden children out of the layout. Off by default.
- **The comma key** (v0.4 D7.7): `Key::Comma`.
- **Text field border colour** (v0.4 D7.5): `TextInput::border_color`
  (`with_border_color`), drawn while the field is not focused.
- **Button text colour and held keys** (v0.4 D7.5): `Button::text_color`
  (`with_text_color`) draws the label in a colour of its own, as a
  dimmed tree row; `UiRoot::hold_keys` keeps keys the app handled from the
  controls for one frame (a tree's Tab moves a node, not the focus).
- **The mouse pointer's shape** (v0.4 D7.5b): `NodeContext::set_cursor`
  asks the window for a `CursorIcon` (the arrow, a hand, a text beam, a
  cross, move, not allowed, four resize arrows, busy, help) through the
  new `PlatformRequest::Cursor`. The macroquad runner sends it to the
  window only when it changes, natively and in the browser. Nothing asks
  for one unless a node does, so games keep the system's arrow; the
  editor's Play drops a game's request.
- **Icons in the UI** (v0.4 D7.2): `ember_ui::Icon` draws one cell of a
  texture (an icon sheet), tinted, at a size; `Button::with_icon` puts one
  before the text, and `icon_only` in its place, the text kept as the
  button's name. ember-ui takes a texture and a cell (`IconImage`), so a
  game brings its own sheet.
- **`RenderingServer::pixel_density`**: screen pixels per window unit (2
  on a high-DPI window, else 1), for art drawn finer than the window's
  units.
- **Splitters, drags, double clicks and the mouse pointer in the UI**
  (v0.4 D7.3): `ember_ui::Splitter` (a 1 px line with a 6 px grab area and
  a grip, min and max, double click for its default size, `SplitterMoved`);
  `Control::on_mouse_drag`, `on_double_click` and `cursor` (a
  `CursorIcon`), which `UiRoot` asks the window for with
  `NodeContext::set_cursor` only when it changes, so a UI with no
  splitter never touches the pointer; `UiRoot::set_drives_cursor(false)`
  and `UiRoot::cursor` leave the choice to an app (the editor mixes it
  with the scene view's). `Label::with_ellipsis` cuts long text with "…"; a button's
  `hint_badge` draws its hint as a count pill. `Key::LeftAlt` and
  `RightAlt` are read.
- **Rounded and soft rects** (v0.4 D7): `RenderingServer::draw_rect_rounded`,
  `draw_rect_rounded_outline` and `draw_rect_soft` (a rounded rect whose
  edge fades out: a shadow in one draw, no blur). A radius of 0 is the
  plain rect. On macroquad the corners are smooth without multisampling;
  `ember_servers::rounded` builds the triangles for other backends.
- **Rounded themes** (v0.4 D7): `Theme` has `corner_radius`, `tab_radius`,
  `tooltip_radius` and `popup_radius` (all 0 in `Theme::dark` and
  `Theme::light`, which look as before), `field_border`, `selection_text`,
  `tab_selected_bg` and `tab_selected_text`, `shadow`, and
  `accent_text_alt` (a tinted accent button takes whichever label reads
  better, `Theme::accent_text_on`). Controls use them; `Panel::floating()`
  is a popup with the theme's radius and shadow; `ember_ui::draw_shadow`,
  `ember_ui::contrast` and `UiDrawContext::draw_background_rounded`,
  `draw_border_rounded` and `draw_shadow` are there for your own controls.
- **Tooltips for any control** (ADR-108): `with_tooltip(text)` (or
  `ControlBase::tooltip`) shows the text near the pointer once it rests on
  the control; `UiRoot::tooltip` says what is shown. See
  `ember_ui::tooltip`.
- **`NodeName::property_doc`** (ADR-108): what a property does.
  `#[derive(Node)]` takes the first paragraph of an `#[export]` field's
  `///` comment; `ember_scene::common_property_doc` covers keys many nodes
  share. Also `ShaderParam::range` and `tooltip`, `ScriptInfo::docs` and
  `ember_script::export_docs`.
- **`ctx.wire` and `ctx.relay`** (ADR-107): a root wires its children to
  each other in `ready`. `ctx.wire(Paddle::obey)` calls `obey` on the
  root's `Paddle` child with every `Orders` emitted in the tree;
  `ctx.relay(Hud::point_scored)` does the same and emits the method's
  answer, when it gives one. Both return the child, or `None` with a
  warning when there is no child of that type. Pong and Breakout had
  their own copies of these.
- **`EditorConfig::from_args_or(classes, scene)`**: a game's `edit`
  example opens its own scene unless the command line names another;
  `--print` and the commands (`check`, `run`, `render`…) work as with
  `from_args`. `EditorConfig::parse_or` is the same over given arguments.
- `ctx.set_fullscreen`, `ctx.copy_text`, `ctx.save_file`, `ctx.pick_file`,
  and `Input::fullscreen`, `Input::pasted`, `Input::files`,
  `Input::exported` (ADR-093).
- **`Input::ctrl_chars`**: Ctrl+letter as the keyboard layout made it
  (Ctrl+A is `\u{1}` on AZERTY too). The shell sends them.
- `Key::Backquote`, the key under Escape that opens the dev console.
- `RenderingServer::create_shader`, `draw_sprite_material`, `begin_layer`,
  `end_layer`, `draw_screen_material` (ADR-097), **`draw_count`** (the draw
  requests made so far) and **`read_back`** (what was drawn so far in a
  rect, at the screen's own pixels), each with a plain default for other
  renderers; the macroquad renderer and `MockRenderer` implement them.
- `MacroquadRenderer::offscreen`, `read_pixels`, `run_hidden` and
  `LuaHost::with_random_seed` (ADR-100).
- **`ScriptHost::set_export`**: change an exported value of a running
  script. `LuaHost` takes it as the export's kind.
- `EditorApp::live_rows`, `live_node`, `set_live`, `keep` and
  `ember_editor::live`: the live inspector as data (ADR-102).
- `EditorApp::pick_live_at`, `set_picking` and `preview::pick_live`,
  `live_box`: pick and outline a running node (ADR-106).
- **`ScriptHost::console_complete`**, `NodeTree::complete_console`,
  `ember_scene::Completion`, `EditorApp::complete_console` and
  `ember_script::console::needs_more`: the console's Tab and its open
  chunks (ADR-106).
- `EditorApp::profiler_history`, `pause_profiler`, `pick_profiler_frame`
  and `profiler_view::FrameHistory`: the profiler's graph as data
  (ADR-106).
- **`ember_core::perf`**: a clock that works on the web too (`Instant`
  natively, the page's clock on the web).
- **`ember_core::log`** (ADR-104): the lines a game prints, warns about or
  fails with (`log_info!`, `log_warn!`, `log_error!`): stdout and stderr
  natively, the browser's console on the web.
- **A dropdown** (v0.4 D7): `ember_ui::OptionButton` shows the current
  choice with a chevron and opens a list of its `options` under it (above
  it near the bottom of the window), with keys, letters and scrolling.
  Picking another choice sends `OptionPicked`; scripts hear
  `option_picked` with the index and the name. A game's UI scenes can
  use it: it is a UI class with `options`, `selected` and `disabled`.
  `UiRoot::open_option_list` opens one from code (a gamepad button).
- **A shared popup list** (v0.4 D7): `ember_ui::PopupList` with
  `PopupItem` (hint, icon, check, colour, separator, disabled item) and
  `PopupOpen` (under a button, above its end, or at a point), for menus
  an app drives itself. Theme colours `popup_bg`, `popup_border`,
  `separator` and a list `row_height`.
- Inspector: a **Node** section on every node sets how it pauses: "As its
  parent", "Pauses with the game", "Always runs" or "Off", with a tooltip
  for each. One undo step; the scene tree's pause toggle and the list
  stay in step, and the reset button puts back "As its parent".

### Changed

- UI shadows come in two layers, a faint wide haze and a thin contact
  line along the edge, instead of one strong band: floating bars, menus,
  dialogs and tooltips look lighter. The editor's light theme shadow is
  softer still.

- Editor: the left dock's Add Node tab is gone (the dock keeps Scene and
  Project); the Add Node dialog takes its place. A saved layout that had
  it in front opens on Scene. The A key alone no longer opens it:
  Cmd+A (Ctrl+A) does.
- UI controls: a switch's knob slides across in 0.14 s, eased, while
  its track fades to the accent (lighter under the pointer, the knob
  stretched while pressed); a segmented control's pill slides to the
  picked segment. Both jump instead with the new `Theme::reduce_motion`,
  which the editor sets from Editor Settings › Reduce motion. Controls
  get `Control::animate`, called once a frame while they show.
- UI focus: keyboard focus (Tab, the arrows, a gamepad) rings buttons,
  switches and segmented controls with a soft ring just outside them,
  even where `Theme::button_focus_ring` is off; a click puts the rings
  away (`ControlBase::focus_visible`). A focused text field takes the
  focus colour's border and the same ring. New theme tokens:
  `focus_ring`, `field_border_hover`, `text_placeholder`,
  `text_selection`, `caret`, `accent_fg`.
- Text fields: the pointer places the caret, a drag selects and a
  double click selects a word; Shift with the arrows, Home or End
  selects, Alt jumps words, Cmd or Ctrl+A selects all; typing or a paste
  replaces the selection; Cmd or Ctrl+C copies it and +X cuts it. Focus
  from the keyboard (or `request_focus`) selects the whole text. The
  caret blinks in the accent (still with Reduce motion), the border
  lightens under the pointer, the text shows from its start when not
  focused, and a field can be disabled (`TextInput::set_disabled`).
- Dropdowns: `Button::dropdown` draws a field with a chevron (pointing up
  while open). The inspector's lists open under their field (above it
  near the window's bottom), at least as wide, laid out on their first
  frame; the current name has a check, the row under the pointer or
  moved to with ↑ ↓ Home End is lit, Enter or Space picks, a letter
  jumps, Escape or Tab closes; past ten names they scroll
  (`ScrollContainer::reveal`). A checkbox draws its check
  (`Button::checked`).
- UI buttons fade their hover colour in and out instead of snapping
  (`Button::glow`; at once with Reduce motion). Labels can take a step
  of a type scale from the theme, `Label::with_role(TextRole::…)`
  (Title, Heading, Body, Secondary, Caption, Section), with new theme
  colours `text_strong` and `text_secondary`; a label's own size or
  colour still wins.
- `cargo run -p ember-editor --example controls_gallery` draws every
  basic control in each state, in the editor's theme.
- Editor: folding a node in the Scene tab shows and hides its rows in
  place, sliding them open or shut in 0.14 s, instead of building every
  row again. `Panel` gains `clip`: its own size only, its children cut
  at its edges.
- Scrolling: a trackpad scrolls point for point and a wheel notch 40
  points on every platform (`ember_input::wheel_points`); every wheel
  event of a frame counts, not only the last. The scrollbar's thumb can
  be dragged, a press on its track brings it there, and it widens under
  the pointer.
- Sideways scrolling: `ScrollContainer::horizontal` lets a child wider
  than the container keep its width, scrolled by a trackpad's sideways
  swipe, Shift with the wheel, or a bar at the bottom whose thumb drags
  like the vertical one. Controls get both axes and the modifiers in
  `Control::on_mouse_wheel_2d` (by default the vertical part goes to
  `on_mouse_wheel`, as before).
- Editor bottom dock: its head keeps the tabs at the left (cut with a
  fade when the dock is narrow, never pushing what follows out), each
  tab's own actions at the right as icon buttons with tooltips, and the
  close button last, always inside the dock. Nothing a tab holds draws
  outside the dock any more: a short dock scrolls instead of spilling
  under the status bar.
- Editor Profiler: stat chips (frame time, fps, draw calls, nodes, the
  peak of the last five seconds, amber when over a 60 fps frame), a
  rounded frame graph under a soft dashed 16.7 ms line, the parts as a
  table (dot, name, ms, share bar) beside a table of the slowest scripts
  (ms, calls). Before a Play it shows one quiet line saying how to fill
  it. Pause / Resume is an icon button in the head. The page scrolls
  both ways when the dock is small.
- Editor Output: the lines stay from one Play to the next; each Play
  starts with a muted divider (`▶ Playing main.escene · 14:39`,
  `OutputLine::Divider`). The head's Clear on play switch
  (`general.clear_output_on_play` in the editor settings, off by
  default) wipes them at each Play instead; the trash button clears
  them now. Long lines scroll sideways, and an empty Output says what
  will come there.
- `EMBER_EDITOR_BOTTOM=output|console|shell|profiler` opens the bottom
  dock on that tab at start (a dev aid for pictures).
- Editor dialogs: Project Settings and Editor Settings grow with the
  window (32 points from its edges, up to 1080 × 780) and keep the same
  page margins whether the page scrolls or not
  (`ScrollContainer::overlay_bar`: the bar floats over the content's
  right edge). A setting's description wraps to all the room its
  control leaves; controls sit at the right at their own width, fields
  at 320 points, less on a narrow dialog. Editor Settings › General has
  the sliders icon.
- Start screen popups: New Game picks its template, resolution and
  filter in segmented tracks, says what it makes under its title, and
  ends on a footer with the game's folder beside Cancel and Create. The
  folder browser's list grows with the window (260 to 520 points). Both
  sit in the middle of the window by their real height.

- **The editor draws 30 frames a second at rest**, half a second after the
  last thing moved, instead of every frame the display shows (60 or 120).
  The pointer, a key, the wheel, a dropped file, a bridge call or a new
  output line brings full speed back for the next frame; a game playing in
  the editor keeps it. A new `PlatformRequest::FrameCap` (and
  `NodeContext::set_frame_cap`) asks for it; the web ignores it, and a game
  playing in the editor cannot change the editor's.
- **The flame glows from its heart**: each layer is deeper at its tip and
  hotter at its base, the core almost white, in a warm halo that fades
  smoothly. In the top bar it breathes while you edit (a slow sway, now and
  then a golden spark) and flickers while a game plays; it stays still with
  `appearance.reduce_motion`.
- **Bodies, areas, collision shapes and paths have `visible`**
  (`CollisionShape2D`, `Area2D`, `StaticBody2D`, `KinematicBody2D`,
  `Path2D`, `PathFollow2D`), so the Scene tab's eye hides them and what is
  under them. They still move and collide. The editor's collision outlines
  and empty-sprite frames hide with a hidden node above them too.
- **Escape no longer stops Play in the editor** (v0.4 D7.6), and the
  Scene tab no longer stops it: F5, ⇧F5, F6 and the Stop button do. With
  Pick on, Escape turns it off.
- **A press is never lost between two fixed steps**, or seen twice
  (ADR-088): `physics_process` reads the input collected since its last
  step.
- **Large tile maps draw only what is on the screen.**
- **The editor saves a node it added with only what differs from its
  class** (ADR-092), as it already did for nodes opened from the file. Such
  nodes no longer write every default, so scenes stay small, and they follow
  a default that changes later.
- Editor spacing: one scale on a 4 px grid (2, 4, 8, 12, 16, 24, 32) and
  names for what each gap is for (panel padding, section gap, row gap,
  label gap, inline gap, dialog padding), with the control and row
  heights, in the editor's style module. The inspector and the live
  inspector use it.
- Editor spacing reaches the rest of the window: the top bar and its
  Play group, the menus, the left dock, the bottom dock's panels, the
  scene view's floating bars, the status bar and the script, sprite and
  tile panels. The left dock, the Inspector and the bottom dock keep
  their content 12 px in, their tab strips' first chip 4 px in, and the
  left dock's filter starts on the Inspector's name field's line.
- Editor dialogs use the spacing scale and the theme's type scale: Project
  and Editor Settings, Add Node, the alerts, the start screen, New Game and
  Open Game. Their content sits 24 px in; titles, headings, descriptions and
  captions take the theme's sizes and colours (descriptions in the secondary
  text colour), so a theme change reaches them too.
- Editor Settings › General has Clear the Output on play, the same
  setting as the Output's head switch (`general.clear_output_on_play`);
  each follows the other. Reduce motion's description now says the
  controls change at once too (switches, menus, folds, hover fades).
- Inspector: rows sit on one grid, a label column then a value column
  that single and paired values share, so Rotation and Z line up with
  Position's X and Y. A vector's coloured X and Y tags are inside its
  fields (drag one to scrub that part), the degrees sign is inside the
  field's right edge, labels that scrub show the left–right pointer and
  the Visible checkbox sits at the fields' edge. The reset button shows
  its arrow on every row that differs from its default, says what it puts
  back ("Back to default: 16") and keeps its column, so nothing moves.
- Inspector: folding a section hides its rows in place and slides them
  shut or open, like the scene tree, instead of building the inspector
  again (it no longer flickers). Sections have a line between them.
- Inspector: the node card has a square kind tile, the name field, and
  under it the class and a script chip: a click opens the script, or
  attaches one when there is none.
- UI controls: a text field can show a coloured tag before its text
  (`TextInput::with_prefix`) and a dimmed unit after it
  (`TextInput::with_suffix`); any control can ask for another pointer
  than its own (`ControlExt::with_cursor`, `ControlBase::cursor`).
- Inspector: the lists of choices (a button's style, a label's align…) use the
  shared `OptionButton`; they look and work as before. A long choice is
  cut with "…" instead of pushing the row wider (`Button::ellipsis`).
- Editor: the Play menu, the scene tree's row menu and the Project tab's
  file menu use the shared popup list, so every menu and list looks the
  same. The row under the pointer lights, a menu never scrolls, and a
  second click on the file card's ⋯ closes its menu.

### Fixed

- **The sprite sheet editor fits beside both docks.** The sheet sits above
  the clip and its preview, and nothing is drawn past the panel's edge.
- **Coloured code keeps its spacing.** The script view drew each coloured
  span where single-letter widths put it, so gaps opened after a bracket
  and before a string; words are now placed as the font draws them.

- Editor: while playing, a click on the game view gives the game the
  keys back, as Escape does. After a line in the Console (or a value in
  the live inspector), the arrow keys kept going to the console.
- Demos: captions no longer flicker. A caption fully shown lost a fade
  step every other frame and came back, so it pulsed as long as it was
  up. A caption also moved to the other side of the screen whenever the
  pointer came near it and back again (about 25 times in the tour); it
  now moves only when the pointer's target is under it.
- Editor: the colour picker opened from the inspector stays inside the
  window; its hex field made it wider than its placement counted, so its
  bars ran off the right edge.
- Editor: a new Empty game's camera looks at the middle of its canvas.
  It sat at (0, 0), so the game showed the corner of what the scene view
  frames, and nodes placed in the frame landed half off screen.
- Demos: a target matches a line drawn in coloured pieces with its
  spaces (`"function ready(self)"` in the script view, not
  `"functionready(self)"`).
- Editor: a dialog or popup no longer lets the pointer through to the
  panels under it. The Scene tree, the Project tab's files, the
  inspector's rows, the Shell and the Profiler's graph used to light and
  take clicks under an open dialog. `UiRoot::reaches` tells whether the
  pointer reaches a control, for code that reads the raw mouse.
- Editor: an export's status line is short and shows no home path: a
  failure gives its first sentence there and the whole message in
  Output, and a finished export names its folder inside the game.
- Editor: the Profiler tab now profiles a game played in its own window.
  The editor asks the player on its stdin while the tab is open
  (`ember-profile on` / `off`), and the player sends each frame's
  `FrameProfile` back as one line on stdout, kept out of Output. Only a
  dev run started by the editor (`EMBER_PROFILE_PIPE`) listens; exported
  games are unchanged.

- Editor: a shell tab's × is a small button, not one as tall as the
  bottom dock's head. With more shells than the head holds, the chips
  scroll sideways under the wheel or a trackpad swipe, fade at a cut
  edge, and a new shell's tab scrolls into view.

- Editor: starting a shell no longer makes the bottom dock's head taller.
  The head is cut to its height, and a shell's tab is a chip like Output
  or Profiler.

- Editor: hovering an accent colour in Editor Settings no longer turns it
  into a grey box. The swatches use the new `swatch` Button style: the
  dot keeps its colour, a faint ring answers the pointer, and a strong
  ring marks the colour in use.

- Editor: picking another file in the Project tab no longer makes its
  card shrink for a frame and grow back (the size line keeps its room
  while the file's details load).
- **Removing a game from the start screen's list no longer throws the screen out of shape.** Its message printed the game's whole path, which widened the left column and pushed the list off to the right; the message now names the game, and any long message is cut with "…".
- **The settings dialogs' title icon sits in the middle of its tile**, not on its left edge.
- **Esc never quits the editor.** It cancels what is going on (a drag, placing, a brush, a menu, a field). Quit is now ⌘Q (Ctrl+Q elsewhere), as File › Quit shows; it asks first when something is not saved.
- **Dropdown menus fill their width**: in File, Edit, View and the other menus, the Play ▾ menu and the zoom menu, rows, shortcuts and separators reach the right edge.
- **The gizmo's tools float in the scene view's corner** as icon buttons (Move W, Rotate E, Scale R), the current one lit, as on the Editing board, instead of a "Move (W)" caption. A tile brush hides them.
- **The editor runs about four times faster while a game plays** (18 to 80 frames a second in a debug build). One UI layout pass now measures each control once, instead of once per level of nesting above it (`Control::measure_uses_available` marks the few controls whose size follows the space given). A hidden page of a box that collapses hidden children no longer makes every frame lay out again.

- **A dropdown no longer shows for a frame at the window's top-left**
  before it moves under its title (v0.4 D7.3). The UI lays out again, in
  the same frame, a control shown or moved after its layout, so every
  popup benefits.
- **`ember-editor check` reads a game's own scene folder.** A folder of the
  game with its own `uid_registry.ron` is one the game's editor opened as
  its scene folder (ADR-060), and the scenes in it name their instances,
  tile sets and scripts from there. The check read those paths from the
  game folder and found each of them missing, though the game ran. It now
  reads them as that editor does (the project's main scene, which the
  player opens, still from the game folder), and a missing instance or
  script also gets a near name (`did you mean …?`), as a missing picture
  did.
- **`ember-editor check` tells a game's Rust classes once.** A class the
  scenes name that nobody registered was reported again on each instance
  of its scene, and the scene holding the instance then failed to open as
  well. It is now reported in its own scene only. When the game folder is
  a Rust crate, one note after the problems names those classes and gives
  the command that checks with the game's own editor, which knows them:
  its package and edit example are read from its `Cargo.toml`
  (`cargo run -p moon-gate --example moon-gate-edit -- check
  games/moon-gate`).
- **A game's edit example runs the editor's commands.** `cargo run -p
  <game> --example <game>-edit -- check <game folder>` opened a scene named
  `check` when the example built its settings with `EditorConfig::parse`.
  `ember_editor::run` now runs a command it is given (`check`, `run`,
  `classes`, `render`, `play`) with the game's classes first, as
  `EditorConfig::from_args_or` already did, so a game whose nodes are made
  in Rust can be checked without changing its example.
- **A web build ships only the game's own files.** `make player-web`
  listed every file of the game folder, so after a desktop export it
  shipped the exported binary (7 MB for the demo), the `tools/` folder
  and what `leave_out` keeps home. Export and `ember-player --index` now
  share one list (`ember_assets::project::shipped_files`).
- **`ember-editor check` leaves the game's `export/` folder alone.** After
  File > Export it read the exported copies of the game's scenes and
  reported each uid twice.
- **A web export opened from a file says to serve it.** Double-clicking
  `index.html` stayed on "Loading…" for ever, since browsers do not
  fetch `file:` URLs; the page now says the game needs a web server.
- **Commands that only read a game write nothing.** Opening a scene with
  `--print`, `ember-editor check` and the `render` and `play` pictures
  wrote a new uid into the game's `uid_registry.ron` for each file seen
  for the first time (a tile set, an instanced scene). They now keep
  those uids in memory; the editor that opens a scene to edit it still
  records them. In Rust: `AssetServer::read_only` and
  `ember_editor::run::open_read_only`.
- **Playing a game writes nothing into its folder.** `ember-player
  <folder>` and an exported game wrote a new uid into the game's
  `uid_registry.ron` for each file seen for the first time (a tile set,
  an instanced scene, a scene a script changes to). An exported game
  could change the folder its players own. `ProjectRun::load` now gives
  a read-only `AssetServer`, so those uids stay in memory.
- **The editor outlines what a node shows.** A node that gives no bounds
  and no `size` (a HUD drawing its text) was outlined as a small square
  at its `position`. The editor now outlines what it drew in the last
  frame, text measured with the real font (`BoundsRecorder`, new in
  `ember-servers`). Outlines and the canvas frame keep the same width on
  screen at any zoom; zoomed out, some of their edges used to vanish.
- **The move gizmo sits on a node with a plain `position`.** A node that
  keeps `position` as an export without `#[transform]` (Pong, Breakout)
  had its gizmo at its parent's origin, and a drag set the position from
  there. The gizmo now sits at its `position`, and a drag moves it by
  the drag.
- **The status bar names a node's class only when its name does not:**
  `Hud · 5 nodes`, not `Hud · Hud · 5 nodes`.
- **A copied scene no longer breaks with a false "instance cycle".** A
  scene file copied outside the editor (Finder, git, `cp`) kept the
  original's `uid`, and placing one inside the other failed as if a scene
  held itself. Now `Document::save_as` gives a copy a new uid,
  `ember-editor check` reports two scenes with one uid and suggests a new
  one, and loading names both files (`SceneError::SharedUid`, new).
- **Web games show their prints and warnings in the browser's console**
  (ADR-104). A script's `print`, a shader that did not compile, a missing
  file and most engine warnings reached no console on the web; only script
  errors did. They now all go to the console, at their level (log, warning,
  error).
- **A clean console when a web game loads** (ADR-104). Every page logged
  `ReferenceError: register_plugin is not defined` (from macroquad's own
  bundle, which `build-web.sh` now patches in its copy), a "No … function
  in gl.js" warning per WASI import and "Plugin ember_wasi_shim … is not
  used".
- **Arrows no longer type on macOS.** macOS gives arrow and function keys
  characters of its own (`U+F700`…); they reached `chars_typed`, so a text
  field could take one. They are keys only now.
- **A click on the Output strip stays there.** It also reached the scene
  view under it, and could select or move a node.
- **Saves on phones.** An iOS game saves in its container's
  `Library/Application Support/Ember` and an Android game in its own files
  folder, where they can be written; before, both aimed at a folder the
  system refuses.
- **Touches on sharp screens.** With `high_dpi`, a finger's position is in
  the same pixels as the mouse and the window, not 2 or 3 times further.
- **A macOS app.** An exported player inside `<Name>.app/Contents/MacOS/`
  also finds its game in `Contents/Resources/game/`, so the app can be
  signed.
- **`h:is_valid()` answers `false` for a node that is gone.** It raised an
  error, the one time it was needed.
- **A running sprite shows the picture it is given.** A script that changed
  `texture` on a `Sprite` or `frames` on an `AnimatedSprite` saw nothing
  happen. It is loaded on the next frame, and `sprite:play(clip)` takes a
  clip of the sheet that is on its way.
- **Texts at the same height share a baseline.** `Label2D`, the UI's
  labels, buttons, text fields and progress bars placed each text by its
  own letters, so "new game" sat higher than "help" on a menu. They now
  use a full line's height (`RenderingServer::measure_line`). Text can
  move by a pixel or two. `measure_text` has not changed.
- **An exported Windows game opens no console window.** The player was a
  console program, so a black window opened beside the game. A release
  `ember-player` is now a window program. Started from a terminal, it
  still prints its lines there; a debug build keeps its own console.

## [0.3.0] — 2026-12-15

### Engine

- **Saves are written whole or not at all.** `Storage` writes beside the
  old file, then puts the new one in its place: a crash or a full disk
  while saving keeps the last good save. Scenes, scripts, sprite sheets
  and tile sets saved by the editor do the same
  (`ember_assets::storage::write_file`).
- **A script's mistake no longer takes the program down.** A table that
  holds itself, given to `storage.set` or returned from a method, is an
  error instead of a stack overflow; a scene that spawns itself in
  `ready`, or scene changes that never end, are script errors instead of
  a panic. `LuaHost::with_time_limit` stops a loop that never ends.
- **The web player shows that it is loading**, and downloads the game's
  files side by side while its wasm compiles: Afterglow opened in 3 s
  instead of 10 on a local server. The page takes the game's name.
- **`storage.set` refuses a table with both a list and names.** It kept
  the list and dropped the names.
- **A dropped `LuaHost` frees its VM.** It leaked, with every script and
  module it had loaded.
- **A script's export hidden by its node is reported.**
  `export = { width = 36 }` on a `Path2D` reads the path's own `width`,
  and nothing said so; nor for one named like a node method (`free`,
  `emit`). It is now a warning in the Output panel and the console, once
  per script and name, that says to rename the export. The property or
  method still wins. (`NodeTree::take_script_warnings`,
  `MainLoop::take_warnings`.)
- **A game with a camera shows right in the editor.** The edit view
  drew a scene with a `Camera2D` through the game's camera, and Play
  centred it on the editor's window instead of the game's 320 × 180:
  both came out shifted. The edit view now shows the scene as it lies;
  Play runs and draws through `ember_servers::Canvas`, which reports the
  game's canvas as the viewport (a `UiRoot` lays out in it too).
- **Tools › Frame Whole Scene (F).** The edit view showed only the
  game's first screen, so a level wider than 320 × 180 could not be
  seen or painted past it. F frames every node (and the screen) in the
  preview; F again goes back. Clicks, the brush and the gizmo follow.
- **Project › Copy.** Copies the selected file to a path you type
  (`name_copy.ext` offered); a scene copy gets a UID of its own. A new
  level can start from an old one.
- **A click picks what is in front of a tile map.** A map covers its
  whole level, so one with a higher `z` took every click; a map is now
  picked only when nothing else is under the pointer.
- **An instance saves the script values you give it.** The editor's save
  wrote back only what the file had said, so a value set on a placed or
  copied instance was lost, and an edit to one already there was undone.
  Duplicate and paste also keep an instance's script values and groups,
  and count on from its name (`Door10` gives `Door11`).
- **`ember-editor <scene.escene>` opens the scene's game.** A scene inside
  a game folder could not load its nested scenes: their paths are named
  from the game folder. It now opens that project on that scene.
- **The tile palette wraps.** Its tiles ran in one row past the
  preview, under the inspector, and a set's later tiles could not be
  reached. They now wrap into rows (scrolling past three); a set of more
  than 12 tiles shows its symbols only.
- **`Image` shows part of a texture, and UI saves keep their z**
  (ADR-087). `Image` has `region_position` / `region_size`, as
  `Sprite` does: one icon of a sheet, measured at the region's size.
  A saved node writes a `z` only where it differs from its class's
  own, so an untouched control (drawn at 100) no longer gains
  `z: 100` when the editor saves it.
- **An instance sets its nested script's exports** (ADR-086). An
  `instance:` entry's keys that its root doesn't have go to the script
  the nested scene gave that root, over the nested scene's own values,
  and resave as written. They were dropped with a warning (Afterglow's
  gold shards were worth 1, not 5).
- **Transform hierarchy** (ADR-064). Positions are local to the nearest
  transformed ancestor; moving a parent moves its children.
  `Transform2D` (`ember_core::math`), the `Node2D` class, and a
  `#[transform]` field attribute for `#[derive(Node)]` that saves
  `position`, `rotation` and `scale`. `NodeTree::global_transform` /
  `global_position` / `parent_transform` derive world positions.
- `RenderingServer::push_transform` / `pop_transform` / `transform`. The
  macroquad backend folds a translation plus a uniform scale into the
  camera (pixel-identical to before) and uses a model matrix for
  rotation and non-uniform scale; `MockRenderer` records the same split.
- `AnimatedSprite` and `TileMap` keep their place in a `transform`
  field (was `position` / `scale`) and gain a `rotation` property.
  Existing scenes load and resave unchanged.
- Example `hello_transform`: a sun, a planet and a moon, each turning.
- **`ember-stdlib` is gone** (ADR-065), with no shim. Its modules moved
  to the layer that owns them: `clock`, `grid`, `config` to
  `ember_core`; `text` and `centered_rect` to `ember_ui`; `storage`,
  `persistence` (and `ember_storage.js`) to `ember_assets`; `tween`,
  `fx`, `music` to `ember_scene`; `collider` to `ember_servers`. The
  facade drops `ember::stdlib`. The old `Transform` (whose `scale` was a
  size) and `Sprite` are now local types in the games that use them.
- **One collision path** (ADR-066). `ember_servers::collider` merges into
  `ember_servers::physics`: one local `Shape` (`Aabb { half_size }`,
  `Circle { radius }`), one narrow phase (`contact`, `overlaps`), the
  swept tests and `Collider` / `collides`. `PhysicsServer::register`,
  `update` and `query_overlaps` take a shape plus its centre, and
  `LinearPhysics` answers with the same tests: two boxes that only touch
  no longer overlap there.
- Seven ported games drop their own centred / shadowed text helpers for
  `ember_ui::text` (same pixels).
- **Every game depends on `ember` only.** The 20 games reach the engine
  through `ember::core`, `scene`, `servers`, `input`, `assets`, `ui` and
  the prelude; `ember-editor` stays as a dev-dependency of Pong and Moon
  Gate. `make layers` now refuses a game that lists another engine
  crate.
- Ember Wars drops its frame thread-local (`src/frame.rs`): the window
  size, pointer, clock and `dt` come from `NodeContext` each frame, and
  the backdrop reads its width from the viewport being drawn.

- **Project files** (ADR-067, first half). `game.eproject` (RON) names
  a game, its window (title, size, virtual resolution, high DPI,
  resizing), its main scene, its action map and its icon; paths are
  relative to the project folder. `ember_assets::project` reads and
  checks it through a `ProjectSource` (`DirSource` on disk,
  `MemorySource` for embedded files). `ember::run_project(path, |classes|
  …)` and `ember::ProjectRun` (with a tree hook, and `embedded` for
  built-in files) open the window and play the main scene with the
  built-in classes (`ember_scene::register_builtin`) plus the game's. `LoadedProject` does the
  same headless, for tests on mocks.
- Moon Gate is the first project: `game.eproject` and
  `scenes/main.escene`, embedded so the released builds and the web
  build read no folder.
- **`ember-player`** (ADR-067, accepted): `ember-player <folder>` plays
  any project with the built-in classes; `--index` lists its files. The
  web player fetches `project.files`, then the files it lists, and names
  a missing one on screen. `scripts/build-player-web.sh <folder>` and
  `make player` / `player-web` / `player-serve`. A demo project in
  `crates/ember-player/demo`.
- `AssetServer::from_source` reads any `ProjectSource` (a project in
  memory on the web); `AssetServer::new` is unchanged.
- `ember_scene::attach_resources`: a `TileMap`'s tile set and an
  `AnimatedSprite`'s frames named by path are loaded after a scene is
  built with an `AssetServer`, including on scene changes (textures come
  with the node library).
- **`ember-script`** (ADR-068, accepted after spike S0): sandboxed Luau
  through `mlua`. `ScriptVm` removes `os`, `io`, `debug`, `require` and
  code loading, makes the libraries and engine globals read-only, and runs
  each script file in its own environment; errors carry `path:line`. On
  the web it builds with the WASI SDK (`web/wasi-env.sh`) and needs
  `web/wasi_shim.js` in the page. The script node comes in S1. A new gate:
  only `ember-script` may depend on `mlua`.
- `run_window_fetching` in the macroquad backend: open the window, fetch
  files, then run. `scripts/build-web.sh` takes `--crate-dir`.
- **The node library** (ADR-069, N1 session 1). `ember_scene` gains
  `Node` (`PlainNode`), `Sprite`, `Shape2D`, `Label2D`, `Camera2D`,
  `Timer` (with a `Timeout` signal), `AudioPlayer` and `MusicPlayer`, all
  `#[derive(Node)]` and registered by `register_builtin`
  (`BUILTIN_CLASSES`), plus the `CanvasItem` trait (`visible`, `z`,
  `modulate`). `TileMap` gains a `modulate` property.
- Nodes load what they name in `ready` through the loop's `AssetServer`
  (`Servers::assets`, `NodeContext::assets`): `Sprite` textures, `Label2D`
  fonts, audio clips, and the textures behind `TileMap` atlases and
  `AnimatedSprite` sheets, so a project draws its art instead of
  fallback colours. Tile sets, sprite frames and `Sprite` take a
  `filter` (`Nearest` for pixel art).
- `Camera2D` gives the tree a world view (`NodeTree::view`): it follows
  a node, glides (`smoothing`), keeps to limits, zooms and shakes;
  `NodeTree::draw` applies it inside the virtual-resolution letterbox
  (`Camera2d::then`), and `pointer_world` reads through it. `UiRoot`
  stays in screen space (`DrawContext::enter_screen_space`).
- `AudioServer::set_volume` (fades), and `NodeTree::own_sound`: a node's
  sounds stop when it leaves the tree.
- The player demo draws textured tiles, an animated spark, two flame
  sprites, a moon shape and a caption, natively and on the web.
- Add Node groups (N1 session 2): `NodeGroup` (`Node`, `Node2D`,
  `CanvasItem`), set per class with `ClassDbNodes::set_node_group`;
  `BUILTIN_GROUPS` files the library. `register_builtin` keeps a class a
  game registered first under the same name.
- `Node::local_bounds`: the area a node draws in its own space
  (`Sprite`, `Shape2D`, `AnimatedSprite`, `TileMap`).
  `NodeTree::request_ready` runs a node's `ready` again at the next
  flush; `Sprite` and `Label2D` then load a changed `texture` / `font`.

- **Physics nodes** (ADR-070, N2 session 1): `CollisionShape2D` (a
  rectangle or circle given to its parent), `Area2D` (emits
  `BodyEntered` / `BodyExited`, `overlapping_bodies()`) and
  `StaticBody2D`, with `collision_layer` / `collision_mask` and the
  `CollisionObject2D` trait, in a new `Physics` Add Node group. The
  tree registers body shapes with the `PhysicsServer` before and after
  each physics pass, so raycasts and queries see them, and drops them
  when they leave. `PhysicsServer::query_contacts` returns each hit's
  contact.
- **Kinematic bodies and tile collision** (ADR-070, N2 session 2):
  `KinematicBody2D` with `move_and_slide` (from the body itself or from
  any node through `NodeContext::move_and_slide`), sub-stepped so fast
  bodies do not tunnel, with `is_on_floor` / `is_on_wall` /
  `is_on_ceiling`, `floor_normal` and `slide_collisions`.
  `TileMap.collision_layer` makes a map solid; `Tile.collides: false`
  lets bodies pass a tile. Each row's cells merge into one run, so
  floors have no seams.
- The player demo's ash ground is solid, with a `Player` body on it and
  the spark in a `Coin` area.
- **Motion and effect nodes** (ADR-069, N3): a `Tween` node that
  animates one property of a node (floats, vectors, colours; any ADR-057
  curve and repeat; `TweenFinished`), `Path2D` with `PathFollow2D`
  (rides its path, loops or stops with `PathEnded`), and `Particles2D`,
  a pooled emitter in world space by default (`ParticlesFinished` for
  one-shots). All are in the Add Node list and save in scene files.
- `ProgressBar` in `ember-ui`: clamped value, fill direction, optional
  percentage, `ValueChanged`.
- The inspector edits point lists (`x, y; x, y`) and unset values.
- The player demo's flames throw embers, its moon glows, and a firefly
  drifts by it.
- **Scripts on nodes** (ADR-068, S1 session 1): any node can carry a
  Luau script (`script:` in `.escene`, `NodeTree::set_script`). The
  tree runs its `ready`, `process` and `physics_process` after the
  node's own, through a `ScriptHost` server (`SceneLoop::with_scripts`);
  `ember_script::LuaHost` is the Luau one. In a script, `self` reads and
  writes the node's properties and its own fields, `export = { … }`
  declares fields a scene file sets, and `vec2(x, y)` makes a point. A
  failing script is reported once as `path:line: message` and stops; the
  game goes on.
- **Scripts reach the engine** (S1 session 2): other nodes as handles
  (`self:get_node`, `tree.find`, `tree.group`) that read and write
  properties and script fields, `h:call(method, …)` with its result,
  `move_and_slide` / `is_on_floor` on bodies. Signals by name, both
  ways: `self:connect(node, "timeout", "on_timeout")` for the engine's
  signals (`timeout`, `body_entered`, `clicked`, …), `signals = { … }`
  and `self:emit` for a script's own (`ScriptSignal` for Rust nodes),
  and scene `connections:` to a script method. The `input`, `tree`
  (`spawn`, `change_scene`, `quit`), `audio` and `time` tables, and
  `require` for files under `scripts/`.
- **Saves from Luau** (v0.3 U1, ADR-080): `storage.get(key, default?)`,
  `storage.set(key, value)` (`nil` removes), `storage.remove(key)` and
  `storage.has(key)` keep any value scripts can hold (nested tables,
  vectors and colours included) as RON, on `ember_assets::storage`:
  `localStorage` on the web, a file per key natively, in the user's save
  folder for the game's slug (`Storage::for_game`, `saves_dir`;
  `$EMBER_SAVE_HOME` moves it). `ember-player` and the editor's Play
  give scripts the game's store; any other host keeps saves in memory.
  A bad key or a value that cannot be saved is a script error; a failed
  write returns `false`.
- **Particles draw as one batch** (v0.3 U5, ADR-081):
  `RenderingServer::draw_circles(&[Circle])` draws many filled circles
  in order as if each were a `draw_circle`; `Particles2D` sends each
  emitter's particles as one batch, and `fx::draw_particles` each run of
  dots. On macroquad a circle gets the fewest sides that keep its edge
  within a quarter pixel (6 to 20, so large circles look as before) and
  the batch goes to the GPU in a few large chunks instead of one fan of
  20 sides per particle. The mock records it as one `DrawCircles` call.
- `scripts/build-player-web.sh` works with `wasi-env.sh` sourced: its
  native `--index` step no longer picks up the web's `LUAU_CXXFLAGS`.
- `ember` has a `script` feature (off by default) that runs a project's
  scripts; `ember-player` turns it on, natively and on the web
  (`make setup-wasi` installs the WASI SDK the web build needs).
- The player demo's flame walks and jumps (arrows and Space), and its
  coin counts pickups, both scripted.
- **Autotile** (v0.3 F2, ADR-079). A `TileSet` can carry the
  4-neighbour rule its terrain uses (`TileSet::autotile`, the
  `.etileset` field `autotile: Some((edges: "…", variants: […]))`):
  `edges[mask]` is the tile of a cell whose neighbours up (1), right
  (2), down (4) and left (8) are terrain, and variants swap a share (per
  mille) of a tile's cells for a decor tile, chosen by a hash of the
  position so it never changes. Checked on load. `TileMap::terrain_mask`,
  `paint_terrain` and `retile`.
- **Draw order follows `z`** (v0.3 U3, ADR-082): the tree draws every
  visible node in order of its `z`, lowest first, whatever its place in
  the tree (equal `z` keeps tree order), each in its own space. `z`
  counts from the parent's (`NodeTree::global_z` is the sum), so a
  layer's pictures stay on their layer. Nodes whose `draw` and
  `draw_after_children` bracket their subtree (UI controls, `UiRoot`:
  `Node::draws_with_children`) stay whole at their `z`.
- **Pause and time scale** (v0.3 U3): `NodeTree::set_paused`,
  `set_time_scale` and a per-node `ProcessMode` (`Inherit`, `Pausable`,
  `Always`, inherited down the tree). While paused only `Always` nodes
  process; bodies and areas stand still.
- **Script API** (v0.3 U3): `self:name(…)` calls the script's own
  function; `h:is_on_wall()`, `h:is_on_ceiling()`; `float(x)` / `int(x)`
  give an export its kind (`export = { phase = float(0) }`);
  `tree.set_paused`, `tree.is_paused`, `tree.set_time_scale`,
  `tree.time_scale`, `self:set_process_mode("always")`.
- `AnimatedSprite.centered` (the frame's centre on the origin, so it
  scales and turns about its middle) and `offset`; off by default.
- **Hot reload while playing** (v0.3 U2, ADR-083): Play looks at the
  files twice a second. A changed script is swapped into the running
  game: nodes keep their fields and run the new functions, a script that
  had failed starts again from `ready`, and one that no longer compiles
  is reported while its old code goes on. A changed `require`d module
  reaches every script. Textures, sounds and other assets reload in
  place; a changed scene file restarts Play, its output kept.
  `NodeTree::reload_scripts`, `ScriptHost::reload_changed`,
  `LuaHost::reload_changed`.
- **The Script tab while playing** (U2): open a script during Play (its
  tab, the Project dock, or an error's **Open** button in Output) and the
  game holds while you type; Ctrl+S saves and reloads it into the game,
  Escape or the Game tab goes back to playing.
- **Output links** (U2): an error naming `scripts/x.luau:12` has an Open
  button that shows that line. Hot reloads are listed too.
- **The Luau API reference** (U2): `crates/ember-script/API.md`, written
  from `ember_script::reference` and the built-in classes; a test fails
  when the VM registers a function without docs or the page is stale
  (`make script-api`).
- **UI in scenes** (v0.3 U4, ADR-084): `UiRoot` and every control
  (`Label`, `Button`, `Panel`, `VBox`, `HBox`, `Stretch`,
  `ScrollContainer`, `Image`, `ProgressBar`, `TextInput`, `TextEdit`)
  load from `.escene` with their properties (`anchors` by preset or
  four numbers, `offset`, `text`, `style`, colours left to the theme
  with `nil`) and are set from Luau like any node (`h.text = …`,
  `self:connect("Hud/Ui/Start", "clicked", "on_start")`).
  `ember_ui::register_classes`; the facade and the editor call it after
  the game's own classes, so a game's `Button` keeps its name. `Image`
  loads its `texture` by path.
- **`CanvasLayer`** (U4): its subtree draws on its own layer (world 0,
  a HUD 1, a background -1) in screen space, so a HUD stays put while
  the camera moves and zooms.
- A signal handler run from inside a node's own frame finds the nodes
  under it by path (it used to get `nil`).
- `LoadedProject::with_storage`: a played project's scripts save to a
  folder given by the caller instead of the player's save folder, so a
  game's tests neither share a save nor touch the player's.
- The editor lays out a scene's UI on the game's canvas, picks and
  outlines controls, and lists them under **UI** in Add Node.
- `API.md` lists the UI classes and the engine signals (`clicked`,
  `text_changed`, …); its check moved to `crates/ember/tests/script_api.rs`.

### Editor

- **An endless loop cannot freeze the editor.** A script callback that
  runs for 5 s in Play is stopped with an error; the check while typing,
  which runs the script's top level, stops after 0.25 s.
- **Renaming a script follows `require("scripts/name")`**, with or without
  the extension, and deleting it counts those uses.
- The buttons under the Project tab's files fit the dock (the last of each
  row was cut off), **Open** works for a tile set, and symbols the
  editor's font lacks (folder arrows, the reset mark) are replaced; a test
  checks every one. Save shows ⌘S on macOS in every view.
  `Button::with_padding`.
- Export stops with a message when an open script cannot be saved, and
  leaves out `tools/`, `target/` and `node_modules/`.
- **Assets settings and WAV → OGG** (v0.3 F3, ADR-085). The Project
  tab has a row for the selected file: an image's **Filter**
  (Nearest / Linear), a sound's **Vol − / Vol +** and **Loop**, kept in
  `import.ron` at the project's root (only what differs from the
  default; it moves and goes with its file). A dropped image becomes a
  `Sprite` with its filter (sharp by default: dropped images used to be
  `Linear`); a sound can now be dropped too, as an `AudioPlayer` at its
  volume or a `MusicPlayer` when it loops; ▶ Play plays at its volume.
- **→ OGG** turns a `.wav`, or every one in a folder, into Ogg Vorbis
  (libvorbis through `vorbis_rs`, quality 0.4, about ten times
  smaller): quoted references in scenes and scripts, the UID and the
  settings move to the `.ogg`, and the WAV goes to the trash. A file
  that can't be read, or an `.ogg` already there, stops it with nothing
  changed. Importing WAVs says so. `ember_editor::ogg::wav_to_ogg`,
  `ProjectFiles::{convert_to_ogg, imports, set_import}`.

- **Start screen and New Game** (v0.3 E1, ADR-071). `ember-editor` with
  no argument opens a start screen: New Game…, Open Game… and up to ten
  recent games, kept in the editor's config folder (`$EMBER_EDITOR_HOME`
  overrides it). Given a game folder or `game.eproject`, it opens that
  game's main scene, with its canvas size and action map. A `.escene`
  still opens as before.
- The New Game form takes a name, a slug, a location (with an in-editor
  folder browser), a template (**Empty** or **Platformer**,
  `crates/ember-editor/templates/`), a resolution and a Pixel / Smooth
  filter. It writes the game into a hidden folder, renames it into
  place, then opens it.
- File menu: New Game… (Cmd/Ctrl+Shift+N), Open Game…
  (Cmd/Ctrl+Shift+O) and Close Game return to the start screen, asking
  first when there are unsaved changes.
- New API: `ember_editor::{project, recent, Launch, launch}`,
  `app::start::StartScreen`, `app::attach_editor`.
- **Project dock** (v0.3 E2, ADR-072). The left dock's Scenes picker
  becomes a **Project** tab: the game folder as a tree, folders first,
  limited to the files Ember reads (`tools/`, `target/`, `export/` and
  dot folders left out). A click selects (size, and an image's preview
  and pixel size); a double click on a scene opens it; ▶ Play sounds.
  The actions bar: Open, Place, ▶ Play, Rename (also moves), Delete,
  Reveal (in Finder, Explorer or the file manager), + Scene, + Script,
  + Folder, Import.
- Rename rewrites every quoted project path to the file or
  folder in the project's text files and moves its `uid_registry.ron`
  entries; Delete moves to the OS trash (`$EMBER_TRASH_DIR` overrides
  it), says how many files still use it, and refuses the open scene.
  Both ask for the scene to be saved first.
- Drag a scene from the Project tab onto the preview: an instance
  there (snapped to the cell over a map). Drag an image: a `Sprite`
  showing it. One undo step each.
- In a game, `instance:` paths resolve from the game folder, as the
  player reads them.
- A scene that says `visible` or `z` as a property saves them there
  (it used to gain a second header field), and a file ending with a
  line break keeps it. Every Afterglow scene opens and saves back
  what it says (`tests/afterglow_files.rs`).
- New API: `ember_editor::files` (`ProjectFiles`, `FileKind`,
  `list_files`, `trash_dir`, `reveal`), `app::ProjectTab`,
  `EditorCommand::File`, `Document::add_node_with`,
  `UidRegistry::{remove, paths}`.
- **Gizmos, snap, multi-select, clipboard** (v0.3 E3, ADR-073). Move
  (W), Rotate (E) and Scale (R) handles on the selection; Shift snaps
  to the grid (16 px), to 15° and to 0.1; G shows the grid; arrows
  nudge by 1 px (Shift: a cell). Handles for a shape's size or radius,
  a path's points and a camera's limits. Shift-click adds to or takes
  from the selection; moves and Delete act on all of it. Ctrl+C / V / D
  copy, paste and duplicate (instances stay instances). Every drag is
  one undo step; Escape cancels one. `Document` gains gestures
  (`gesture_set`, `end_gesture`, `cancel_gesture`), `Command::Batch`,
  `copy` / `paste` / `duplicate` / `remove_nodes`.
- **The inspector edits scripts, groups and signals** (v0.3 E4,
  ADR-074). A Script section (Open, Change…, Detach; Attach… lists the
  project's scripts or makes `scripts/<node>.luau`) with the script's
  `export` values, each typed or toggled and reset with ↺; a Groups
  section; a Signals page: the node's signals (its class's and its
  script's) with their connections, Connect… to a scripted node's
  function, and Disconnect. Overridden instance properties are marked
  `•` with a ↺ to put the scene's value back. Resource paths (texture,
  font, stream, frames, tile set) get a "…" picker. Properties come
  sorted, transform first. `ember_script::LuaHost::describe` reads a
  script's exports, signals and functions without a node.
- A scripted node's export values written in its scene stay in step
  with the inspector when saved (they used to keep the old text).
- **Script tab** (v0.3 E5, ADR-075). A Script tab over the preview
  edits `.luau` files: one tab per open file (`•` while unsaved),
  line numbers, Luau colouring, auto-indent, undo / redo, find
  (Ctrl+F), Ctrl+S, and the file's compile error under the code with
  its line underlined. Reload and "Open outside" (the system's editor);
  a file changed outside is taken in when unchanged here. Opened from
  the Project tab (double click, Open) and the inspector's Open. New
  `ember_ui::TextEdit` widget, and `Control::captures_keys` for
  controls that take Tab and the arrows.
- **Project Settings** (v0.3 E6, ADR-076). File > Project Settings…:
  General (name, version, first scene, window size, canvas, resizable)
  and Input Map (each action's bindings; "+ Key" and "+ Pad" bind the
  next press; Clear, ×, Add action). Save writes `game.eproject` and
  `actions.ron` keeping their comments: changed fields are edited in
  place, actions are written one per line under their comments
  (`ember_editor::settings`).
- **Play runs scripts; F5 / F6; Output; Export** (v0.3 E7, ADR-077).
  Play in the editor runs the game's Luau scripts (with the script
  tab's unsaved text). F5 and the Play button play the main scene, F6
  the open one. An Output panel shows what scripts print and their
  errors, cleared on each run and opened by an error. File > Export
  for Desktop copies `ember-player` (from next to the editor) renamed
  for the game, with the game in `game/`; File > Export for Web copies
  the prebuilt web player and the game with its `project.files`.
  `ember-player` with no argument runs the `game/` folder next to it.
  `LuaHost::with_print` sends `print` where the host's owner wants.
- **Sprite sheet editor** (v0.3 F1, ADR-078). A `.esprites` file
  opens from the Project tab in a Sprites tab over the preview: the
  sheet's texture cut into numbered frames (frame size, columns,
  spacing, margin, pixel-art filter), the clip list, and the selected
  clip's name, fps, loop and frames (typed as `0-5, 8` or clicked on
  the sheet, marked there in play order) with a preview playing it.
  Undo and redo, Ctrl+S, a guard on unsaved changes. Saving keeps the
  file's comments, edits changed fields in place and writes one clip
  per line; an empty clip cannot be saved. The open scene is reopened
  after a save so its sprites show the change.
- **Tile set editor** (v0.3 F2, ADR-079). An `.etileset` opens from the
  Project tab in a Tiles tab over the preview: the atlas texture cut
  into cells (tile size, spacing, margin, pixel-art filter), each
  labelled with the symbol that draws it, and the tile list. A click on
  a cell gives the selected tile that cell; symbol, name and collision
  are edited per tile, and tiles are added and removed. Autotile is a
  switch: click one of the 16 neighbour cases, then a tile (in the list
  or on the atlas) to put it there, and give decor variants as
  `P>Q 12`. An edit that would break the set (a symbol used twice, a
  tile the rule uses removed) is refused with a note. Undo and redo,
  Ctrl+S, a guard on unsaved changes. Saving keeps the file's comments
  and each unchanged tile's line, and reopens the open scene.
- **Terrain brush** (v0.3 F2, ADR-079). When the selected map's tile set
  has an autotile rule, the palette has a Terrain switch: painting then
  lays terrain, and each cell, with its terrain neighbours, takes the
  tile its neighbours call for; erasing (Erase, or right-drag) empties
  the cell and re-picks the cells around it. A drag is one undo step.
  Choosing a tile, Select or Pick goes back to single tiles.
  `Document::paint_terrain`, `Document::autotile`,
  `EditorError::NoAutotile`.
- Collision shapes are outlined in the edit view (grey when disabled)
  and picked by their shape.
- The editor opens with the built-in node library (ADR-069, N1 session
  2), and `EditorConfig::new` adds it to every game's classes. The v0.2
  demo classes (`Player`, `Sprite`) moved into the tests, the demo
  `Sprite` renamed `Block`. `make editor` opens a copy of the player
  demo project.
- The edit view and Play load what nodes name: a scene inside a project
  folder (a `game.eproject` above it) reads textures, fonts, tile sets
  and sprite frames from the project root (`Document::resource_assets`).
  Tile sets and frames attach before `ready`. Added nodes are readied,
  and editing `texture`, `font` or `stream` loads the new file (undo
  too).
- Nodes are picked and outlined by what they draw (`local_bounds`, in
  their own space): a centred `Shape2D` or `Sprite` is picked where it
  is. An empty `Sprite` shows a faint 16×16 frame.
- The Add Node list is grouped (`Node`, `Node2D`, `CanvasItem`, then the
  game's own classes under `Game`) and scrolls.

- Picking, the selection outline, the tile brush and instance placement
  go through global transforms: a child under a moved, scaled or
  rotated parent is picked and outlined where it is drawn, and a placed
  instance gets a `position` in the root's space. `Node2D` can be added.

- The tile palette takes its strip from the preview instead of
  covering the scene: while it shows, the preview ends where the
  palette starts and the camera refits the scene above it
  (`EditorLayout::palette`, `with_palette`, `palette_strip`). Picking,
  the brush and Play read the same rect, so the palette needs no click
  guard of its own. The script and Output panels follow the preview's
  height.

### Games

- The games moved to repositories of their own. **Afterglow**, a
  platformer with no Rust, was made to prove this version: it is in the
  starter kit, with its dev panel (F1) and its bench (B in the hearth).

## [0.2.1] — 2026-12-06

The first version exported as the public starter kit
(`ember-hq/ember-starter-kit`): plan in
`ember-vault/60 Progress/Next Phase Plan — Public Starter Kit.md`.

### Engine

- **Games need only `ember`.** The facade re-exports the engine crates
  by layer (`ember::core`, `scene`, `servers`, `input`, `assets`, `ui`,
  `stdlib`) and has crate docs with a runnable example. `#[derive(Node)]`
  outside the engine crates expands to `::ember::__private::…`, so a
  game's `Cargo.toml` needs no `ember-core` or `ember-scene`.
- **No panics on poisoned locks or broken invariants** in `ember-assets`
  and `ember-scene`: locks recover their data, a cached asset without a
  uid loads again, a hot reload of an unknown key returns `NotFound`,
  generated uids are built without parsing (discrepancy #12).
- `IoError` messages and the `.env` loader's messages are in English.

### Games

- **Moon Gate** depends on `ember` and `serde` only (`ember-editor` stays
  a dev-dependency) and imports everything through `ember::…`.

### Tooling

- Licence `MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`), with
  `license`, `repository`, `description` and `publish = false` on every
  engine crate, Moon Gate and xtask; the editor's Noto Sans subset ships
  with its SIL OFL licence (`crates/ember-editor/assets/OFL.txt`).
- Comments in the engine crates, Moon Gate, xtask and the web build
  script drop round codes, phases and vault paths, and are in English
  (`ember-core`, `ember-stdlib` were partly in French). `cargo doc`
  builds with no warnings.
- **`make export-kit`** exports the public starter kit to
  `target/kit/ember-starter-kit` (or `KIT_OUT=<dir>`): the git-tracked
  files `kit/manifest.txt` lists, then `kit/overlay/` (the kit's README,
  Makefile, `.gitignore`). It drops members that were not exported from
  `Cargo.toml` and prunes `Cargo.lock`, refuses a kit holding a vault
  path, a wikilink, a `.env`, a commit author's email or the local home
  folder, then runs fmt, clippy, the tests, the gates and Moon Gate's web
  build on the exported tree alone. The tool is its own crate,
  `kit/export`, and is not exported.
- Engine tests no longer read other games' files. The editor's scene
  coverage test checks `crates/` and `assets/`, and asks every game with
  scenes for a `tests/editor.rs`; Moon Gate and Pong each check that
  their tests cover all their scenes. The MP3 decoder's real-file test
  reads `EMBER_TEST_MP3` (set by `make` to a Jade Garden track) and is
  skipped without it.
- **The starter kit's public docs** in `kit/overlay/`: README, DESIGN.md,
  CONTRIBUTING, a fresh changelog, Moon Gate's DESIGN.md, and `docs/`
  (getting started, the editor, the scene formats, the web build, the
  decision digest), with a Moon Gate GIF recorded from the web build by
  `kit/media/record-moon-gate.mjs`.

## [0.2.0] — 2026-12-06

Plan: `ember-vault/60 Progress/Next Phase Plan — Engine v0.2 & Game 18.md`.
Tagged with round V4 (ported games on the v0.2 APIs) still open, and
without Moon Gate's itch.io page: both continue after the tag.

### Engine

- **Frame snapshot (V1.1, ADR-050):** `NodeTree::time()` (seconds of
  `process` time, `f64`) and, on `NodeContext`, `time()`, `frame()`,
  `viewport()`, `camera()`, `pointer()` (first touch, else the mouse) and
  `pointer_world()`; `DrawContext::time()`.
- **Typed tree queries and node groups (V1.2, ADR-051):** `NodeTree::get_as` /
  `get_as_mut`, `find_by_class::<T>`, `find_all_by_class::<T>` and
  `children_of::<T>` (also on `NodeContext`); groups with
  `add_to_group`, `remove_from_group`, `is_in_group`, `nodes_in_group`
  (join order), cleaned up on despawn, and saved as an optional
  `groups: [...]` list per `.escene` node entry (`format` stays 1).
  `NodeRecord` gains a `groups` field.
- **Input action map (V1.3, ADR-052):** `ActionMap` (RON `input.ron`
  format: keys, gamepad buttons, mouse buttons, swipes) run by an
  `ActionResolver` into a new `Input::actions` field; `Input::action`,
  `action_pressed`, `action_released`, `action_axis`, `action_vector`,
  `swipe`; `SceneLoop::with_action_map` / `set_action_map`. `Key`,
  `GamepadButton` and `MouseButton` derive serde.
- **`TileSet` and the `TileMap` node (V2.1, ADR-053):** `ember_scene::tiles`
  — tiles named by one character, `.etileset` RON files (atlas texture,
  tile size, spacing, margin; colour-rect fallback), and a `TileMap` node
  saved as one string per row in `.escene`, with cell ↔ world helpers.
- **Runtime scene change (V2.2, ADR-054):** `ctx.change_scene(...)` with a
  `PackedScene`, an `.escene` path or a builder closure
  (`change_scene_with`), applied by `SceneLoop` at the end of `process`:
  old nodes finalize, the new root is readied before it draws.
  `SceneLoop::with_class_db` / `with_assets` supply what it builds with;
  a failed change keeps the scene and is read back with
  `take_scene_error`. New `SceneError::SceneChange` variant.
- **Persistent nodes (V2.5, ADR-059):** `NodeTree::make_persistent(id)` /
  `ctx.make_persistent(id)` keep a floating subtree through every scene
  change (state, `ready` once, groups, signal handlers); it runs and
  draws before the scene, in the order added, and any scene reads it
  with `ctx.persistent::<T>("Progress")` / `persistent_mut`. Removed only
  by `remove` / `despawn` / `clear`. New `SceneError::IsPersistent` and
  `DuplicatePersistent`.
- **`SpriteFrames` and the `AnimatedSprite` node (V2.3, ADR-057):**
  `ember_scene::sprites` — `.esprites` RON files (sheet texture, frame
  size, columns, spacing, margin; named `SpriteClip`s with frame lists,
  `fps`, `loop`, fallback colour), and an `AnimatedSprite` node
  (`play` / `pause` / `stop` / `restart`, `speed_scale`, `flip_h` /
  `flip_v`, `tint`, `scale`) that emits `AnimationFinished` and sets
  `is_finished()` when a one-shot clip ends; colour-rect fallback
  without a texture; saved losslessly in `.escene`.

### Editor

- **Tile brush (V3.1, ADR-055):** with a `TileMap` selected, a palette over
  the preview offers Select / Paint / Erase / Pick and the map's tiles; a
  drag paints one stroke, recorded as one undoable `SetProperty` on `rows`
  (right-drag erases; B / E / I / Escape). `Document::paint_cell`,
  `end_stroke`, `paint`, `pick_cell`, `tile_map(s)`, `is_painting`,
  `resolve_tile_sets` (a map's `.etileset` is read from the scene's folder
  or one above); new `EditorError::NotATileMap` / `UnknownTile`.
- **Play / Stop (V3.2, ADR-056):** F5 or the toolbar's Play button runs
  the scene being edited (unsaved edits included) in a separate tree in
  the preview, muted, with the game's action map
  (`EditorConfig::with_action_map`) and the pointer in canvas units;
  Stop (F5, Escape, the game's `quit`) drops it and leaves the document
  untouched. Editing is off while playing. `PlaySession`, `PlayStep`,
  `Document::classes`, `EditorError::Play`. In `ember-ui`,
  `UiRoot::set_keyboard(bool)` keeps keys from a UI's controls.
- **Editor UI overhaul (V3.2b, ADR-061):**
  - A menu bar (File, Edit, Node, Run, Tools) with dropdowns that show
    shortcuts; a flat toolbar with a green Play / red Stop; Scene / Game
    tabs over the preview; a left dock with Scene / Add Node tabs; an
    Inspector dock with name, class and properties; a status bar with
    the selection summary.
  - A compact theme: 13 px Noto Sans subset, 24 px rows.
  - New `EditorCommand::{Quit, FocusRename, ViewScene, ViewGame}`;
    F2 and A shortcuts.
  - The runner takes `EMBER_SCREENSHOT` for look checks.
  - In `ember-ui`:
    - `ButtonStyle` (Flat, Accent, Tab), with `selected`, `hint`,
      `indent` and `tint`;
    - theme tokens (`font_size_small`, `button_padding`, `accent*`,
      `selection_bg`, `field_bg`, `button_focus_ring`);
    - `.expanding()` children in boxes;
    - `.blocking()` controls that hide the pointer from those below;
    - `Panel::transparent()`.
- **Scene picker and instances (V3.3, ADR-060):** the left dock's
  Scenes tab (toolbar Open, File › Open Scene…, Ctrl+O) lists every
  `.escene` under the game's `scenes/` folder to **Open** (asking first
  with unsaved changes) or **Place** as an instance with a click in the
  preview, snapped to the map cell, undoable (`Command::AddInstance`).
  `Document::open_with(path, classes, AssetServer)` keeps `instance:`
  entries on save with only their overrides; nodes inside an instance
  are locked (greyed, `EditorError::Locked`). `EditorConfig::scene_root`,
  `list_scenes`, `Document::add_instance` / `instance_of` / `is_locked`.
  In `ember-scene`: `NodeOrigin::{instance, owner}`,
  `instantiate_tracked_with`, `instantiate_instance`, resave writes
  instances back as `instance:`, and a `SceneSource` trait
  (`AssetServer`, new in-memory `SceneSet`) that `instantiate_with`
  takes. Moon Gate's levels place their pieces as instances.

### Stdlib

- **Text helpers (V1.4):** `ember_stdlib::text` — `TextStyle` (alignment,
  font, drop shadow, fake bold), `draw`, `measure`, `left_edge`, and the
  `centered`, `right` and `centered_shadowed` shorthands.
- **Tweens and easing (V2.3, ADR-057):** `ember_stdlib::tween` — `Ease`
  (linear, quad / cubic / sine in-out, smoothstep, back, elastic,
  bounce), `Lerp` for `f32` / `Vec2` / `Color`, and `Tween<T>` with
  delay, ease and `Repeat` (`Once`, `Yoyo`, `Loop`, `PingPong`),
  `tick` / `value` / `is_finished` / `retarget`, `Tween::pulse`.
- **Storage (V2.4, ADR-058):** `ember_stdlib::storage::Storage` —
  namespaced key/value saves (`get` / `set` / `remove`, RON `load` /
  `save`): `<dir>/<key>.ron` on native, `localStorage["{ns}:{key}"]` on
  the web through the miniquad plugin `crates/ember-stdlib/web/ember_storage.js`
  (version 2), whose FFI and version export now live only here.

### Tooling

- **Shared web build (V2.4, ADR-058):** `scripts/build-web.sh <crate>
  [--out] [--assets] [--exclude] [--copy] [--no-opt]` replaces the four
  per-game build scripts (accretion, bore-inc, jade-garden, pagoda keep
  a `tools/build-web.sh` wrapper; `make web GAME=x` is unchanged). Every
  web shell loads `ember_storage.js` after `mq_js_bundle.js`.

### Games

- **Moon Gate (G1),** Game 18: new crate `games/moon-gate` with the pure
  rules of a sliding lantern puzzle (slide, lantern, gate, stone, ink pool,
  paper bridge), undo, a BFS solver and 8 draft levels, each tested
  solvable in par. No engine runtime yet.
- **Scaling Law,** Game 19, the v0.2 release game: new crate
  `games/scaling-law`, a narrative incremental where you run an AI lab
  from a perceptron to a planetary mind. 15 model generations, 5 eras,
  a RON story (~33 events, 46 headlines) and 7 endings decided by
  alignment, trust and planet health. Uses stdlib tweens (ADR-057) and
  `Storage` saves (ADR-058); native + web. A headless bot checks the
  pacing: a careful run lasts about 75 min, a reckless one about 48 min.
- **Moon Gate (G2): the game runs on the engine's nodes.** `cargo run -p moon-gate`
  plays 3 levels, `scenes/levels/<chapter>-<nn>.escene`: a `Courtyard` root
  (`title`, `par` exports), the board as a `TileMap` with
  `courtyard.etileset`, and piece nodes (`Spirit`, `Lantern`, `Gate`,
  `Stone`, `Pool`) whose templates are `scenes/pieces/*.escene`. Keys and
  swipes come from `actions.ron`, and `next` changes the scene to the
  following level. `make edit GAME=moon-gate` opens the first level (or
  `GAME_SCENE=…`). The `edit` target falls back to a game's
  `scenes/levels/*.escene`.
- **Moon Gate (G5): web build and touch controls.** `make web GAME=moon-gate`
  builds a 1.5 MB page with nothing to fetch (levels embedded, art and
  sounds made in code, progress in `localStorage`); the shell fills the
  screen in any orientation. A bar along the bottom edge (undo, restart,
  levels, sound; title and sound on the level select) does what the keys
  do, and a tap goes on after a win, so a phone plays the whole game with
  swipes and taps. No Quit entry on the web.
- **Jade Garden:** its local `animation.rs` (`Tween`, `Easing`) is
  replaced by `ember_stdlib::tween` (`Ease::QuadOut`).
- **Web saves (V2.4):** accretion saves through `ember_stdlib::storage`
  (same `accretion:save` key and RON, old browser saves load);
  jade-garden and bore-inc keep their progress across a page reload
  (`<game>:progress`), where it used to live in memory.

### Removed

- `Cooldown::new` and `Cooldown::with_duration`, deprecated in 0.1.0:
  use `Cooldown::running` and `Cooldown::ready` (ADR-011).

## [0.1.0] — 2026-11-27

The first engine release: all 17 games run on the Ember node tree, and
macroquad is only a backend. The tag follows the spec 42 §8 gate
(`make pre-push`).

### Engine

- **Foundations (Phase 0):** `MainLoop`, `FrameStepper` and
  `run_headless` in `ember-core`; `Cooldown::ready()`.
- **Scene core (Phase 1):** `Node`, `NodeId`, `NodeTree`, `NodeContext`
  and the `SceneLoop` adapter in `ember-scene`; `#[derive(Node)]`
  generates `NodeName` (ADR-019, ADR-030).
- **Serialization (Phase 2):** `.escene` files, `PackedScene`,
  `ClassDB`, nested `instance:`, `SceneWriter` from live trees
  (ADR-024…027, ADR-037).
- **Signals (Phase 3):** one tree-level `SignalTable`, dispatched
  through `NodeContext` (ADR-023).
- **Servers (Phase 4):** `RenderingServer`, `AudioServer` and
  `PhysicsServer` traits in `ember-servers`, with `MockRenderer` /
  `MockAudio` for headless tests and `LinearPhysics` (ADR-017, ADR-028);
  the macroquad backends `ember-render-macroquad` and
  `ember-audio-macroquad`; `AssetServer` (ADR-026); clip rects, camera
  offset + zoom, virtual resolution with letterbox, polygons, arcs and
  ellipses, texture filtering (ADR-031, 040, 041, 042, 048); font and
  audio loaders with hot reload, looped clips and MP3 (ADR-038, 043);
  window options (`run_window_with`, ADR-047).
- **UI (Phase 5):** `ember-ui` controls in the scene tree — `Button`,
  `Label`, `Panel`, `Image`, `VBox`, `HBox`, `ScrollContainer`,
  `TextInput`, themes, `UiRoot` routing input and emitting control
  signals (ADR-034…036); typed text, wheel and editing keys in `Input`
  (ADR-032).
- **Editor (Phase 6, Phase 9 in progress):** `ember-editor` opens,
  edits and saves `.escene` files; it is a library a game plugs its
  `ClassDB` into (`make edit GAME=pong`, ADR-039).
- **Architecture checks:** `xtask check-layers` and
  `xtask check-macroquad` (`make layers macroquad`).

### Games (Phase 7)

All 17 games are ported to the node tree and import no macroquad:
accretion, air-hockey, asteroids, bore-inc (abandoned as a game, kept
as a reference), breakout, bullet-hell, ember-wars (the acceptance test,
spec 42), freecell, jade-garden, memory, minesweeper, pagoda, pong,
simon, snake, taiji, zhuo-ji.

### Cleanup (Phase 8)

- `ember-stdlib` no longer depends on macroquad. `config::env_color`
  and `Sprite` use `ember_core::Color`; `layout::centered_rect` returns
  `ember_core::math::Rect`; new `clock::format_time`; `music` keeps its
  playlist logic on any `MusicBackend`; `fx` is the engine-typed juice
  (ADR-046).
- Games use these stdlib versions instead of local twins.
- `xtask/macroquad-allowlist.txt` holds comments only.

### Removed

- `ember-stdlib` modules `audio`, `fonts`, `graphics`, `input`, `juice`,
  `ui` and `music::MacroquadMusic` (macroquad-typed, unused by any
  game).
- The games' `juice.rs` copies.

### Deprecated

- `Cooldown::new` and `Cooldown::with_duration` (use `Cooldown::running`
  and `Cooldown::ready`). No call site is left; they are removed in
  0.2.0.
