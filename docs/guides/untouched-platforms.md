# The untouched platforms: what CI tries because nobody can

Ember is made on one Mac. Nobody on the team has a Linux or a Windows
machine, or a gamepad. So some things were never tried by a person: the
wgpu window on Linux and Windows, sound on a Linux sound device, and a
real gamepad on any system. The jobs described here make GitHub's
machines try them on every push and pull request. Each job ends in a pass or a fail; none asks anyone to
read a log.

| Job (in `.github/workflows/ci.yml`) | What it tries | Where |
|---|---|---|
| `wgpu window` | the wgpu window opens, shows the game, and closes | Linux, Windows, macOS |
| `sound device` | a tone the engine plays reaches a sound device as it should sound | Linux |
| `virtual gamepad` | a gamepad reaches a game's script | Linux |

The scripts are in `scripts/rig/` and need only Python 3: no package,
no GitHub Action beyond the ones CI already used.

## The wgpu window

### What the job does

`scripts/rig/window-check.py` plays the window check's game
(`crates/ember-player/windowcheck`) with `ember-editor`, three ways,
then once more with no display.

The game is a picture a program can recognise: a frame of one colour,
four colour blocks above, four slots below. One slot is lit. The lit
slot moves every second and a half, by the game's own clock. After the
fourth, the game prints how many frames it ran and ends by itself with
`tree.quit()`.

1. **Off screen.** `ember-editor play --backend wgpu --snap 30,120,210,300`
   draws one picture for each of the four phases, with no window. These
   are what the window is held to. Each is first checked against the
   scene's own colours, so two black pictures cannot agree their way to
   a pass.
2. **In a window.** `ember-editor play --window --backend wgpu` opens a
   real window. While it runs, the script takes a screenshot of the
   whole screen about three times a second.
3. **In a window that reads itself.** The same, with `EMBER_SCREENSHOT`
   set: on frame 5 the window saves what its own surface holds, and
   ends.
4. **With no display** (Linux only, where a program can be started
   without one): the same command with `DISPLAY` and `WAYLAND_DISPLAY`
   taken away.
5. **From the player.** `ember-player` plays the same game, since it is
   what a desktop export ships (ADR-145): its window saves its surface
   as in 3, and on Linux it is started with no display as in 4.
6. **The editor.** `ember-editor` opens a copy of the game in its own
   window (ADR-146) and saves its surface, which must show an editor:
   hundreds of colours, not one.

### What passes

- The windowed run ends by itself with exit code 0, within two minutes.
- It prints `windowcheck: ready 640 360`, then `phase 0` to `phase 3` in
  order, then `done frames=N` with N at least 30.
- The four phases take about six seconds (between 4.5 and 60): the
  game's clock runs.
- Nothing on its error stream starts with `error:` or says `panicked`.
- The surface's picture is the off-screen picture of phase 0, pixel for
  pixel (6 levels a channel, half a percent of the pixels may differ).
- With no display the tool ends with exit code 1, says `no window
  system to open a window in`, and the game prints nothing.
- On Linux the window runs no more than 150 frames a second
  (`--max-rate 150`), and on macOS no fewer than 30 (`--min-rate 30`):
  see frame pacing below.
- **Screenshots**: at least three show the game's picture, in at least
  two different phases. A screenshot shows it when the frame colour is
  found on the screen, in the picture's shape, and at most 4% of its
  576 cells (20 pixels square, each read at its middle) differ from one
  phase by more than 48 levels. So a black window, a window with its
  colours shuffled, a half-drawn one or one stuck on its first frame
  all fail.

The first runs of this job found that `ember-editor play --window`
ended with 0 when no window could be opened at all. It now ends with
1, and step 4 keeps it so. The exit code still says only that a window
opened and the game ended: the lines the game prints and the
screenshots are what say it ran and was shown.

`scripts/rig/pictures.py` run by itself tests the comparer against
pictures it makes: it must name the right phase and refuse a black, a
shuffled, an empty and a half-drawn picture. The job runs it first.

### What it proves, and what it does not

What drew, in CI:

