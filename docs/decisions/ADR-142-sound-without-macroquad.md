# ADR-142: Sound without macroquad

Status: proposed 2026-12-28 (engine v0.4.x; stage 4 of ADR-134:
sound).
Move this page to the design notes' decisions page when it is accepted.

This page is written in parts, as the stage's pull requests land. Part
one is the choice of what plays the samples, from a spike. The parts
after it are the mixer, the web's own bindings, the device, and sound
in a wgpu window.

## Context

Sound is played by macroquad today (`ember-audio-macroquad`), which
needs a macroquad window alive: a game in a wgpu window is silent
(ADR-139). ADR-134 left the choice of a library to a spike, for what
also runs on phones and in a browser.

What a game asks of sound is small. `AudioServer` has twelve methods:
load a clip from bytes (WAV, Ogg Vorbis, MP3), play it once or on a
loop at a volume and a pitch, change one sound's volume, stop one sound
or all, a master volume. Fades are the engine's (`MusicPlayer` changes
a volume frame by frame). No game uses effects, buses or sound placed
in space.

The macroquad backend does less than the trait says:

- `pitch` is taken and ignored.
- `set_volume` and `stop` act on the clip, not on the one sound: of
  two footsteps playing, stopping one stops both.
- Nothing it plays can be tested: its tests need a window and are not
  run.

## Decision

### cpal for the device, a mixer of the engine's own, symphonia to decode

Three ways were looked at. All three reach the sound device through
the same library, cpal, so the device is not the choice: the mixer is.

| | cpal and our mixer | kira 0.12 | rodio 0.23 |
|---|---|---|---|
| crates it brings, macOS | 33 | 42 | 57 |
| the same, for a browser | 38 | 50 | 55 |
| the same, for Android | 55 | 65 | 71 |
| reaches the device by | cpal 0.18 | cpal 0.18 | cpal |
| decodes by | symphonia 0.6 | symphonia 0.6 | symphonia |
| played with no device | by design | by a backend of our own | its sources are iterators |
| what we would not use | nothing | tweens, clocks, effects, tracks, listeners | recording, effects |

(Counted with `cargo tree` on a project with only that library; our
column has symphonia with WAV, Ogg Vorbis and MP3. Twelve of the 33
are new to the engine, which holds 386 crates today: cpal, five
crates that reach Apple's sound, one small crate, and five parts of symphonia
beside the MP3 one already here.)

The engine takes **cpal** for the device, a **mixer of its own**, and
**symphonia** for the three containers.

- The mixer the trait needs is small: voices that walk a clip at a
  step (the pitch, and the clip's rate against the device's), a volume
  that moves to its target over about 5 ms so a change does not click,
  a loop. The spike's is a hundred lines.
- It is a function of what it was told and how many frames it was
  asked for. No device, no clock, no thread: the same input gives the
  same samples, so what is heard can be tested as a picture is, on any
  machine, and CI needs no sound card.
- kira is a good library that does far more than is asked, says of
  itself that it is "mainly meant for desktop platforms", and cannot
  stream in a browser. Its extras would sit unused behind a trait of
  twelve methods, and its tweens would be a second way to fade beside
  the engine's.
- rodio brings the most crates for the same work, recording among
  them.
- What a sound is made of becomes the engine's, as a light's triangles
  did in ADR-141. A phone or a browser then needs only another end for
  the samples, and cpal has one for each.

symphonia already decodes MP3 here (ADR-043). It now decodes all
three, straight to samples: the detour through a WAV file that
quad-snd wanted goes away with it.

cpal is named in one crate only, kept there by the same kind of gate
as macroquad, wgpu and winit.

### cpal and macroquad's sound cannot share a build

Found when the device crate was first added to the workspace. cpal
reaches Linux's sound through the crate `alsa-sys`; macroquad's
`audio` feature brings quad-snd, which reaches it through
`quad-alsa-sys`. Both declare that they link the system's `alsa`
library, and Cargo allows one crate to do so in a lock file. The lock
file covers every platform, so the build is refused on macOS and
Windows too. kira and rodio would meet the same wall: they use cpal.

So macroquad's `audio` feature is turned off, and quad-snd leaves the
build:

- **On the desktop every window plays through cpal**, a macroquad
  window as a wgpu one, from this stage and not from stage 5.
- **On the web sound stays where it is**: the browser decodes and
  plays, through the audio part of macroquad's JavaScript bundle, which
  does not depend on the feature. The engine calls it by bindings of
  its own (nine functions) in place of quad-snd's. It moves to the
  mixer when the web moves to wasm-bindgen (ADR-134, stage 7).

Looked at and not taken: device code of our own for each system in
place of cpal (what quad-snd is, and more than this stage; nothing of
it could be tried here on Windows or Linux), a patched copy of one of
the two crates (a `[patch]` does not reach a game that depends on the
engine), and a wgpu window left silent until macroquad is gone (after
0.5).

