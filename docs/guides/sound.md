# Sound

Play a sound once with `audio.play` or an `AudioPlayer`, and loop music with
a `MusicPlayer`, which can fade in and out.

## Volume groups

Every sound is in a group. `music`, `effects` and `voice` are always there.
Add your own, and set their levels, in `sound.emix` at the project's root:

```ron
(
    format: 1,
    groups: {
        "music": (volume: 0.8),
        "cave":  (parent: "effects", volume: 0.6),
    },
    clips: {
        "sounds/voice/": "voice",
        "sounds/drip.wav": "cave",
    },
)
```

- `volume` is 0 to 1. `parent` puts a group inside another: turning
  `effects` down turns `cave` down too.
- `clips` says which group a file, or every file of a folder (ending in
  `/`), plays in. The longest match wins.
- At most 16 groups. Without the file, the three are at full volume.

A sound's group is, first of these: `volume_group` on the `AudioPlayer` or
`MusicPlayer`, or `group` in `audio.play`; else the `clips` list; else
`music` for looped music and `effects` for the rest. A timeline's sound keys
take theirs from `clips`.

```lua
audio.play("sounds/drip.wav", 1, 1, { group = "cave" })
```

## The player's volumes

A settings screen turns a group down over the level the file gives it. The
file is not changed; keep the value in `storage`.

```lua
function ready(self)
    audio.set_group_volume("music", storage.get("music", 1))
end

function set_music(self, volume)
    audio.set_group_volume("music", volume)
    storage.set("music", volume)
end
```

`audio.set_master_volume` is over every group.

## Echo and filters

A group can have effects, up to four, applied in the order written:

```ron
"cave": (parent: "effects", effects: [
    Echo(seconds: 0.18, feedback: 0.35, mix: 0.3),
    LowPass(hertz: 2400.0),
]),
```

- `Echo`: the sound again `seconds` later (0.01 to 2), `mix` times as loud
  (0 to 1). Each echo is followed by one `feedback` times as loud (0 to
  0.95).
- `LowPass(hertz)` takes away what is higher, for a muffled sound.
  `HighPass(hertz)` takes away what is lower, for a thin one.

Sounds of a group inside the group go through them too. To switch a place
on and off, play in another group: `{ group = "cave" }` inside the cave.

## Ducking

Turn the music down while someone speaks:

```ron
ducking: [
    (lower: "music", under: "voice", to: 0.35, attack: 0.1, release: 0.6),
],
```

While anything sounds in `under`, `lower` goes to `to` times its volume in
`attack` seconds, and comes back in `release` seconds. `to`, `attack` and
`release` can be left out (0.35, 0.1, 0.5). A sound nobody can hear does
not duck anything.

## Sound from a place

Give a sound a distance and it is quieter farther off, and on the left or
the right as it is on screen.

```ron
"effects": (near: 60.0, reach: 320.0),
```

Every sound of that group, and of the groups inside it, is heard at full
volume within `near` pixels of the listener and not at all from `reach` on.
One sound node can have its own: `sound_near` and `sound_reach` in the
inspector, or drag the dots on the two circles drawn around it. A node's
own count over its group's.

- The sound is where the node's nearest `Node2D` is, and moves with it: put
  an `AudioPlayer` under the campfire. A timeline's sound key is where the
  player's root is.
- You hear from the middle of what the camera shows. Put an
  `AudioListener2D` in the scene, on the hero say, to hear from there.
- A `MusicPlayer` has a place only with a `sound_reach` of its own.

From a script:

```lua
local drip = audio.play("sounds/drip.wav", 1, 1, { at = vec2(240, 90), reach = 200 })
drip:set_position(vec2(80, 90))
```

Without `reach`, the group's distances count.

## Tools and AI

An editor script, and an AI through the editor bridge, read and change the
mix: `editor.sound_mix()`, `editor.set_group`, `editor.set_ducking`,
`editor.set_clip` and their `remove_` calls; the MCP tools `sound_read` and
`sound_change`. Every change is checked and written at once.

## Hearing without ears

```sh
ember-editor play mygame --frames 300 --input hands.txt --sound out.wav
```

writes what a player would hear and says, for each sound, its file, group,
when it played, its loudest volume and which side, then how loud each group
was, second by second. It runs with no window and no sound card
(`--backend headless` needs no GPU either).

## The Sound tab

In the editor's bottom dock, **Sound** is a mixer: a strip for each group,
with its volume in decibels beside how loud it is, **M**ute and **S**olo. A
double click on a fader puts it back to 0 dB, the sound as it was recorded.
**+ Group** adds a group. Click a strip for the rest of it on the right: what
sounds in it now, **Hear it**, which plays one of its sounds (one `clips` puts
there, or one a player of the scene plays), and a card with a switch for each
effect: low-pass, high-pass, echo, and ducking under another group. Each
change is written to `sound.emix` at once, and Undo takes it back, changes
made by a script or an AI tool included.

Play in the editor has the sound the game will have. Mute, solo and **Mute
the editor** are the editor's own: nothing of them is saved, and the game does
not see them. A game that is paused or held makes no sound.

In the inspector, `volume_group` is a list of the project's groups; `(by
kind)` leaves it to the kind of sound.
