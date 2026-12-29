# ADR-142: Sound without macroquad

Status: proposed 2026-12-28 (engine v0.4.x; stage 4 of ADR-134:
sound).
Move this page to the design notes' decisions page when it is accepted.
ADR-149 changes one thing decided here: the web's sound does not move to
the mixer, the browser goes on playing it.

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
  its own (seven functions) in place of quad-snd's. It moves to the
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

Debug builds were the open cost: the mixer is the engine's own code,
which a game's debug build does not optimise. Thirty-two looped voices
for one second of sound, in pieces of 512 frames as a device asks,
take 44 ms unoptimised and 10 ms optimised on the M2 Pro; the slowest
piece (10.7 ms of sound) took 0.9 ms. A timing kept as an ignored
test.

### The web's bindings

`ember-audio-macroquad` is now the web's sound and nothing else
(`web.rs`). It names nothing of macroquad's Rust side:

- Seven functions of the page are declared and called: `audio_init`,
  `audio_add_buffer`, `audio_source_is_loaded`, `audio_play_buffer`,
  `audio_source_set_volume`, `audio_source_stop` and
  `audio_source_delete`. The bundle has two more, for one playback's
  volume and stop, which quad-snd did not use either: a web game
  sounds as it did, so they wait for the move to the mixer.
- The crate exports `macroquad_audio_crate_version`, which the bundle
  asks every plugin for.
- The browser decodes in the background, as before: a clip's number is
  given at once, the server asks the page whether it is ready at each
  flush and each play, and a play before then is skipped (ADR-020).
  macroquad's coroutines are no longer part of it.
- The server is written over a small trait (`Js`), and its eight tests
  run against a page that writes down what it is asked.

Checked in Chromium with a game that plays a 0.2 s WAV every half
second, built before and after: one audio context, one clip decoded,
a source started every half second at the gain asked, the same console
lines. Firefox and WebKit run in the browser matrix, whose games play
no sound.

### The device

`ember-audio-cpal` holds it, and its `device.rs` is the only file that
names cpal.

- `CpalAudio::new` never fails. It asks for the default output device
  with the device's own format, sets the mixer to its rate and plays.
  With no device, or none it can play on, the server is silent: clips
  load, sounds get numbers, and orders are dropped so no clip is held
  by an order nobody reads.
- The game's thread and the device's meet in a queue of orders (1,024;
  one more is dropped) that the device's callback empties before it
  mixes. The lock around the mixer is taken by the callback alone
  while a device plays. The callback mixes in pieces of 2,048 frames
  on its stack, and a device of one channel gets the mean, of more
  than two silence past the second.
- A destroyed clip is stopped and kept by the server until the mixer
  has let it go, so the callback never frees a clip.
- When the default device changes (headphones), cpal follows it. When
  the stream reports any error but three (it followed the device, it
  was late once, it was refused a faster thread), it is taken for
  lost: WASAPI's thread ends on every error it reports, and a stream
  opened again for nothing costs a second where a dead one kept costs
  the rest of the game. A lost stream is dropped and opened again once
  a second from `flush`. Meanwhile the sound goes on unheard: `flush`
  takes the orders and mixes to nobody, a quarter of a second a frame
  at most, so what the game stopped is stopped and its music is where
  it would be when the device is back.
- Decoding skips an MP3's ID3 tags (symphonia's `id3v1` and `id3v2`
  parts): without them a cover picture of over a megabyte at the front
  of a music file made it "not a clip", the search for the sound
  giving up after a megabyte. A WAV header of absurd numbers overflows
  inside symphonia's reader, which an unoptimised build turns into a
  panic: `decode` catches it and gives an error. An Ogg whose page
  checksum is wrong is an error too, not a clip with a hole.
- The stream is the first field of `CpalAudio`, so it ends before the
  clips are dropped and the device's thread never frees one.
- `CpalAudio::to_buffer` plays into a `Tap` in place of a device: the
  crate's tests hear what a game would, and a game's sound can be
  written to a file.
- The desktop's `ember::host::Audio` and the editor's window audio are
  `CpalAudio`; the web's is `MacroquadAudio`. The facade picks by
  target, and `only_two_files_name_a_backend` holds for the new names.

With quad-snd and what it brought gone (fourteen packages, its
decoders lewton and audrey and the `futures` crate among them) and
cpal's in, the lock file goes from 386 packages to 389.

Run once in the real player with a trace since taken out: the device
opened at 48,000 Hz with floats, asked for 512 frames at a time, and a
tone a script played was a voice in the mixer.

Seventeen tests, one of which opens the machine's own device at
silence (or finds none, on a build machine) and three of which read a
real Ogg and a real MP3 when pointed at them, the MP3 once more behind
a tag of three megabytes.

The mixer, this crate and the web's bindings were read by a second
reviewer before this part was merged. It found nothing on the device's
thread or in the mixer's arithmetic, and seven faults at the edges:
the tag, the panic, the errors taken for harmless, a new sound lost
when every voice was a loop fading out (the mixer's part above), and
three in the web's bindings (a volume that is no number stopped the
game, and two small leaks), all fixed with a test each.

### Sound in the play window

`ember-editor play --window` was silent, with either backend: the
tools build a game with a `MockAudio`. The window now builds it with
the editor's window audio (`CpalAudio`), so the wgpu window sounds,
which is what this stage was for. The headless tools keep `MockAudio`:
pictures, tests and timings open no device and stay the same from one
run to the next.

Run with a trace since taken out, in a macroquad window and a wgpu
one: the device opened and a tone a script played was a voice in the
mixer in both.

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
- The lost device was written from cpal's errors and tried with a
  made state, not by pulling a device out: nothing here could lose
  one. A machine with no device at start stays silent if one is
  plugged in later.
- cpal on Windows and Linux was compiled and tested on build machines,
  which have no sound device: the silent path. Nobody has heard it
  there.
- cpal's licence is Apache-2.0 alone, where most of what the engine
  uses is MIT or both. It needs its notice in what is shipped.
