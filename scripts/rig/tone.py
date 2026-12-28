"""The tone of the sound check (docs/guides/untouched-platforms.md):
make it, and judge a recording of it. Python's own library only.

The tone is half a second of a 1000 Hz sine at half of full scale. A
recording passes when it holds that tone once, at that pitch and level
on both sides, clean, not clipped, with silence around it.

    python3 scripts/rig/tone.py                  # test the judge itself
    python3 scripts/rig/tone.py --make tone.wav  # write the tone
"""

import math
import struct
import sys
import wave

RATE = 48000
PITCH = 1000.0
LEVEL = 0.5
SECONDS = 0.5
# The first and last 5 ms rise and fall, so the tone starts with no click.
EDGE = 0.005


def tone_samples(rate=RATE, pitch=PITCH, level=LEVEL, seconds=SECONDS):
    count = int(rate * seconds)
    edge = int(rate * EDGE)
    out = []
    for n in range(count):
        gain = min(1.0, n / edge, (count - 1 - n) / edge)
        out.append(level * gain * math.sin(2 * math.pi * pitch * n / rate))
    return out


def make(path):
    """The tone as a 16-bit mono WAV file, the same bytes every time."""
    samples = tone_samples()
    with wave.open(path, "wb") as file:
        file.setnchannels(1)
        file.setsampwidth(2)
        file.setframerate(RATE)
        file.writeframes(struct.pack(f"<{len(samples)}h", *(round(s * 32767) for s in samples)))


def from_s16(data, channels=2):
    """Raw 16-bit little-endian frames as two lists, left and right,
    from -1 to 1."""
    count = len(data) // 2
    values = struct.unpack(f"<{count}h", data[: count * 2])
    if channels == 1:
        side = [v / 32768 for v in values]
        return side, side
    return [v / 32768 for v in values[0::channels]], [v / 32768 for v in values[1::channels]]


def read_wav(path):
    with wave.open(path, "rb") as file:
        if file.getsampwidth() != 2:
            raise ValueError("not a 16-bit WAV file")
        left, right = from_s16(file.readframes(file.getnframes()), file.getnchannels())
        return left, right, file.getframerate()


def _rms(samples):
    return math.sqrt(sum(s * s for s in samples) / len(samples)) if samples else 0.0


def _strength(samples, pitch, rate):
    """How strong `pitch` is in `samples`: the height of a sine of that
    pitch that fits them best."""
    turn = 2 * math.pi * pitch / rate
    real = sum(s * math.cos(turn * n) for n, s in enumerate(samples))
    imag = sum(s * math.sin(turn * n) for n, s in enumerate(samples))
    return 2 * math.hypot(real, imag) / len(samples)


def _pitch(samples, rate):
    """The pitch of a clean tone, from where it crosses zero going up."""
    crossings = []
    for n in range(1, len(samples)):
        a, b = samples[n - 1], samples[n]
        if a < 0 <= b:
            crossings.append(n - 1 + a / (a - b))
    if len(crossings) < 2:
        return 0.0
    return (len(crossings) - 1) * rate / (crossings[-1] - crossings[0])


