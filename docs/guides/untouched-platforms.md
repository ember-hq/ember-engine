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
  order, then `done frames=N` with N at least 60.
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

`scripts/rig/pictures.py` run by itself tests the comparer against
pictures it makes: it must name the right phase and refuse a black, a
shuffled, an empty and a half-drawn picture. The job runs it first.

### What it proves, and what it does not

RESULTS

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
PowerShell on Windows. On a Mac, `screencapture` shows other windows
only when the terminal has the Screen Recording permission, which is
why screenshots are only reported there by default (`--screen try`).
The pictures are left in `target/rig/window/`; in CI they are the job's
artifact.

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

PADRESULTS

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

SOUNDRESULTS
