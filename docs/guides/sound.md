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

Play inside the editor makes no sound yet: listen with `ember-player <game>`.