def judge(left, right, rate, pitch=PITCH, level=LEVEL, seconds=SECONDS):
    """What is wrong with a recording, and what was measured:
    `(failures, notes)`, both lists of sentences."""
    failures, notes = [], []
    count = min(len(left), len(right))
    mono = [(left[n] + right[n]) / 2 for n in range(count)]
    block = max(1, rate // 100)  # 10 ms
    loudness = [_rms(mono[at : at + block]) for at in range(0, count - block + 1, block)]
    peak = max((max(abs(left[n]), abs(right[n])) for n in range(count)), default=0.0)
    notes.append(f"{count / rate:.2f} s recorded at {rate} Hz, loudest sample {peak:.3f}")
    loud = [i for i, v in enumerate(loudness) if v > 0.02]
    if not loud:
        most = max(loudness, default=0.0)
        failures.append(f"silence: no 10 ms of the recording is louder than {most:.4f}")
        return failures, notes
    first, last = loud[0], loud[-1]
    length = (last - first + 1) * block / rate
    notes.append(f"sound from {first * block / rate:.2f} s for {length:.2f} s")
    if not seconds * 0.8 <= length <= seconds * 1.2:
        failures.append(f"the sound lasts {length:.2f} s, not about {seconds} s")
    gaps = [i for i in range(first + 2, last - 1) if loudness[i] < 0.5 * level / math.sqrt(2)]
    if gaps:
        failures.append(f"the sound drops out {len(gaps)} times, first at {gaps[0] * block / rate:.2f} s")
    # The middle of the sound, away from its edges.
    span = (last - first + 1) * block
    start, end = first * block + span // 5, first * block + span * 4 // 5
    middle = mono[start:end]
    heard = _pitch(middle, rate)
    notes.append(f"pitch {heard:.1f} Hz")
    if abs(heard - pitch) > pitch * 0.01:
        failures.append(f"the pitch is {heard:.1f} Hz, not {pitch:.0f} Hz")
    for name, side in (("left", left), ("right", right)):
        height = _strength(side[start:end], pitch, rate)
        notes.append(f"{name}: {pitch:.0f} Hz at {height:.3f} of full scale")
        if abs(height - level) > level * 0.1:
            failures.append(f"on the {name}, {pitch:.0f} Hz is at {height:.3f} of full scale, not {level}")
    height, total = _strength(middle, pitch, rate), _rms(middle)
    clean = (height * height / 2) / (total * total) if total else 0.0
    notes.append(f"{clean:.1%} of the sound is the tone")
    if clean < 0.97:
        failures.append(f"only {clean:.1%} of the sound is the {pitch:.0f} Hz tone: the rest is noise")
    if peak >= 0.999:
        failures.append("the recording is clipped: a sample is at full scale")
    elif peak > level * 1.15:
        failures.append(f"the loudest sample is {peak:.3f}, above the tone's {level}")
    around = loudness[: max(0, first - 5)] + loudness[last + 6 :]
    if around and max(around) > 0.01:
        failures.append(f"it is not silent around the tone ({max(around):.3f} at the loudest)")
    return failures, notes


def self_test():
    """The judge against recordings made here: it must pass the tone
    and refuse silence, a wrong pitch, a wrong level, a clipped, a
    broken, a noisy and a one-sided one."""
    import os
    import random
    import tempfile

    quiet = [0.0] * RATE

    def recording(tone, right=None):
        left = quiet + tone + quiet
        return left, (quiet + right + quiet if right is not None else left)

    good = tone_samples()
    failures, notes = judge(*recording(good), RATE)
    assert not failures, failures
    assert judge(quiet * 2, quiet * 2, RATE)[0], "silence passed"
    refused = {
        "a wrong pitch": recording(tone_samples(pitch=1060.0)),
        "half the level": recording(tone_samples(level=0.25)),
        "clipped": recording([max(-1.0, min(1.0, s * 4)) for s in good]),
        "a hole in it": recording(good[:9000] + [0.0] * 2400 + good[11400:]),
        "one side only": recording(good, [0.0] * len(good)),
        "twice as long": recording(tone_samples(seconds=1.0)),
    }
    rng = random.Random(1)
    refused["noise"] = recording([s + rng.uniform(-0.2, 0.2) for s in good])
    # Played at the wrong rate: a device opened at 44100 fed 48000.
    refused["the wrong rate"] = recording(tone_samples(pitch=PITCH * 48000 / 44100))
    for what, (left, right) in refused.items():
        assert judge(left, right, RATE)[0], f"{what} passed"
    # At another device's rate the same tone still passes.
    left, right = recording(tone_samples(rate=44100))
    assert not judge(left[: 44100 * 3], right[: 44100 * 3], 44100)[0]
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, "tone.wav")
        make(path)
        left, right, rate = read_wav(path)
        assert rate == RATE and len(left) == int(RATE * SECONDS)
        assert not judge(*recording(left), rate)[0]
    print("tone: the judge passes the tone and refuses the nine broken recordings")


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] == "--make":
        make(sys.argv[2])
    else:
        self_test()