| System | Screen | What draws (as wgpu names it) |
|---|---|---|
| Linux (`ubuntu-latest`) | a virtual display (Xvfb), 1280 by 720, no window manager | Mesa's software Vulkan: `llvmpipe` |
| Windows (`windows-latest`) | the runner's desktop, 1024 by 768 | Windows' software Direct3D 12: `Microsoft Basic Render Driver (Dx12)` |
| macOS (`macos-latest`) | the runner's desktop, 1024 by 768 | `Apple Paravirtual device (Metal)` |

It proves, on each of the three:

- winit opens a window, wgpu makes a surface in it, and the surface is
  given frames for six seconds;
- what the engine draws in the window is what it draws off screen;
- the frames reach the screen and keep reaching it: the screenshots are
  of the screen itself, not of anything the engine hands over, and they
  change as the game does;
- a script can end a windowed game, and the window's loop then ends
  with exit code 0.

It does not prove:

- **anything about a real graphics card or its driver.** All three draw
  in software or on a virtual card. A bug in one vendor's Vulkan or
  Direct3D driver is not found here.
- **Wayland.** The Linux window is an X11 window. Most Linux desktops
  now start Wayland sessions.
- **a window manager on Linux.** Xvfb has none: no title bar, no
  resize, no minimise, no focus changes.
- **the keyboard, the mouse or the clipboard** through the window.
  Nothing is typed or clicked.
