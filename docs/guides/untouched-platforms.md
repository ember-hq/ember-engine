# The untouched platforms: what CI tries because nobody can

Ember is made on one Mac. Nobody on the team has a Linux or a Windows
machine, or a gamepad. So some things were never tried by a person: the
wgpu window on Linux and Windows, and a real gamepad on any system. The
jobs described here make GitHub's machines try them on every push and
pull request. Each job ends in a pass or a fail; none asks anyone to
read a log.

| Job (in `.github/workflows/ci.yml`) | What it tries | Where |
|---|---|---|
| `wgpu window` | the wgpu window opens, shows the game, and closes | Linux, Windows, macOS |
| `virtual gamepad` | a gamepad reaches a game's script | Linux |

Sound through a device is not tried yet: see [Sound](#sound) below.

The scripts are in `scripts/rig/` and need only Python 3: no package,
no GitHub Action beyond the ones CI already used.

## The wgpu window

### What the job does

`scripts/rig/window-check.py` plays the window check's game
(`crates/ember-player/windowcheck`) three ways with `ember-editor`.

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

### What passes

- The windowed run ends by itself with exit code 0, within two minutes.
- It prints `windowcheck: ready 640 360`, then `phase 0` to `phase 3` in
  order, then `done frames=N` with N at least 30.
- The four phases take about six seconds (between 4.5 and 60): the
  game's clock runs.
- Nothing on its error stream starts with `error:` or says `panicked`.
- The surface's picture is the off-screen picture of phase 0, pixel for
  pixel (6 levels a channel, half a percent of the pixels may differ).
- **Screenshots**: at least three show the game's picture, in at least
  two different phases. A screenshot shows it when the frame colour is
  found on the screen, in the picture's shape, and at most 4% of its
  576 cells (20 pixels square, each read at its middle) differ from one
  phase by more than 48 levels. So a black window, a window with its
  colours shuffled, a half-drawn one or one stuck on its first frame
  all fail.

The exit code alone would prove nothing: today `ember-editor play
--window` also ends with 0 when no window could be opened at all (it
prints `no window system to open a window in` and stops). The lines
the game prints and the screenshots are what tell the two apart.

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
- **frame pacing.** On Linux the window ran about 740 frames a second:
  a software Vulkan surface on Xvfb does not wait for a display. On
  Windows it ran about 20 (the software adapter, in a debug build).
  Neither says anything about vertical sync on a real screen.
- **dense screens, several screens, fullscreen, resizing.**
- **`ember-player`.** The window is opened by the editor's `play`
  tool, with the same host and renderer but no sound.

On Windows and macOS the job also runs the renderer's own pixel tests
(`cargo test -p ember-render-wgpu`) with `EMBER_WGPU_REQUIRED=1`.
Without it, those tests pass without drawing on a machine that has no
adapter, so nobody knew whether they ran there. They do: 34 tests on
Direct3D 12 and on Metal. Linux already ran them in the `pictures` job.

### Run it

```bash
make window-check
```

It builds the editor, then opens a small window twice, for about six
seconds and for a moment. Options:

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

## Sound

Not tried yet. The engine's own sound output for the desktop (a mixer
played through cpal, ADR-142) was not in the repository when these
jobs were written, so there was nothing to play a tone through.

What the runners have, as CI found (December 2026):

- **Linux**: no sound card and no sound server. `/proc/asound` and
  `/dev/snd` do not exist; `aplay`, `pactl`, PulseAudio and PipeWire
  are not installed. Only the ALSA library is there. Its "default"
  device can be defined in `~/.asoundrc` with no hardware: the `file`
  plugin over `null` writes what a program plays to a WAV file. That is
  the plan: play a known tone from a check game, then check the
  recording (the tone's frequency at the expected level, no clipping,
  not silence). PulseAudio or PipeWire with a null sink is the second
  choice, if the `file` plugin does not pace playback.
- **Windows**: the sound services run (`Audiosrv`,
  `AudioEndpointBuilder`), and there is no sound device at all
  (`Win32_SoundDevice` and the `AudioEndpoint` and `MEDIA` device
  classes are empty). As far as we know Windows ships no virtual sound
  device: each one is a driver to install (VB-Cable, Scream, or
  Microsoft's sample driver, which must be built and signed first). So
  sound on Windows cannot be tried on a runner without a third-party
  driver, and no job tries.

Such a job will prove that the samples the engine mixes reach a device
at the right rate and level. It will not prove how speakers sound, nor
anything about a real sound card's delay or drop-outs.
