#!/usr/bin/env python3
"""The gamepad check (docs/guides/untouched-platforms.md): does the
engine see a gamepad on Linux, all the way to a game's script?

A pad is made through /dev/uinput (scripts/rig/uinput_pad.py: to the
system, an Xbox 360 pad), and crates/ember-player/padcheck is played in
a real window with ember-editor. The pad's buttons, sticks, triggers
and d-pad are moved one at a time, and after each the game must print
what a script reads of it. The pad is there before the game starts,
then pulled out, and a second one is plugged in while it runs.

Exit code 0 when the game said all of it, 1 when it did not, 2 when
this machine does not let a pad be made (the reason is printed).

    python3 scripts/rig/pad-check.py [--editor target/debug/ember-editor]
"""

import argparse
import os
import queue
import subprocess
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import uinput_pad as u  # noqa: E402

GAME = "crates/ember-player/padcheck"

# What is done to the pad, and what the game must then print, in order.
STEPS = [
    ("A down", lambda p: p.key(u.BTN_A, 1), ["pressed South", "action jump"]),
    ("A up", lambda p: p.key(u.BTN_A, 0), ["released South"]),
    ("B down", lambda p: p.key(u.BTN_B, 1), ["pressed East"]),
    ("B up", lambda p: p.key(u.BTN_B, 0), ["released East"]),
    ("X down", lambda p: p.key(u.BTN_X, 1), ["pressed West"]),
    ("X up", lambda p: p.key(u.BTN_X, 0), ["released West"]),
    ("Y down", lambda p: p.key(u.BTN_Y, 1), ["pressed North"]),
    ("Y up", lambda p: p.key(u.BTN_Y, 0), ["released North"]),
    ("left bumper down", lambda p: p.key(u.BTN_TL, 1), ["pressed LeftBumper"]),
    ("left bumper up", lambda p: p.key(u.BTN_TL, 0), ["released LeftBumper"]),
    ("left stick right", lambda p: p.axis(u.ABS_X, 32767), ["stick left 1.0 0.0"]),
    ("left stick let go", lambda p: p.axis(u.ABS_X, 0), ["stick left 0.0 0.0"]),
    ("left stick down", lambda p: p.axis(u.ABS_Y, 32767), ["stick left 0.0 1.0"]),
    ("left stick let go", lambda p: p.axis(u.ABS_Y, 0), ["stick left 0.0 0.0"]),
    ("right stick left", lambda p: p.axis(u.ABS_RX, -32768), ["stick right -1.0 0.0"]),
    ("right stick let go", lambda p: p.axis(u.ABS_RX, 0), ["stick right 0.0 0.0"]),
    ("right trigger pulled", lambda p: p.axis(u.ABS_RZ, 255), ["trigger right 1.0"]),
    ("right trigger let go", lambda p: p.axis(u.ABS_RZ, 0), ["trigger right 0.0"]),
    ("left trigger pulled", lambda p: p.axis(u.ABS_Z, 255), ["trigger left 1.0"]),
    ("left trigger let go", lambda p: p.axis(u.ABS_Z, 0), ["trigger left 0.0"]),
    ("d-pad right", lambda p: p.axis(u.ABS_HAT0X, 1), ["pressed DPadRight"]),
    ("d-pad let go", lambda p: p.axis(u.ABS_HAT0X, 0), ["released DPadRight"]),
    ("d-pad up", lambda p: p.axis(u.ABS_HAT0Y, -1), ["pressed DPadUp"]),
    ("d-pad let go", lambda p: p.axis(u.ABS_HAT0Y, 0), ["released DPadUp"]),
]


