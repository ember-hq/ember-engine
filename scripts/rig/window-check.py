#!/usr/bin/env python3
"""The window check (docs/guides/untouched-platforms.md): does the wgpu
window really open and show the game, on this system?

It plays crates/ember-player/windowcheck with ember-editor:

1. off screen (`play --backend wgpu --snap`), for the pictures the
   window is held to: one for each of the game's four phases;
2. in a real window (`play --window --backend wgpu`), which must end by
   itself with exit code 0, print its lines and run enough frames,
   while this script takes screenshots: they must show the game's
   picture, in more than one phase;
3. in a real window that saves what its own surface holds
   (`EMBER_SCREENSHOT`), which must be the off-screen picture;
4. on Linux, with no display to open a window on: the tool must say so
   and end with exit code 1, not as a game that ran;
5. with `--player`, the same picture and the same refusal from
   `ember-player`, the program a desktop export ships (ADR-145);
6. the editor itself (ADR-146), on a copy of the game: its window must
   save a picture of the editor, not of nothing.

With `--max-rate`, the window of step 2 must not run faster than that:
for a display that paces nothing (Xvfb), where the window's own loop
has to. With `--min-rate` it must not run slower: for a display that
paces its frames, where the loop must stay out of the way.

Exit code 0 when all of it holds, 1 when something does not, 2 when the
check itself could not run. Python's own library only.

    python3 scripts/rig/window-check.py [--editor target/debug/ember-editor]
        [--player target/debug/ember-player] [--out target/rig/window]
        [--screen must|try|off] [--min-frames 30]
        [--max-rate 0] [--min-rate 0]
"""

import argparse
import os
import shutil
import struct
import subprocess
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pictures  # noqa: E402

GAME = "crates/ember-player/windowcheck"
# A frame in the middle of each phase, off screen (60 frames a second,
# a phase lasts 1.5 s).
PHASE_FRAMES = [30, 120, 210, 300]

# Screenshots on Windows: one PowerShell that keeps taking them until a
# file appears, so its slow start is paid once.
POWERSHELL = r"""
param([string]$Dir, [string]$Stop)
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$i = 0
while (-not (Test-Path $Stop)) {
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $bmp = New-Object System.Drawing.Bitmap($b.Width, $b.Height, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
  $g.Dispose()
  $tmp = Join-Path $Dir "taking.tmp"
  $bmp.Save($tmp, [System.Drawing.Imaging.ImageFormat]::Bmp)
  $bmp.Dispose()
  Move-Item -Force $tmp (Join-Path $Dir ("screen-{0:d3}.bmp" -f $i))
  $i++
  Start-Sleep -Milliseconds 250
}
"""


class Screenshots:
    """Screenshots of the whole screen, one every third of a second or
    so, into a folder, from `start` to `stop`."""

    def __init__(self, folder):
        self.folder = folder
        self.stop_file = os.path.join(folder, "stop")
        self.thread = None
        self.process = None
        self.going = False
        self.error = None

    def _one(self, index):
        if sys.platform == "darwin":
            path = os.path.join(self.folder, f"screen-{index:03d}.bmp")
            command = ["screencapture", "-x", "-t", "bmp", path]
        else:
            path = os.path.join(self.folder, f"screen-{index:03d}.xwd")
            command = ["xwd", "-root", "-silent", "-out", path]
        try:
            done = subprocess.run(command, capture_output=True, text=True, timeout=20)
        except (OSError, subprocess.TimeoutExpired) as e:
            self.error = f"{command[0]}: {e}"
            return False
        if done.returncode != 0 or not os.path.exists(path):
            self.error = f"{command[0]}: exit code {done.returncode}: {done.stderr.strip()}"
            return False
        return True

    def _loop(self):
        index = 1
        while self.going:
            if not self._one(index):
                return
            index += 1
            time.sleep(0.3)

    def start(self):
        """Take a first screenshot now: `False` when this machine cannot
        (the reason is in `error`)."""
        os.makedirs(self.folder, exist_ok=True)
        if sys.platform == "win32":
            script = os.path.join(self.folder, "screenshots.ps1")
            with open(script, "w") as file:
                file.write(POWERSHELL)
            log = open(os.path.join(self.folder, "screenshots.log"), "w")
            self.process = subprocess.Popen(
                ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script]
                + [self.folder, self.stop_file],
                stdout=log,
                stderr=subprocess.STDOUT,
            )
            first = os.path.join(self.folder, "screen-000.bmp")
            until = time.time() + 60
            while not os.path.exists(first):
                if self.process.poll() is not None or time.time() > until:
                    log.close()
                    with open(log.name) as said:
                        self.error = "PowerShell took no screenshot: " + said.read().strip()
                    self.stop()
                    return False
                time.sleep(0.1)
            return True
        if not self._one(0):
            return False
        self.going = True
        self.thread = threading.Thread(target=self._loop, daemon=True)
        self.thread.start()
        return True

    def stop(self):
        self.going = False
        if self.thread is not None:
            self.thread.join(timeout=30)
            self.thread = None
        if self.process is not None:
            with open(self.stop_file, "w"):
                pass
            try:
                self.process.wait(timeout=30)
            except subprocess.TimeoutExpired:
                self.process.kill()
            self.process = None

    def files(self):
        names = sorted(n for n in os.listdir(self.folder) if n.startswith("screen-"))
        return [os.path.join(self.folder, n) for n in names]


