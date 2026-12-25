"""Synthesizes the chat sounds into public/sounds/chat-<id>.wav: one short, pleasant sound per chat
color or person, each on its own instrument so you can tell them apart without looking.

Every sound is made here from sine waves, plucked strings and filtered noise. Nothing is sampled, so
there is no license to follow. 44.1 kHz mono 16-bit, all brought to the same loudness, no clicks.
public/sounds/catalog.json lists them by name. Run it from the repo folder:
    python scripts/make_chat_sounds.py
"""
import os
import wave

os.environ.setdefault("OPENBLAS_NUM_THREADS", "2")
import numpy as np  # noqa: E402

SR = 44100
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "public", "sounds")
LOUDNESS = 0.085  # RMS over the loudest 300 ms
PEAK = 0.6
RELEASE = 0.03


def hz(note: str) -> float:
    """"A4" is 440, "C#5" one semitone above C5."""
    step = {"C": -9, "D": -7, "E": -5, "F": -4, "G": -2, "A": 0, "B": 2}[note[0]]
    return 440.0 * 2 ** ((step + note.count("#") + 12 * (int(note[-1]) - 4)) / 12)


def clock(dur: float) -> np.ndarray:
    return np.arange(int(SR * dur)) / SR


def partials(freq: float, dur: float, table: list, attack: float = 0.004) -> np.ndarray:
    """A struck sound: (multiple of the pitch, amplitude, decay per second) for each partial."""
    t = clock(dur)
    sig = sum(a * np.sin(2 * np.pi * freq * m * t) * np.exp(-d * t) for m, a, d in table if freq * m < SR / 2)
    return sig * np.minimum(1.0, t / attack)


def struck(*table, attack: float = 0.004):
    return lambda f, d: partials(f, d, list(table), attack)


def pluck(bright: float, damp: float):
    """A plucked string (Karplus-Strong): a noise burst going round a loop as long as the pitch."""

    def make(freq: float, dur: float) -> np.ndarray:
        # The averaging adds half a sample to every round, and a loop is a whole number of samples, so
        # the string is made at the nearest pitch and then stretched to the exact one.
        n = round(SR / freq - 0.5)
        stretch = freq * (n + 0.5) / SR
        loop = np.random.default_rng(int(freq * 10)).uniform(-1, 1, n)
        for _ in range(int((1 - bright) * 8) + 1):
            loop = (loop + np.roll(loop, 1)) / 2
        out = np.empty(int(SR * dur * stretch) + 2)
        for i in range(0, len(out), n):
            chunk = min(n, len(out) - i)
            out[i:i + chunk] = loop[:chunk]
            loop = damp * (loop + np.roll(loop, 1)) / 2
        out = np.interp(np.arange(int(SR * dur)) * stretch, np.arange(len(out)), out)
        return out - out.mean()

    return make


def vibe(f: float, d: float) -> np.ndarray:
    t = clock(d)
    return partials(f, d, [(1, 1, 2.4), (4, 0.18, 7), (10, 0.03, 18)]) * (1 + 0.22 * np.sin(2 * np.pi * 5.2 * t))


def keys(f: float, d: float) -> np.ndarray:
    """A soft electric piano: one sine bending another."""
    t = clock(d)
    return np.sin(2 * np.pi * f * t + 1.1 * np.exp(-6 * t) * np.sin(2 * np.pi * f * 2 * t)) * np.exp(-3.0 * t) * np.minimum(1, t / 0.006)


def breath(f: float, d: float) -> np.ndarray:
    """A soft flute: swells in, a little vibrato, a little air."""
    t = clock(d)
    env = np.minimum(1, t / 0.06) * np.minimum(1, (d - t) / 0.18)
    air = np.convolve(np.random.default_rng(3).normal(0, 1, len(t)), np.ones(24) / 24, "same")
    phase = 2 * np.pi * f * t - (f * 0.004 / 5) * np.cos(2 * np.pi * 5 * t) * np.minimum(1, t / 0.3) * 2 * np.pi
    return env * (np.sin(phase) + 0.16 * np.sin(2 * phase) + 0.05 * np.sin(3 * phase) + 0.10 * air)