class Game:
    """The game, running, and what it prints as it comes."""

    def __init__(self, command):
        self.started = time.time()
        self.process = subprocess.Popen(
            command,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        self.lines = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            line = line.rstrip("\r\n")
            print(f"  {time.time() - self.started:6.2f}s  {line}", flush=True)
            self.lines.put(line)

    def wait_for(self, start, seconds):
        """The next line the game prints that starts with `padcheck: `
        and `start`, or `None` when none comes in time. Lines before it
        are passed over: a pulled trigger is also a button."""
        wanted = "print: padcheck: " + start
        until = time.time() + seconds
        while True:
            try:
                line = self.lines.get(timeout=max(0.01, until - time.time()))
            except queue.Empty:
                return None
            if line.startswith(wanted):
                return line[len("print: padcheck: ") :]
            if time.time() > until:
                return None


def tell_about(pad):
    """What the system says of the pad, for when the game does not see it."""
    where = pad.where()
    print(f"--- the pad is {where}")
    for command in (
        ["ls", "-l", "/dev/input"],
        ["udevadm", "info", "--query=property", "--path", where],
        ["sh", "-c", f"for e in {where}/event*; do udevadm info --query=property --path $e; done"],
    ):
        done = subprocess.run(command, capture_output=True, text=True)
        print(f"--- {' '.join(command)}\n{done.stdout}{done.stderr}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--editor", default=os.path.join("target", "debug", "ember-editor"))
    parser.add_argument(
        "--no-pad",
        action="store_true",
        help="make no pad: the check must then fail (CI runs this to test the check itself)",
    )
    args = parser.parse_args()
    if not sys.platform.startswith("linux"):
        print("pad-check: Linux only: a pad is made through /dev/uinput")
        return 2
    if not os.path.exists(args.editor):
        print(f"pad-check: no editor at {args.editor} (cargo build -p ember-editor)")
        return 2
    pad = None
    try:
        # Opened even for --no-pad: that run must fail for the missing
        # pad, not for a machine that lets none be made.
        probe = u.Pad()
        if args.no_pad:
            probe.close()
        else:
            pad = probe
    except OSError as e:
        print(f"pad-check: this machine lets no pad be made through /dev/uinput: {e}")
        return 2
    # The system's device manager names the new device and sets who may
    # read it; the engine finds a pad through it.
    subprocess.run(["udevadm", "settle", "--timeout=10"])
    time.sleep(0.5)

    failures = []
    game = Game([args.editor, "play", GAME, "--window", "--backend", "wgpu"])
    try:
        if game.wait_for("ready", 60) is None:
            failures.append("the game did not start")
        seen = game.wait_for("pads 1", 5 if args.no_pad else 15)
        if seen is None:
            failures.append("the game did not see the pad that was plugged in before it started")
            if pad is not None:
                tell_about(pad)
        else:
            print(f"pad-check: the game calls the pad: {seen[len('pads 1 '):]}")
            for what, act, wanted in STEPS:
                act(pad)
                for line in wanted:
                    if game.wait_for(line, 5) is None:
                        failures.append(f"after {what}, the game did not print `{line}`")
            pad.close()
            pad = None
            if game.wait_for("pads 0", 15) is None:
                failures.append("the game did not see the pad pulled out")
            pad = u.Pad()
            if game.wait_for("pads 1", 15) is None:
                failures.append("the game did not see a pad plugged in while it ran")
                tell_about(pad)
            pad.key(u.BTN_START, 1)
            if game.wait_for("pressed Start", 5) is None:
                failures.append("the game did not see Start on the second pad")
            pad.key(u.BTN_START, 0)
        # Start ends the game.
        try:
            code = game.process.wait(timeout=15 if seen else 0.1)
            if code != 0:
                failures.append(f"the game ended with exit code {code}, not 0")
        except subprocess.TimeoutExpired:
            if not failures:
                failures.append("the game did not end after Start")
    finally:
        if game.process.poll() is None:
            game.process.kill()
        if pad is not None:
            pad.close()

    print()
    for failure in failures:
        print(f"pad-check: FAILED: {failure}")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as file:
            file.write("### Gamepad check\n\n")
            if not failures:
                file.write(f"- a virtual Xbox 360 pad was seen: {len(STEPS)} moves, pulled out, plugged back in\n")
            for failure in failures:
                file.write(f"- **failed**: {failure}\n")
            file.write("\n")
    if failures:
        return 1
    print(f"pad-check: passed ({len(STEPS)} moves, the pad pulled out and one plugged in)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