# What tells a Linux program where its window system is.
NO_DISPLAY = ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET")


def run_game(command, env=None, timeout=120):
    """Run the editor and gather what it says: `(exit code or None when
    it had to be killed, [(seconds since start, line)] of stdout, stderr
    text)`."""
    started = time.time()
    process = subprocess.Popen(
        command,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=env,
    )
    lines, errors = [], []

    def read_out():
        for line in process.stdout:
            lines.append((time.time() - started, line.rstrip("\r\n")))

    def read_err():
        for line in process.stderr:
            errors.append(line.rstrip("\r\n"))

    readers = [threading.Thread(target=f, daemon=True) for f in (read_out, read_err)]
    for reader in readers:
        reader.start()
    try:
        code = process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()
        code = None
    for reader in readers:
        reader.join(timeout=10)
    return code, lines, "\n".join(errors)


def show(title, lines, errors):
    print(f"--- {title}: stdout")
    for at, line in lines:
        print(f"  {at:6.2f}s  {line}")
    print(f"--- {title}: stderr")
    for line in errors.splitlines():
        print(f"  {line}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    exe = "ember-editor.exe" if sys.platform == "win32" else "ember-editor"
    parser.add_argument("--editor", default=os.path.join("target", "debug", exe))
    parser.add_argument("--player", help="also check this ember-player's window")
    parser.add_argument("--out", default=os.path.join("target", "rig", "window"))
    parser.add_argument(
        "--screen",
        choices=["must", "try", "off"],
        default="must" if sys.platform.startswith("linux") else "try",
        help="screenshots of the screen: must show the game, are only reported, or are not taken",
    )
    parser.add_argument("--min-frames", type=int, default=30)
    parser.add_argument(
        "--max-rate",
        type=int,
        default=0,
        help="fail when the window runs more frames a second than this (0: any rate). "
        "For a display that paces nothing, where the window's loop must",
    )
    parser.add_argument(
        "--min-rate",
        type=int,
        default=0,
        help="fail when the window runs fewer frames a second than this (0: any rate). "
        "For a display that paces its frames, which the window's loop must leave alone",
    )
    args = parser.parse_args()

    if not os.path.exists(args.editor):
        print(f"window-check: no editor at {args.editor} (cargo build -p ember-editor)")
        return 2
    if args.player and not os.path.exists(args.player):
        print(f"window-check: no player at {args.player} (cargo build -p ember-player)")
        return 2
    shutil.rmtree(args.out, ignore_errors=True)
    os.makedirs(args.out)
    failures, notes = [], []

    # 1. The pictures to hold the window to, drawn off screen.
    expected_dir = os.path.join(args.out, "expected")
    frames = ",".join(str(f) for f in PHASE_FRAMES)
    code, lines, errors = run_game(
        [args.editor, "play", GAME, "--frames", str(PHASE_FRAMES[-1]), "--snap", frames]
        + ["--backend", "wgpu", "-o", expected_dir]
    )
    show("off screen", lines, errors)
    if code != 0:
        print(f"window-check: the off-screen run ended with {code}, there is nothing to compare with")
        return 2
    # The editor says where each went: `[30] snap: <path>`.
    snaps = [line.split(" snap: ", 1)[1] for _, line in lines if "] snap: " in line]
    if len(snaps) != len(PHASE_FRAMES):
        print(f"window-check: the off-screen run saved {len(snaps)} pictures, not {len(PHASE_FRAMES)}")
        return 2
    expected = []
    for phase, path in enumerate(snaps):
        picture = pictures.read_picture(path)
        wrong = pictures.looks_like_phase(picture, phase)
        if wrong:
            print(f"window-check: the off-screen picture of phase {phase} is not the scene: {wrong}")
            return 2
        expected.append(picture)

    # 2. The window, ending by itself, with screenshots taken meanwhile.
    shots = None
    if args.screen != "off":
        shots = Screenshots(os.path.join(args.out, "screen"))
        if not shots.start():
            message = f"no screenshot could be taken: {shots.error}"
            (failures if args.screen == "must" else notes).append(message)
            shots = None
    code, lines, errors = run_game([args.editor, "play", GAME, "--window", "--backend", "wgpu"])
    if shots is not None:
        shots.stop()
    show("window", lines, errors)
    # What the game printed comes as `print: <line>`.
    lines = [(at, line[7:]) for at, line in lines if line.startswith("print: ")]
    said = {line: at for at, line in lines}
    if code is None:
        failures.append("the window did not end by itself within two minutes (killed)")
    elif code != 0:
        failures.append(f"the windowed run ended with exit code {code}, not 0")
    if "windowcheck: ready 640 360" not in said:
        failures.append("the game did not print `windowcheck: ready 640 360`")
    phases = [line for _, line in lines if line.startswith("windowcheck: phase ")]
    if [p.split()[2] for p in phases] != ["0", "1", "2", "3"]:
        failures.append(f"the game did not go through phases 0 to 3 in order: {phases}")
    done = [line for _, line in lines if line.startswith("windowcheck: done frames=")]
    ran = int(done[0].split("=")[1]) if done else 0
    if not done:
        failures.append("the game did not print `windowcheck: done`")
    elif ran < args.min_frames:
        failures.append(f"the window ran {ran} frames, fewer than {args.min_frames}")
    if phases and done:
        seconds = said[done[0]] - said[phases[0]]
        rate = ran / max(seconds, 0.01)
        notes.append(f"the window ran {ran} frames in {seconds:.1f} s ({rate:.0f} a second)")
        if args.min_rate and rate < args.min_rate:
            failures.append(
                f"the window ran {rate:.0f} frames a second, fewer than {args.min_rate}: something holds it back"
            )
        if args.max_rate and rate > args.max_rate:
            failures.append(
                f"the window ran {rate:.0f} frames a second, more than {args.max_rate}: nothing paces it"
            )
        # Four phases of 1.5 s by the game's own clock.
        if not 4.5 <= seconds <= 60:
            failures.append(f"the four phases took {seconds:.1f} s, not about 6")
    for line in errors.splitlines():
        if line.startswith("error:") or "panicked" in line:
            failures.append(f"the windowed run said: {line}")

    # 3. What the window's own surface holds.
    surface = os.path.abspath(os.path.join(args.out, "surface.png"))
    env = dict(os.environ, EMBER_SCREENSHOT=surface, EMBER_SCREENSHOT_FRAME="5")
    code, lines, errors = run_game([args.editor, "play", GAME, "--window", "--backend", "wgpu"], env)
    show("window, surface read back", lines, errors)
    if code != 0:
        failures.append(f"the surface run ended with exit code {code}, not 0")
    if not os.path.exists(surface):
        failures.append("the window's surface could not be read back (no picture was saved)")
    else:
        differs = pictures.same_picture(pictures.read_picture(surface), expected[0])
        if differs:
            failures.append(f"the window's surface is not the off-screen picture: {differs}")
        else:
            notes.append("the window's surface holds the off-screen picture")

    # 4. No window system: the tool must fail, not end as a game that
    # ran. Only Linux can be asked for a window with no display.
    if sys.platform.startswith("linux"):
        env = {k: v for k, v in os.environ.items() if k not in NO_DISPLAY}
        code, lines, errors = run_game([args.editor, "play", GAME, "--window", "--backend", "wgpu"], env)
        show("window, no display", lines, errors)
        if code != 1:
            failures.append(f"with no display the tool ended with exit code {code}, not 1")
        elif "no window system" not in errors:
            failures.append("with no display the tool did not say there is no window system")
        elif any(line.startswith("print: windowcheck:") for _, line in lines):
            failures.append("with no display the game ran all the same")
        else:
            notes.append("with no display the tool says so and ends with exit code 1")

    # 5. The player opens the same window by itself: no `--backend`.
    if args.player:
        surface = os.path.abspath(os.path.join(args.out, "player.png"))
        env = dict(os.environ, EMBER_SCREENSHOT=surface, EMBER_SCREENSHOT_FRAME="5")
        code, lines, errors = run_game([args.player, GAME], env)
        show("player, surface read back", lines, errors)
        if code != 0:
            failures.append(f"the player ended with exit code {code}, not 0")
        if not os.path.exists(surface):
            failures.append("the player saved no picture of its window")
        else:
            differs = pictures.same_picture(pictures.read_picture(surface), expected[0])
            if differs:
                failures.append(f"the player's window is not the off-screen picture: {differs}")
            else:
                notes.append("the player's window holds the off-screen picture")
        if sys.platform.startswith("linux"):
            env = {k: v for k, v in os.environ.items() if k not in NO_DISPLAY}
            code, lines, errors = run_game([args.player, GAME], env)
            show("player, no display", lines, errors)
            if code != 1 or "no window system" not in errors:
                failures.append(f"with no display the player ended with exit code {code}: {errors.strip()}")
            else:
                notes.append("with no display the player says so and ends with exit code 1")

    # 6. The editor's own window, on a copy of the game (it may write in
    # a project it opens) and with a home of its own.
    copy, home = (os.path.abspath(os.path.join(args.out, d)) for d in ("editor-game", "editor-home"))
    shutil.copytree(GAME, copy)
    os.makedirs(home)
    surface = os.path.abspath(os.path.join(args.out, "editor.png"))
    env = dict(os.environ, EMBER_SCREENSHOT=surface, EMBER_EDITOR_HOME=home)
    code, lines, errors = run_game([args.editor, copy], env)
    show("the editor, surface read back", lines, errors)
    if code != 0:
        failures.append(f"the editor ended with exit code {code}, not 0")
    if not os.path.exists(surface):
        failures.append("the editor saved no picture of its window")
    else:
        width, height, pixels = pictures.read_picture(surface)[:3]
        # Its panels, icons and smooth text are hundreds of colours; a
        # window that drew nothing is one.
        colours = len({bytes(pixels[i : i + 3]) for i in range(0, len(pixels), 3)})
        if width < 640 or height < 360 or colours < 100:
            failures.append(f"the editor's window shows no editor: {width}x{height}, {colours} colours")
        else:
            notes.append(f"the editor draws in its window: {width}x{height}, {colours} colours")

    # 7. What the screen showed.
    seen = {}
    if shots is not None:
        garbled = 0
        for path in shots.files():
            try:
                screen = pictures.read_picture(path)
            except (ValueError, OSError, IndexError, struct.error) as e:
                print(f"  {os.path.basename(path)}: unreadable ({e})")
                os.remove(path)
                continue
            what, detail = pictures.which_phase(screen, expected)
            print(f"  {os.path.basename(path)}: {screen[0]}x{screen[1]} {what} {detail}")
            if what == "phase":
                seen[detail] = seen.get(detail, 0) + 1
            elif what == "garbled":
                garbled += 1
            # Kept as PNG, for the job's artifact.
            pictures.write_png(os.path.splitext(path)[0] + ".png", screen)
            os.remove(path)
        count = sum(seen.values())
        notes.append(
            f"{count} screenshots show the game, in phases {sorted(seen)}; "
            f"{garbled} show its frame with something else inside"
        )
        if count < 3 or len(seen) < 2:
            message = (
                f"the screen showed the game in {count} screenshots and {len(seen)} phases "
                "(at least 3 and 2 are wanted)"
            )
            (failures if args.screen == "must" else notes).append(message)

    print()
    for note in notes:
        print(f"window-check: {note}")
    for failure in failures:
        print(f"window-check: FAILED: {failure}")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as file:
            file.write(f"### Window check ({sys.platform})\n\n")
            for note in notes:
                file.write(f"- {note}\n")
            for failure in failures:
                file.write(f"- **failed**: {failure}\n")
            file.write("\n")
    if failures:
        return 1
    print("window-check: passed")
    return 0

if __name__ == "__main__":
    sys.exit(main())