def pad(f: float, d: float) -> np.ndarray:
    """A warm swell: three slightly detuned voices."""
    t = clock(d)
    env = np.minimum(1, t / 0.18) * np.exp(-2.0 * np.maximum(0, t - 0.25))
    return env * sum(np.sin(2 * np.pi * f * k * t) + 0.3 * np.sin(4 * np.pi * f * k * t) for k in (0.997, 1.0, 1.003))


def glide(up: float, fall: float):
    """A note that slides from `up` times its pitch, as a drop of water or a bird does."""

    def make(f: float, d: float) -> np.ndarray:
        t = clock(d)
        freq = f * (1 + (up - 1) * np.exp(-t / 0.03))
        return np.sin(2 * np.pi * np.cumsum(freq) / SR) * np.exp(-fall * t) * np.minimum(1, t / 0.004)

    return make


def chirp(f: float, d: float) -> np.ndarray:
    t = clock(d)
    freq = f * (1 + 0.28 * np.sin(np.pi * t / d))
    return np.sin(2 * np.pi * np.cumsum(freq) / SR) * np.sin(np.pi * t / d) ** 1.5


def hoot(f: float, d: float) -> np.ndarray:
    t = clock(d)
    freq = f * (1 - 0.05 * t / d)
    p = 2 * np.pi * np.cumsum(freq) / SR
    return (np.sin(p) + 0.12 * np.sin(2 * p)) * np.sin(np.pi * t / d) ** 0.8


def pixel(f: float, d: float) -> np.ndarray:
    """A rounded square wave, like an old handheld game."""
    t = clock(d)
    return sum(np.sin(2 * np.pi * f * k * t) / k ** 1.5 for k in (1, 3, 5)) * np.exp(-6 * t) * np.minimum(1, t / 0.004)


music_box = struck((1, 1, 4.5), (3.0, 0.22, 9), (6.2, 0.10, 16))
kalimba = struck((1, 1, 5.0), (5.4, 0.20, 22), (2, 0.10, 8))
celesta = struck((1, 1, 3.6), (4, 0.28, 8), (2, 0.12, 5))
steel = struck((1, 1, 4.0), (2, 0.55, 5), (3, 0.22, 8), (4.1, 0.10, 11), attack=0.008)
bowl = struck((1, 1, 1.5), (1.004, 0.8, 1.5), (2.71, 0.35, 2.4), (5.2, 0.10, 4.5), attack=0.03)
crystal = struck((1, 1, 2.6), (2.32, 0.30, 4), (4.25, 0.12, 7))
wood = struck((1, 1, 26), (2.6, 0.35, 45))
tube = struck((1, 1, 2.6), (2.76, 0.45, 4), (5.4, 0.18, 7))
gong = struck((1, 1, 2.0), (1.48, 0.55, 2.8), (2.09, 0.4, 3.6), (2.95, 0.2, 5), attack=0.02)
harp, pizz, guitar = pluck(0.75, 0.996), pluck(0.3, 0.965), pluck(0.5, 0.992)


def run(notes: str, gap: float, length: float, fade: float = 1.0) -> list:
    """Notes one after another, `gap` apart, each `fade` times as loud as the one before."""
    return [(i * gap, hz(n), length, fade ** i) for i, n in enumerate(notes.split())]


def together(notes: str, length: float) -> list:
    return [(i * 0.012, hz(n), length, 1.0) for i, n in enumerate(notes.split())]


