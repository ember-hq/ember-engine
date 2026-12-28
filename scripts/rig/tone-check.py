#!/usr/bin/env python3
"""The sound check (docs/guides/untouched-platforms.md): do the samples
the engine mixes reach a sound device on Linux, at the right pitch and
level?

The machine needs no sound card: PulseAudio runs with a "null sink", a
device that plays to nobody at the pace of a real one, and ALSA's
default device (the one the engine opens, through cpal) is sent to it.
This script records what the sink was given (`parec` on its monitor)
while crates/ember-player/tonecheck plays its tone in a real window,
then judges the recording (scripts/rig/tone.py).

Exit code 0 when the tone was recorded as it should sound, 1 when it
was not, 2 when the check itself could not run.

    python3 scripts/rig/tone-check.py [--editor target/debug/ember-editor]
        [--out target/rig/tone] [--sink ember_rig]
"""

import argparse
import os
import shutil
import signal
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import tone  # noqa: E402

GAME = "crates/ember-player/tonecheck"
RATE = 48000


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--editor", default=os.path.join("target", "debug", "ember-editor"))
    parser.add_argument("--out", default=os.path.join("target", "rig", "tone"))
    parser.add_argument("--sink", default="ember_rig", help="the PulseAudio sink to record")
    args = parser.parse_args()
    if not sys.platform.startswith("linux"):
        print("tone-check: Linux only: it records a PulseAudio null sink")
        return 2
    if not os.path.exists(args.editor):
        print(f"tone-check: no editor at {args.editor} (cargo build -p ember-editor)")
        return 2
    if shutil.which("parec") is None:
        print("tone-check: no parec (PulseAudio's recorder) on this machine")
        return 2
    shutil.rmtree(args.out, ignore_errors=True)
    os.makedirs(args.out)

    # The file the game plays is the tone the judge expects.
    made = os.path.join(args.out, "expected.wav")
    tone.make(made)
    with open(made, "rb") as a, open(os.path.join(GAME, "sounds", "tone.wav"), "rb") as b:
        if a.read() != b.read():
            print("tone-check: sounds/tone.wav is not what scripts/rig/tone.py --make writes")
            return 2

    raw = os.path.join(args.out, "recorded.raw")
    with open(raw, "wb") as file:
        recorder = subprocess.Popen(
            ["parec", f"--device={args.sink}.monitor", "--format=s16le", f"--rate={RATE}"]
            + ["--channels=2", "--raw"],
            stdout=file,
            stderr=subprocess.PIPE,
        )
        time.sleep(1.0)
        if recorder.poll() is not None:
            print(f"tone-check: the recorder did not start: {recorder.stderr.read().decode().strip()}")
            return 2
        started = time.time()
        try:
            game = subprocess.run(
                [args.editor, "play", GAME, "--window", "--backend", "wgpu"],
                capture_output=True,
                text=True,
                timeout=120,
            )
            code, said, errors = game.returncode, game.stdout, game.stderr
        except subprocess.TimeoutExpired as e:
            code, said, errors = None, (e.stdout or b"").decode(), (e.stderr or b"").decode()
        took = time.time() - started
        # What is still on its way through the sound server.
        time.sleep(1.0)
        recorder.send_signal(signal.SIGINT)
        try:
            recorder.wait(timeout=10)
        except subprocess.TimeoutExpired:
            recorder.kill()

    print("--- the game: stdout")
    print(said)
    print("--- the game: stderr")
    print(errors)
    failures = []
    if code is None:
        failures.append("the game did not end by itself within two minutes")
    elif code != 0:
        failures.append(f"the game ended with exit code {code}, not 0")
    for line in ("tonecheck: ready", "tonecheck: played", "tonecheck: done"):
        if f"print: {line}" not in said:
            failures.append(f"the game did not print `{line}`")

    with open(raw, "rb") as file:
        left, right = tone.from_s16(file.read())
    # Kept as a WAV file, to listen to: the job's artifact.
    with tone.wave.open(os.path.join(args.out, "recorded.wav"), "wb") as file:
        file.setnchannels(2)
        file.setsampwidth(2)
        file.setframerate(RATE)
        with open(raw, "rb") as data:
            file.writeframes(data.read())
    os.remove(raw)
    wrong, notes = tone.judge(left, right, RATE)
    failures += wrong
    notes.append(f"the game ran {took:.1f} s")

    print()
    for note in notes:
        print(f"tone-check: {note}")
    for failure in failures:
        print(f"tone-check: FAILED: {failure}")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as file:
            file.write("### Sound check\n\n")
            for note in notes:
                file.write(f"- {note}\n")
            for failure in failures:
                file.write(f"- **failed**: {failure}\n")
            file.write("\n")
    if failures:
        return 1
    print("tone-check: passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