- **frame pacing on a real screen.** A software Vulkan surface on Xvfb
  does not wait for a display: the first runs showed 520 to 740 frames
  a second. After half a second of such frames the window's loop now
  holds a frame to nine tenths of the display's own (of a 60 Hz
  display's where the display gives no rate, as Xvfb, or one under
  60), so the job sees about 66 a second and fails over 150.
  The loop must leave alone a window its display does pace: a first
  version waited in every short frame, and the macOS runner's window
  fell from 55 frames a second to 20 (run 52344794702). So the macOS
  job fails under 30.
  That proves the loop's own floor and that it stays out of the way
  on the macOS runner, and nothing about vertical sync on a real
  screen, which no runner has.
  On Windows the window runs about 23 frames a second, and that is the
  runner's display, not the engine or the software adapter: a release
  build runs the same as a debug one, a frame is drawn in under two
  milliseconds, and about 40 more go to waiting for Windows to take it
  (the swapchain's frame-latency wait). The display is a Hyper-V
  virtual one with no vertical blank of its own (Windows gives its
  rate as 1 in one place and 64 in another). A probe build told not to
  wait there ran the same window at over 400 frames a second (runs
  52336243101 and 52338317628).
- **dense screens, several screens, fullscreen, resizing.**
- **`ember-player`.** The window is opened by the editor's `play`
  tool. The games people ship run in `ember-player`, which this job
  does not start.

On Windows and macOS the job also runs the renderer's own pixel tests
(`cargo test -p ember-render-wgpu`) with `EMBER_WGPU_REQUIRED=1`.
Without it, those tests pass without drawing on a machine that has no
adapter, so nobody knew whether they ran there. They do: 34 tests on
Direct3D 12 and on Metal. Linux already ran them in the `pictures` job.

### Run it

```bash
make window-check
```

It builds the editor and the player, then opens a window four times:
for about six seconds, then three times for a moment. Options:

```bash
python3 scripts/rig/window-check.py --screen off    # no screenshots
python3 scripts/rig/window-check.py --screen must   # screenshots must show the game
python3 scripts/rig/window-check.py --help
```

Screenshots are taken with `xwd` on Linux, `screencapture` on macOS and
PowerShell on Windows, and they are of your whole screen: they stay in
`target/rig/window/screen/` on your machine. On a Mac, `screencapture`
shows other programs' windows only when the terminal has the Screen
Recording permission. So outside Linux the screenshots are only
reported by default (`--screen try`); CI asks for `--screen must` on
all three. In CI the pictures are the job's artifact
(`window-check-<system>`).

## Sound through a device

### What the job does

GitHub's Linux runners have no sound card, and their kernel has no
sound at all (see [What was tried first](#what-was-tried-first)). So
the device is a program. The job starts PulseAudio, the sound server
many Linux desktops run, with one **null sink**: a device that plays to
nobody, at the pace of a real card. ALSA's default device goes to
PulseAudio, and the engine opens that default through cpal, as it does
on a desktop. (Ubuntu's own ALSA files send the default to PulseAudio
while it runs, and win over `~/.asoundrc`; the job writes one all the
same, to say it outright.)

`scripts/rig/tone-check.py` records what the sink was given (`parec` on
the sink's monitor) while the sound check's game
(`crates/ember-player/tonecheck`) runs in a real window. The game is
silent for a second, plays `sounds/tone.wav` once with
`audio.play("sounds/tone.wav", 1.0)`, is silent again, and ends by
itself after three seconds. The tone is half a second of a 1000 Hz sine
at half of full scale; `scripts/rig/tone.py --make` wrote the file, and
the check refuses to run if the file is not what that command writes.

### What passes

`scripts/rig/tone.py` judges the recording. All of this must hold:

- the game ends with exit code 0 and prints `ready`, `played`, `done`;
- there is sound, once, for about half a second (0.4 to 0.6 s), with no
  hole in it;
- its pitch is 1000 Hz, within 1% (measured where the wave crosses
  zero). A device opened at one rate and fed another fails here: 44100
  and 48000 mixed up give 919 or 1088 Hz;
- on the left and on the right, 1000 Hz is at half of full scale,
  within 10%;
- at least 97% of the sound's energy is that tone: the rest would be
  noise or distortion, as samples of the wrong kind give;
- no sample is at full scale (clipping), and none is above the tone's
  own height by more than 15%;
- it is silent before and after (under 1% of full scale).

In CI the recording measured 1000.0 Hz at 0.500 of full scale on both
sides, with 100.0% of the sound being the tone.

Two gates test the check itself. `scripts/rig/tone.py` run alone
judges recordings it makes: it must pass the tone and refuse silence, a
wrong pitch, a wrong rate, half the level, a clipped, a holed, a noisy,
a one-sided and a too-long one. And the job first runs the whole check
with a second null sink as the default device, so the tone goes where
nobody records: that run must fail.

The recording is the job's artifact (`tone-check`, `recorded.wav`), to
listen to.

### What it proves, and what it does not

It proves that the samples the engine mixes reach a sound device, on
the path a Linux desktop with a sound server uses: the mixer, cpal, the
ALSA library, the sound server, a device. It proves the pitch, the
level, both sides, and that nothing is added or cut.

It does not prove:

- **how speakers sound.** Nobody hears it.
- **a real sound card.** No driver, no hardware buffer, no delay to
  measure: nothing here says how late a sound is on a real machine.
- **drop-outs under load.** The null sink never runs dry the way a card
  does; a game that stutters on a slow machine is not found.
- **ALSA with no sound server** (cpal on the card itself), and
  **PipeWire**, which newer desktops run in PulseAudio's place.
- **music, loops, pitch, volume changes, many sounds at once.** One
  clip is played once. The mixer's own tests cover those with no
  device.
- **Windows and macOS.** See below.

When no device can be opened the game runs with no sound, and the
engine says so once in the log (`... (the game runs on without
sound)`). The first runs of this job found it said nothing. A game
that opens a device and sends it nothing still shows in no log: this
job is what tells.

### What was tried first

- **A kernel loopback card** (`snd-aloop`), the nearest thing to a real
  card. Not possible: the runner's kernel (7.0.0-1024-azure, Ubuntu
  26.04) has no sound modules, `modprobe snd-aloop` says
  `Module snd-aloop not found`, and apt has no
  `linux-modules-extra` package for that kernel.
- **ALSA's `file` plugin over `null`**, which writes what is played to
  a file with no server at all. It opens, but it is not paced: a
  program playing to it for 5 seconds wrote 2.35 GB, about 2400 times
  too fast. A game's clock and its sound would have nothing to do with
  each other, and the disk would fill.

### Windows and macOS

Not tried. On the Windows runner the sound services run (`Audiosrv`,
`AudioEndpointBuilder`) and there is no sound device at all
(`Win32_SoundDevice` and the `AudioEndpoint` and `MEDIA` device classes
are empty). As far as we know Windows ships no virtual sound device:
each one is a driver to install (VB-Cable, Scream, or Microsoft's
sample driver, which must be built and signed first). The job installs
no third-party driver, so sound on Windows stays a hand check. macOS
was not looked at: the team's Mac covers it.

### Run it

On a Linux machine with a display and PulseAudio (or PipeWire's
PulseAudio server), with `parec` and `pactl` installed:

```bash
pactl load-module module-null-sink sink_name=ember_rig rate=48000
pactl set-default-sink ember_rig     # the game must play to it
make tone-check
```

Put your own default sink back afterwards (`pactl set-default-sink`),
and unload the null sink (`pactl unload-module module-null-sink`).

## A virtual gamepad

### What the job does

`scripts/rig/uinput_pad.py` makes a gamepad through `/dev/uinput`, the
kernel's door for input devices that are programs. To the system it is
an Xbox 360 pad as the kernel's own driver (`xpad`) presents one: the
same name, the same vendor and product numbers, the same eleven
buttons, two sticks, two triggers and d-pad.

`scripts/rig/pad-check.py` plays the gamepad check's game
(`crates/ember-player/padcheck`) in a real window. The game prints a
line each time something a script can read of the pads changes. The
script moves the pad one control at a time, and waits for the game's
line after each.

### What passes

The pad is plugged in before the game starts. The game must then
print, in this order:

- `pads 1` and a name (the engine's pad table calls it
  `Xbox 360 Controller`);
- for A, B, X, Y and the left bumper: `pressed` then `released`, as
  `South`, `East`, `West`, `North` and `LeftBumper`. A also gives
  `action jump`, through the game's action map. X and Y are the test
  of the pad table: the kernel reports an Xbox pad's X as "north" and
  its Y as "west", and the table puts them right;
- the left stick pushed right (`stick left 1.0 0.0`), let go, pushed
  down (`stick left 0.0 1.0`, y down like the screen), let go; the
  right stick pushed left (`stick right -1.0 0.0`), let go;
- each trigger pulled (`trigger right 1.0`) and let go;
- the d-pad right and up, as `DPadRight` and `DPadUp`;
- `pads 0` when the pad is pulled out;
- `pads 1` when a second pad is plugged in while the game runs;
- `pressed Start` from that second pad, which ends the game with exit
  code 0.

Each line must come within five seconds of the move. The job first
runs the check with no pad (`--no-pad`), which must fail: a check that
cannot fail proves nothing.

### What it proves, and what it does not

It proves that on Linux a pad reaches a script through every layer a
real one goes through after the kernel's driver: the kernel's input
events, the system's device manager (udev), gilrs and its pad table,
`ember-gamepads`, the winit host, `ember-input`, the action map, and
the script API. It proves a pad present at the start, a pad pulled
out, and a pad plugged in later.

It does not prove:

- **a real pad's hardware or its driver** (USB, Bluetooth, `xpad`):
  the virtual pad starts where the driver ends;
- **any other model.** One pad table entry is tested. A pad the table
  does not know is read by the kernel's own button names, a path this
  check does not take;
- **rumble.** The virtual pad has no motors;
- **stick dead zones and noise.** The virtual stick jumps between
  exact values;
- **two pads at once**;
- **Windows and macOS.** On Windows a program can only make a gamepad
  through a driver that has to be installed (a third-party one such as
  ViGEmBus), and the job installs no driver. macOS was not tried: it
  has a door for devices made by programs (`IOHIDUserDevice`), which
  asks for a special right or for root. So gamepads on those two
  systems stay a hand check.

GitHub's Linux runners allow `/dev/uinput`: `sudo modprobe uinput`
loads it, and a udev rule lets the job's user make and read the pad.
No container is involved.

### Run it

On a Linux machine with a display:

```bash
sudo modprobe uinput
sudo chmod a+rw /dev/uinput        # until the next restart
make pad-check
```

The pad's device must also be readable by you: a desktop gives a pad to
the person logged in at the screen; over SSH, or in CI, a rule does it
(see the job's `let a pad be made and read` step).