# id: (instrument, notes as (start s, frequency Hz, length s, relative amplitude))
SOUNDS = {
    "music-box": (music_box, run("E6 G6 C7", 0.13, 0.95)),
    "kalimba": (kalimba, run("G4 D5 B4 G5", 0.11, 0.9)),
    "harp": (harp, run("C5 E5 G5 C6 E6", 0.075, 1.2)),
    "vibraphone": (vibe, run("F4 A4 E5", 0.15, 1.3)),
    "celesta": (celesta, run("A5 E6", 0.15, 1.2)),
    "steel-drum": (steel, run("D5 A5 F#5", 0.14, 0.9)),
    "singing-bowl": (bowl, [(0, 294.0, 1.9, 1.0)]),
    "crystal": (crystal, run("B5 F#6 D#6", 0.12, 1.2, 0.85)),
    "wind-chimes": (tube, [(0, 1318.5, 1.0, 1), (0.11, 1760.0, 1.0, 0.7), (0.19, 1567.9, 1.0, 0.8), (0.36, 2093.0, 1.0, 0.5), (0.5, 1174.7, 1.0, 0.6)]),
    "temple-gong": (gong, [(0, 196.0, 1.8, 1.0)]),
    "wood-blocks": (wood, [(0, 780.0, 0.2, 1), (0.13, 1040.0, 0.2, 0.9), (0.26, 780.0, 0.2, 0.7)]),
    "raindrops": (glide(0.55, 16), [(0, 1250.0, 0.3, 1), (0.14, 1680.0, 0.3, 0.8), (0.33, 1400.0, 0.4, 0.9)]),
    "bubbles": (glide(0.4, 22), [(0, 620.0, 0.25, 1), (0.09, 830.0, 0.25, 0.9), (0.18, 1100.0, 0.25, 0.8), (0.27, 1480.0, 0.25, 0.7)]),
    "songbird": (chirp, [(0, 2100.0, 0.11, 0.8), (0.15, 2500.0, 0.10, 0.9), (0.28, 2250.0, 0.17, 1.0)]),
    "owl": (hoot, [(0, 392.0, 0.22, 0.8), (0.32, 370.0, 0.5, 1.0)]),
    "flute": (breath, [(0, hz("D5"), 0.32, 0.9), (0.26, hz("A5"), 0.75, 1.0)]),
    "soft-keys": (keys, together("C4 G4 B4 E5", 1.5)),
    "sunrise": (pad, together("F3 C4 A4", 1.6)),
    "pizzicato": (pizz, run("G4 B4 D5 G5", 0.12, 0.5)),
    "guitar": (guitar, run("E4 B4 E5 G#5", 0.05, 1.5)),
    "pixel": (pixel, run("C5 E5 G5 C6", 0.07, 0.35)),
    "coin": (pixel, [(0, hz("B5"), 0.1, 0.8), (0.08, hz("E6"), 0.6, 1.0)]),
    "twinkle": (music_box, run("C7 G6 E7 C7", 0.08, 0.7, 0.9)),
    "heartbeat": (glide(1.6, 14), [(0, 185.0, 0.35, 1.0), (0.2, 156.0, 0.45, 0.8)]),
}


def mix(play, notes: list) -> np.ndarray:
    total = max(s + d for s, _, d, _ in notes) + 0.02
    out = np.zeros(int(SR * total))
    for start, freq, dur, amp in notes:
        s = amp * play(freq, dur)
        s *= np.minimum(1.0, np.arange(len(s))[::-1] / (SR * RELEASE))
        i = int(SR * start)
        out[i:i + len(s)] += s[: len(out) - i]
    power = np.convolve(out ** 2, np.ones(int(SR * 0.3)) / int(SR * 0.3), "same")
    out *= LOUDNESS / np.sqrt(power.max())
    return out * min(1.0, PEAK / np.abs(out).max())


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    for name, (play, notes) in SOUNDS.items():
        sig = mix(play, notes)
        with wave.open(os.path.join(OUT, f"chat-{name}.wav"), "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(SR)
            w.writeframes((sig * 32767).astype("<i2").tobytes())
        print(f"chat-{name}.wav  {len(sig) / SR:.2f} s  peak {np.abs(sig).max():.2f}")
