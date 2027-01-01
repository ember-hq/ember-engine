# ADR-157: sound

Status: accepted 2026-12-31.

## Context

A game can play a clip, loop music with a fade, and set one master volume.
It cannot turn the music down and keep the effects, put a sound somewhere
in the world, lower the music under a voice, or make a cave echo.

As with the timeline and bones, a person and an AI must be able to do all
of it, on the same files. What a game sounds like is **data**: a person
mixes it in the editor, an AI reads and changes it, and a script only says
what happens while the game runs.

## Decision

### The mix is a file

`sound.emix`, at the project's root, is a text file:

```ron
(
    format: 1,
    groups: {
        "music":   (volume: 0.8),
        "effects": (near: 60.0, reach: 320.0),
        "voice":   (),
        "cave":    (parent: "effects", effects: [
            Echo(seconds: 0.18, feedback: 0.35, mix: 0.3),
            LowPass(hertz: 2400.0),
        ]),
    },
    ducking: [
        (lower: "music", under: "voice", to: 0.35, attack: 0.1, release: 0.6),
    ],
    clips: {
        "sounds/voice/": "voice",
        "music/": "music",
    },
)
```

- **A group** has a `volume` (0 to 1), a `parent` (none: the master),
  `effects` in order, and `near` and `reach` (below).
- `music`, `effects` and `voice` always exist. At most 16 groups.
- **Ducking**: while anything sounds in `under`, `lower` moves to `to`
  times its volume over `attack` seconds, and back over `release`.
- **Clips**: a file or a folder (ending in `/`) and the group it plays in.
  The longest match wins. This is how a sound gets its group without a
  line of code, from a script or a timeline key alike.
- Effects are `Echo`, `LowPass` and `HighPass`, four at most in a group.
  An echo adds to the sound, which stays as loud; its tail goes on after
  the sound has ended.
- Ducking counts only what can be heard: a sound turned all the way down,
  or out of its reach, lowers nothing.
- No file, or a game made before it: every group at 1, no effect, no
  ducking. It sounds as before.

### Which group a sound is in

The first of these that says so:

1. `volume_group` on an `AudioPlayer` or `MusicPlayer`, or `group` in a
   script's `audio.play`.
2. The `clips` list of the mix file.
3. `music` for a `MusicPlayer` and for looped music, `effects` for the
   rest.

What is heard is the sound's volume, times its group's and its parents',
times the player's setting for that group, times distance, ducking and the
master.

### Sound from a place

- A sound has a place when its reach is more than 0: its node's
  `sound_reach`, else its group's `reach`. Full volume within the near
  distance, silent from the reach on, a straight fall between.
- Its place is the node's nearest `Node2D` (an `AudioPlayer` under a
  campfire is at the campfire). A timeline's sound key is at the place of
  the player's root.
- It moves with its node while it plays.
- The **listener** is the middle of what the camera shows. An
  `AudioListener2D` node in the scene takes its place.
- Left and right follow where the sound is across the view, with equal
  power, so a sound does not get quieter as it crosses the middle.
- Music has no place unless its node is given a `sound_reach`.

### Scripts

```lua
audio.play("sounds/splash.wav", 1, 1, { group = "effects", at = vec2(40, 90) })
audio.set_group_volume("music", 0.5)   -- the player's slider
audio.group_volume("music")
sound:set_position(vec2(80, 90))
```

`near` and `reach` can be given in the same table; without them the
group's distances count, and `at` with neither is an error.

`set_group_volume` is the person playing: it multiplies the file's volume
and never rewrites the file. A game keeps it in its saves.

### The editor

- A **Sound** tab in the bottom dock: a strip for each group with its
  volume, effects and ducking, mute and solo while listening, and a play
  button. It edits `sound.emix`, with undo.
- While the game plays, each strip shows what sounds in it.
- `volume_group` is a list to pick from in the inspector.
- A node with a reach draws two circles in the scene view, and dragging
  one changes `sound_near` or `sound_reach`.

### AI tools

- `sound_read` and `sound_change` read and write the mix, as
  `animation_read` and `animation_change` do for animations, and the editor
  API gains the same calls.
- An AI cannot hear, so the engine tells it: playing a game with a sound
  report gives, for each sound, its file, group, start, loudest level and
  side, and the level of each group over time. `--sound out.wav` writes
  what a person would hear.

### In the engine

- `AudioServer` gains methods with defaults: `set_mix`, `play_with` (a
  `PlayOptions` that can grow), `set_placement` (volume and side of one
  sound) and `set_group_volume`.
- Distance and side are worked out by the scene, once, for desktop and
  web. The server applies them.
- **Desktop**: the mixer adds each group into its own buffer, runs its
  effects and adds it into its parent. Buffers are made when the mix is
  set, never on the device's thread.
- **Web**: a gain node for each group, the browser's own filter and delay.
  As ADR-149 says, desktop and web will not give the same samples; the
  numbers in the file mean the same on both. (A browser may hold a
  feedback loop back by one block, 2.7 ms: Chrome's echoes after the
  first come that much later.)
- Ducking follows the sounds the server has, on both.

### Staying a patch

New file, new nodes, new properties and defaulted trait methods only. A
node's property wins over a script export of the same name, with a
warning, so the new ones have names a script is unlikely to use
(`volume_group`, `sound_near`, `sound_reach`). A timeline's `SoundKey` gets no new
field: its group and place come from the mix file and its player.

## Rounds

1. The mix file, groups, `clips`, `volume_group`, script calls, desktop and
   web.
2. Sound from a place, the listener, the circles in the view.
3. Ducking, echo and filters.
4. The Sound tab, the editor API, MCP tools, the sound report, the guide.
   Built: Play in the editor is heard too. Mute and solo act on each sound's
   volume in the editor, so the game's own volumes stay as they are; a held
   game is silenced, not paused. The report's group levels are the peaks of
   each group's bus, which the buffer mixer measures.

Each round ends with something to listen to.

## Not in this

On the roadmap for 0.6.7: reverb, random pitch and variants, Doppler,
generated sound, the microphone. Not planned yet: music streamed from its
file, and sound that walls block.

## Considered

- **Groups in `game.eproject`**: its Rust type cannot gain a field in a
  patch, and a mix is worth its own file and its own tab.
- **Groups as nodes**: a mix belongs to the game, not to one scene.
- **A ready-made sound library** (kira, FMOD): ADR-142 chose the engine's
  own mixer so that sound can be tested to the sample, and these additions
  are small.