### What changes for a game

On the desktop, with either backend:

- `pitch` is heard. A game that set it and heard nothing will hear it.
- `set_volume` and `stop` act on the one sound. With macroquad's sound
  they acted on every sound of the clip.
- `supports(PitchShift)` says yes.

On the web nothing changes: `pitch` is still ignored there, and a
volume or a stop is still for the clip.

### What the spike measured

On an M2 Pro, macOS, release build, a scratch project of 300 lines:

- Decoding from bytes: a 1 s WAV in 0.3 ms; a 93 s Ogg Vorbis (429 kB)
  in 31 ms; a 68 s MP3 (2.1 MB) in 75 ms.
- The mixer with no device, asked for frames in pieces of an odd size:
  the same input twice gives the same samples. A 1 s clip ends at
  frame 48,000 at pitch 1 and 23,999 at pitch 2. A looped tone has no
  step at its seam larger than the tone's own (0.0106 for both).
- Cost: 32 voices for one second of sound in 9 ms, under 1% of a core.
- The device: CoreAudio, 48,000 Hz, two channels, 32-bit floats, 512
  frames a callback (10.7 ms). One second with 32 voices told through
  a channel, played at volume 0: 107 callbacks, the slowest 0.3 ms, no
  stream error.
- The same code compiles for `wasm32-unknown-unknown` with cpal's
  `wasm-bindgen` feature. Compiled only: not run in a browser.

### The mixer

`ember_servers::mixer` holds it: `Pcm`, a decoded clip; `Order`, what
a mixer is told; `Mixer`, which is told and then asked for frames.

- A clip is kept as 16-bit samples with the channels it has, one or
  two. quad-snd kept 32-bit floats: a clip takes half the memory
  here. What a
  decoder gives louder than 1 is cut at 1.
- The mixer gives stereo frames of floats at the device's rate. A
  device with more channels or another kind of sample is the device
  crate's to fill.
- A voice walks its clip by `clip rate / mixer rate × pitch` a frame
  and reads on the line between two samples; a loop reads on from its
  last sample to its first. Pitch is kept between 1/64 and 64, and one
  that is no pitch (0, less, not a number) plays as recorded.
- A change of volume moves over 5 ms (`RAMP_SECONDS`), and so does a
  stop: the sound fades and is then gone. macroquad cuts. A sound
  starts at its volume at once: the clip's first samples are its
  attack.
- **The master volume is for what is playing too**, by the same 5 ms.
  The trait said "applied to every subsequent `play`", which is what
  macroquad does: there, turning the master down in a settings screen
  leaves the music as loud until something sets its volume again. Here
  it follows. This is the third thing a desktop game hears
  differently, with pitch and the one sound a volume or a stop is for.
- What adds up past 1 is cut there, so a device never gets more.
- 64 voices at most (`MAX_VOICES`). One more takes the place of a
  voice that is fading out, looped or not (a change of scene stops
  every loop and starts the next music in the same frame); with none,
  of the oldest that is not looped, so music and a looped wind are
  never the ones lost; with nothing but loops the new sound is not
  played.
- A sound that ended is gone from the mixer, and an order for it is
  ignored, as the trait asks.
- `render` takes no memory and gives none back, so it can run in a
  device's callback, with one care left to the backend: a clip is
  shared (`Arc`), and the backend keeps its own hold on it until its
  sounds are gone, or the callback would be the one to free it.

Twenty tests hold this with no device: a sound is its clip at its
volume; pitch and a clip of another rate; a loop with no gap; the
spread of a volume, a stop and the master; one sound and not its clip;
the cut at 1; the 65th voice; a device changed for one of another
rate (`set_rate`: what plays keeps its place and its pitch); and the
same samples whether the frames are asked for one at a time or in
pieces of 7, 64, 239 or 240.

## Open

- Nothing was heard. The spike played at volume 0, and what speakers
  give (crackle, delay, loudness against macroquad's) needs ears at
  the end of the stage.
- Phones and the browser are cpal's word and one compile. cpal asks
  for Android 8 or later, and for wasm-bindgen in a browser, which the
  web build does not use yet (ADR-134, stage 7). Until then the
  desktop and the web do not sound by the same code, and differ in
  the three ways above.
- A clip is decoded whole, as today: a minute of 44.1 kHz stereo is
  10 MB. Music streamed from its file is not in this stage.
- The step between two samples is a straight line. It is right at
  pitch 1 and close to it; a clip pitched far up will alias.
- What happens when the device changes (headphones plugged in) or
  there is none: the device's part.
- cpal's licence is Apache-2.0 alone, where most of what the engine
  uses is MIT or both. It needs its notice in what is shipped.
