# ADR-149: The browser goes on playing the web's sound

Status: proposed 2026-12-29 (stage 7 of ADR-134: the web on wgpu).
Changes one thing in ADR-142.
Move this page to the design notes' decisions page when it is accepted.

## Context

The web build is leaving macroquad for wgpu and wasm-bindgen, so its
sound needs another way to the browser than macroquad's JavaScript.
ADR-142 said what would happen then: the web's sound moves to the
engine's mixer, and the desktop and the web sound by the same code.

In a page the mixer has three ways to a device, and none is good:

- **cpal's usual way** mixes on the page's own thread, 2,048 frames at a
  time. That thread also runs the game: a slow frame is a hole in the
  music.
- **cpal's audio worklet** mixes on the browser's sound thread, but
  needs wasm threads, so two HTTP headers that many places a game is put
  on do not send.
- **A small worklet of our own** needs no headers. It is a second wasm
  file, the mixer in it, and a protocol of messages between the two.

The browser already has a mixer on a thread of its own, which decodes
all three of our formats.

## Decision

### The browser decodes and mixes

A new crate, `ember-audio-web`, is the `AudioServer` of a page built
with wasm-bindgen, through web-sys. A sound is an
`AudioBufferSourceNode` and a `GainNode`; one more `GainNode` over them
all is the master volume.

A web game then hears what a desktop game hears since ADR-142, and did
not on the web:

- `pitch` is heard, and `supports(PitchShift)` says yes;
- a volume and a stop are for the one sound, not for every sound of its
  clip;
- the master volume is followed by what is playing, so
  `mute_when_hidden` silences music that is under way;
- a change of volume and a stop take 5 ms, so they do not click;
- 64 sounds at most, with the mixer's rule for which one gives way.

The limits of a volume and of a pitch are the mixer's own functions,
called by both.

### What does not change for the web

- **A clip decodes in the background.** A sound played before its clip
  is ready is skipped: it gets a number and is never heard (ADR-020).
  `MusicPlayer` waits for `is_clip_ready`, as before.
- **Before the player's first gesture nothing is heard.** What was asked
  for by then waits at its first sample and starts at the gesture, all
  of it together; what was stopped meanwhile is never heard. The page
  listens for as long as it lives, not for the first gesture only: when
  a phone has held the sound (a call), the next touch brings it back.
- **A hidden page's music plays on**, unless the project says
  `mute_when_hidden`. Hiding is the scene's to handle (ADR-123); the
  crate does not look at it.

### Nothing here can stop a game

With no `AudioContext` the server is silent, as the desktop's is with no
device: clips load and count as ready, sounds get numbers. A clip the
browser cannot decode is silent, and counts as ready too, so music that
starts together with it does not wait for ever. Each is one line in the
log, and so is the first sound a browser refuses.

### A ramp starts 10 ms ahead

The browser makes sound in pieces, ahead of the clock a page reads. A
5 ms ramp that starts "now" can be over before the browser hears of it:
a jump, so a click. Every ramp therefore starts 10 ms later, from where
the volume will be by then. A sound changed in the frame it starts, or
before anything is heard, is set at once.

### Every decision is outside the browser

The server is written over a small trait, `Page`, and only the file that
implements it names web-sys. Its tests run on the desktop, with a page
whose clock moves when told and which refuses a ramp that would jump.
`make web-sound-check` measures the real thing: tones played in headless
Chromium and WebKit, recorded where the speakers would be.

## What it costs

The desktop and the web do not mix with the same code. A change to how
the engine sounds is made twice, and these stay different:

| | Desktop | Web |
| --- | --- | --- |
| A clip that is no sound | `load_clip` is an error | a clip, silent; the log says so later |
| Played before it is ready | cannot happen | skipped |
| Before the first gesture | plays | waits, then all at once |
| Which files are read | symphonia, the same everywhere | what each browser reads: older Safaris have no Ogg Vorbis |
| A clip in memory | 16 bits, at its own rate | 32-bit floats, at the page's rate: twice the size or more |
| Between two samples | a straight line | the browser's own way |
| A volume or a stop is done | 5 ms after the device hears of it | 15 ms after it is asked |
| Sound with no device to play it | goes on unheard | the browser's to say |
| The same samples every time | yes, with no device | no |

So a game's sound can be tested to the sample on the desktop only.

## What would make us think again

- A game that needs what nodes cannot give: an effect of the engine's
  own, sound made by a script, or the same samples everywhere.
- Browsers that play the same game audibly apart.
- Wasm threads that work wherever a game is put.

The answer would then be the worklet of our own, with the engine's mixer
in it, behind the same trait: no game would change.

## Not done, and why

- **Used by nothing yet.** The new web player is not built. Until it is,
  a web game sounds as before, through `ember-audio-macroquad`, and the
  notes on the web in `AudioServer`'s documentation are about that one.
- **Fewer sounds at the first gesture.** A game that plays a sound every
  second behind its title screen has them all start at the first click,
  as today, though now 64 at most. Dropping those played once would be
  kinder, and would be a change to what web games do.
- **Listening.** Nobody has heard it, and no phone has played it. The
  10 ms are reasoned, not measured: in the headless browsers a ramp that
  starts at once does not jump either.
