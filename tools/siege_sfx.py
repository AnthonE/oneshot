#!/usr/bin/env python3
"""Siege's sounds, made by rule: numpy, no model and no key. Each is mono 44.1
kHz Vorbis in crates/client/assets/sound, written by ffmpeg as tools/sfx.mjs
writes its own, and starts from noise, detuned tones and cuts the game already
has (ours, NOTICE): reversed, pitched, filtered, laid over each other.

  tools/siege_sfx.py                 the list
  tools/siege_sfx.py all | <name>…   make them (a sound's takes together)
  tools/siege_sfx.py look <name>…    traces/sfx/<name>.png: a spectrogram over the wave
  node tools/sfx.mjs check <name>    a file measured beside the rest

The same every run: each sound's chance is seeded by its own name.
"""

import subprocess
import sys
import zlib
from pathlib import Path

import numpy as np

SR = 44_100
ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "crates/client/assets/sound"
LOOKS = ROOT / "traces/sfx"
RAW = ["-f", "f32le", "-ar", str(SR), "-ac", "1"]
# Vorbis' quality: tools/sfx.mjs' own.
Q = 4


# --- Hands -----------------------------------------------------------------


def ff(args, data=b""):
    r = subprocess.run(["ffmpeg", "-loglevel", "error", "-y", *args], input=data, capture_output=True)
    if r.returncode:
        sys.exit(f"ffmpeg: {r.stderr.decode()}")
    return r.stdout


def cut(name):
    """A cut the game has, whole, its peak at 1."""
    x = np.frombuffer(ff(["-i", str(OUT / f"{name}.ogg"), *RAW, "pipe:1"]), dtype=np.float32).astype(float)
    return x / np.max(np.abs(x))


def db(d):
    return 10 ** (d / 20)


def secs(s):
    return np.arange(int(s * SR)) / SR


def curve(n, *points):
    """A line through (seconds, value), straight in the logarithm where both
    ends are over nothing: how a pitch and a level fall to an ear."""
    t = np.arange(n) / SR
    ts, vs = zip(*points)
    if min(vs) > 0:
        return np.exp(np.interp(t, ts, np.log(vs)))
    return np.interp(t, ts, vs)


def env(n, attack, fall, hold=0.0):
    """Up in `attack` s (rounded, no click), held, then dying: down 60 dB in
    `fall` s."""
    t = np.arange(n) / SR
    up = np.sin(np.clip(t / attack, 0, 1) * np.pi / 2) ** 2
    return up * 10 ** (-3 * np.maximum(0, t - attack - hold) / fall)


def ends(x, i=0.003, o=0.05):
    """Eased in and out, so neither end clicks."""
    a, b = int(i * SR), min(int(o * SR), len(x))
    x = x.copy()
    x[:a] *= np.linspace(0, 1, a)
    x[len(x) - b :] *= np.cos(np.linspace(0, np.pi / 2, b))
    return x


def band(x, lo=0, hi=0, order=2):
    """Between two pitches: Butterworth's slope, laid on the spectrum."""
    pad = 0 if lo == 0 and hi == 0 else SR // 4
    f = np.fft.rfftfreq(len(x) + pad, 1 / SR)
    g = np.ones(len(f))
    if lo:
        g *= 1 / np.sqrt(1 + (lo / np.maximum(f, 1e-3)) ** (2 * order))
    if hi:
        g *= 1 / np.sqrt(1 + (f / hi) ** (2 * order))
    return np.fft.irfft(np.fft.rfft(x, len(x) + pad) * g, len(x) + pad)[: len(x)]


def swept(x, hi, order=2):
    """A low-pass whose corner moves (`hi`, a pitch a sample)."""
    w, hop = 1024, 256
    win = np.hanning(w + 1)[:w]
    y = np.zeros(len(x) + 2 * w)
    x = np.concatenate([np.zeros(w), x, np.zeros(w)])
    f = np.fft.rfftfreq(w, 1 / SR)
    for i in range(0, len(x) - w, hop):
        c = hi[min(max(i - w // 2, 0), len(hi) - 1)]
        s = np.fft.rfft(x[i : i + w] * win) / np.sqrt(1 + (f / c) ** (2 * order))
        y[i : i + w] += np.fft.irfft(s) * 0.5
    return y[w : w + len(hi)]


def pitch(x, rate):
    """Played `rate` times as fast: higher and shorter."""
    if rate > 1:
        x = band(x, 0, 0.45 * SR / rate, 6)
    return np.interp(np.arange(0, len(x) - 1, rate), np.arange(len(x)), x)


def tone(rng, f, amps, spread=6.0, voices=3):
    """A tone of harmonics (`amps`, the first its own pitch), several voices a
    few cents apart, none in step: a pitch with a body. `f` a sample."""
    y = np.zeros(len(f))
    for _ in range(voices):
        g = f * 2 ** (rng.uniform(-spread, spread) / 1200)
        # Each wanders a little, as a thing that turns does.
        n = len(f)
        g = g * (1 + 0.0015 * np.sin(2 * np.pi * rng.uniform(3, 7) * np.arange(n) / SR + rng.uniform(0, 6)))
        turn = 2 * np.pi * np.cumsum(g) / SR
        for k, a in enumerate(amps, 1):
            y += a * np.sin(k * turn + rng.uniform(0, 6.28)) * (k * g < 15_000)
    return y / voices


SAW = [1 / k for k in range(1, 25)]
HOLLOW = [1, 0.08, 0.33, 0.04, 0.16, 0.02, 0.08]
SOFT = [1, 0.35, 0.12, 0.05]


def bell(rng, f, long, bright=1.0):
    """A struck bell: partials out of tune with one another, the high ones
    gone first."""
    t = secs(long)
    y = np.zeros(len(t))
    for r, a, d in [(1, 1, 1), (2.0, 0.55, 0.7), (2.76, 0.32 * bright, 0.45), (4.07, 0.2 * bright, 0.3), (5.4, 0.12 * bright, 0.2)]:
        for cents in (-3, 3):
            w = f * r * 2 ** ((cents + rng.uniform(-1, 1)) / 1200)
            y += 0.5 * a * np.sin(2 * np.pi * w * t + rng.uniform(0, 6.28)) * 10 ** (-3 * t / (long * d))
    return y * np.clip(t / 0.004, 0, 1)


def noise(rng, n):
    return rng.standard_normal(n)


def mix(long, *layers):
    """Layers (gain in dB, where it starts in s, the sound) in one."""
    y = np.zeros(int(long * SR))
    for g, at, x in layers:
        a = int(at * SR)
        x = x[: max(0, len(y) - a)]
        y[a : a + len(x)] += db(g) * x / (np.max(np.abs(x)) + 1e-9)
    return y


def thump(hz, ms, over=2.4, long=0.6):
    """A blow's bottom: a sine falling to `hz`, dying in `ms`."""
    t = secs(long)
    turns = hz * t + (over - 1) * hz * 0.03 * (1 - np.exp(-t / 0.03))
    return np.sin(2 * np.pi * turns) * np.exp(-t * 1000 / ms) * np.clip(t / 0.003, 0, 1)


def ring_noise(rng, n, lo, hi, order=2):
    """Noise that meets its own end: a loop with no seam."""
    f = np.fft.rfftfreq(n, 1 / SR)
    g = 1 / np.sqrt((1 + (lo / np.maximum(f, 1e-3)) ** (2 * order)) * (1 + (f / hi) ** (2 * order)))
    s = g * np.exp(1j * rng.uniform(0, 2 * np.pi, len(f)))
    s[0] = 0
    y = np.fft.irfft(s, n)
    return y / np.max(np.abs(y))


def ring_tone(rng, n, f, amps, beat=1, voices=3):
    """A tone that meets its own end: whole turns in the loop, its voices
    whole turns apart."""
    base = round(f * n / SR)
    t = np.arange(n) / n
    y = np.zeros(n)
    for v in range(voices):
        turns = base + (v - voices // 2) * beat
        # The middle one leads: equal, they would beat to nothing.
        lead = 1 if v == voices // 2 else 0.4
        for k, a in enumerate(amps, 1):
            a *= lead
            if k * turns * SR / n < 15_000:
                y += a * np.sin(2 * np.pi * (k * turns * t + rng.uniform()))
    return y / np.max(np.abs(y))


def pulse(n, times, deep):
    """A level that swells `times` in a loop, `deep` of it."""
    return 1 - deep * (0.5 + 0.5 * np.cos(2 * np.pi * times * np.arange(n) / n))


# --- How loud --------------------------------------------------------------


def k_loud(x):
    """tools/sfx.mjs' loudness: the loudest 200 ms through BS.1770's weighting
    (its shelf and its high-pass, on the spectrum)."""
    f = np.fft.rfftfreq(len(x) + SR // 2, 1 / SR)
    z = np.exp(-2j * np.pi * f / SR)

    def shape(b, a):
        return (b[0] + b[1] * z + b[2] * z * z) / (1 + a[0] * z + a[1] * z * z)

    h = shape((1.53512, -2.69169, 1.19839), (-1.69066, 0.73248)) * shape((1.0, -2.0, 1.0), (-1.99005, 0.99007))
    y = np.fft.irfft(np.fft.rfft(x, len(x) + SR // 2) * h)[: len(x)]
    n = int(0.2 * SR)
    e = np.concatenate([[0], np.cumsum(np.concatenate([y * y, np.zeros(n)]))])
    return -0.691 + 10 * np.log10(np.max(e[n:] - e[:-n]) / n + 1e-12)


def mastered(x, loud, peak=-1.5):
    """As loud as `loud`, no peak past `peak`: driven into a soft clipper only
    as far as that takes."""
    x = x / np.max(np.abs(x))
    plain = x * db(loud - k_loud(x))
    if np.max(np.abs(plain)) <= db(peak):
        return plain
    a, b = -12.0, 24.0
    for _ in range(14):
        m = (a + b) / 2
        y = np.tanh(x * db(m))
        y *= db(peak) / np.max(np.abs(y))
        a, b = (m, b) if k_loud(y) < loud else (a, m)
    return y


# --- The sounds ------------------------------------------------------------
# A row: how many takes, how loud (LUFS over its loudest 200 ms, set against a
# neighbour of its kind), whether it loops, and what makes a take.

SOUNDS = {}


def sound(loud, takes=1, loop=False, tail=0.05):
    def keep(make):
        SOUNDS[make.__name__] = (make, takes, loud, loop, tail)
        return make

    return keep


# The rings. What goes wrong for us falls in pitch and what goes right climbs,
# in one voice (hollow, low, a little breath): told apart before a word is.


def called(rng, notes, each, amps=HOLLOW, hi=1500, breath=-24):
    """Notes in a row, each swelling into the next."""
    y = np.zeros(int((each * len(notes) + 0.35) * SR))
    for i, f in enumerate(notes):
        n = int((each + 0.3) * SR)
        x = band(tone(rng, np.full(n, float(f)), amps, 7, 4), 0, hi)
        x += db(breath) * band(noise(rng, n), f, f * 6)
        a = int(i * each * SR)
        x *= env(n, 0.02, 0.42, each * 0.55)
        # Its voices never fall in step the same: each note as loud as the last.
        x *= db(-20 - k_loud(x))
        y[a : a + n] += x[: len(y) - a]
    return y


@sound(-19.5)
def siege_alarm(rng, _):
    # Two low tones, the second under the first: a klaxon through a wall.
    return called(rng, [233, 185], 0.17, HOLLOW, 1100)


@sound(-20)
def siege_push(rng, _):
    return called(rng, [185, 247], 0.17, HOLLOW, 1300)


@sound(-16)
def siege_lost(rng, _):
    return called(rng, [294, 220, 147], 0.2, SAW[:10], 1300)


@sound(-16)
def siege_won(rng, _):
    return called(rng, [220, 294, 440], 0.17, SAW[:10], 1900)


@sound(-19, loop=True)
def siege_whine(rng, _):
    # The overload: a dynamo's hum, its whine over it, air rushing in, all
    # swelling six times a loop. The game pitches it up as the ring climbs.
    n = 2 * SR
    hum = ring_tone(rng, n, 150, SAW[:14], 2) * pulse(n, 12, 0.35)
    whine = ring_tone(rng, n, 750, SOFT, 3) * pulse(n, 6, 0.6)
    air = ring_noise(rng, n, 500, 2600) * pulse(n, 6, 0.5)
    return band_loop(hum + 0.28 * whine + 0.55 * air, 90, 3800)


def band_loop(x, lo, hi):
    f = np.fft.rfftfreq(len(x), 1 / SR)
    g = 1 / np.sqrt((1 + (lo / np.maximum(f, 1e-3)) ** 4) * (1 + (f / hi) ** 4))
    return np.fft.irfft(np.fft.rfft(x) * g, len(x))


def power_down(rng, long, hz, wobble=7.0):
    """A big machine losing its power: its hum falling away, slower and
    slower, its beat slowing with it."""
    n = int(long * SR)
    f = curve(n, (0, hz), (long * 0.35, hz * 0.45), (long, hz * 0.11))
    x = tone(rng, f, SAW[:18], 12, 4)
    beat = 1 - 0.45 * (0.5 + 0.5 * np.sin(2 * np.pi * np.cumsum(curve(n, (0, wobble * 2), (long, wobble * 0.3))) / SR))
    return swept(x * beat, curve(n, (0, 3200), (long * 0.5, 900), (long, 260))) * env(n, 0.03, long * 1.5)


@sound(-11.5, tail=0.4)
def gen_break(rng, _):
    # A blast, the casing torn, then its power going.
    boom = band(pitch(cut("blast_1"), 0.82), 30, 6500)
    steel = band(pitch(cut("crash_0"), 0.72), 60, 5500)
    clang = band(pitch(cut("impact_metal_3"), 0.5), 60, 3500)
    arc = pitch(cut("shield_pop_0"), 0.8)
    return mix(
        3.1,
        (0, 0, boom * curve(len(boom), (0, 1), (0.35, 1), (1.4, 0.15), (3.2, 0.05))),
        (-5, 0.03, steel),
        (-9, 0.3, clang),
        (-8, 0.0, arc),
        (-3, 0.2, power_down(rng, 2.85, 380)),
        (-2, 0.0, thump(46, 180)),
    )


@sound(-13, tail=0.3)
def core_open(rng, _):
    # A great shield let go: its burst, lower than a body's, and glass sinking
    # out of the air under it.
    n = int(1.9 * SR)
    f = curve(n, (0, 620), (0.5, 330), (1.9, 120))
    sink = sum(tone(rng, f * r, SOFT, 14, 3) * a for r, a in [(1, 1), (1.5, 0.6), (2.01, 0.45), (2.99, 0.2)])
    sink = swept(sink, curve(n, (0, 5200), (1.9, 500))) * env(n, 0.05, 2.4)
    mist = swept(noise(rng, n), curve(n, (0, 6000), (1.9, 700))) * env(n, 0.02, 1.6)
    return mix(1.9, (0, 0, pitch(cut("shield_pop_0"), 0.6)), (-1, 0.05, sink), (-12, 0.0, band(mist, 500)), (-5, 0, thump(52, 160)))


@sound(-9.8, tail=1.0)
def core_break(rng, _):
    # Everything: two blasts an octave down, one on the other's heels, steel, a
    # shield's burst, the bottom going out, and a long roll away with the power
    # dying in it.
    big = band(pitch(cut("blast_0"), 0.6), 25, 6000)
    after = band(pitch(cut("blast_2"), 0.5), 25, 3500)
    steel = band(pitch(cut("crash_0"), 0.55), 50, 4500)
    n = int(4.2 * SR)
    roll = swept(noise(rng, n), curve(n, (0, 900), (4.2, 90))) * env(n, 0.08, 4.6)
    return mix(
        3.9,
        (0, 0, big),
        (-1, 0, thump(36, 380, 3.0, 1.6)),
        (-6, 0, pitch(cut("shield_pop_0"), 0.5)),
        (-6, 0.06, steel),
        (-2, 0.38, after),
        (-7, 0.8, band(pitch(cut("impact_metal_4"), 0.4), 50, 2500)),
        (-5, 0.24, power_down(rng, 3.5, 240, 5)),
        (-5, 0.04, roll),
    )


@sound(-13.5, tail=0.5)
def sudden_horn(rng, _):
    # A low horn, blown: a fifth and its octave, opening as it swells.
    long = 2.5
    n = int(long * SR)
    bend = curve(n, (0, 0.955), (0.16, 1.0), (1.9, 1.0), (2.5, 0.97))
    y = np.zeros(n)
    for f, a in [(73.4, 1), (110, 0.7), (146.8, 0.9), (220, 0.35)]:
        y += a * tone(rng, f * bend, SAW, 9, 5)
    y = swept(y, curve(n, (0, 260), (0.35, 1900), (1.5, 1500), (2.5, 240)))
    breath = band(noise(rng, n), 300, 2200) * 0.05
    return (y / np.max(np.abs(y)) + breath) * env(n, 0.09, 1.7, 1.25)


@sound(-19)
def wave_call(rng, _):
    # A wave going out: the horn's small cousin, two short breaths.
    y = np.zeros(int(0.95 * SR))
    for at, f, hold in [(0, 98, 0.1), (0.26, 131, 0.26)]:
        n = int((hold + 0.35) * SR)
        x = tone(rng, f * curve(n, (0, 0.96), (0.06, 1.0)), SAW[:14], 8, 4)
        x = swept(x, curve(n, (0, 300), (0.09, 1300), (hold + 0.35, 260))) * env(n, 0.03, 0.4, hold)
        a = int(at * SR)
        y[a : a + n] += x[: len(y) - a]
    return y


# The guns that nobody holds. Small and dark: one is heard three times a second.


@sound(-21, takes=3)
def tower_needle(rng, k):
    # Glass flicked, its top taken off, and a small knock under it.
    n = int(0.17 * SR)
    f = curve(n, (0, 1500 + 90 * k), (0.05, 980 + 60 * k), (0.17, 900))
    flick = tone(rng, f, SOFT, 10, 2) * env(n, 0.003, 0.13)
    glass = band(pitch(cut(f"shot_shards_{k}"), 1.25), 600, 3600)[:n] * env(n, 0.002, 0.14)
    return mix(0.17, (0, 0, flick), (-4, 0, glass), (-6, 0, thump(130, 22, 2, 0.12)))


@sound(-20, takes=3)
def minion_shot(rng, k):
    # A little gun's cough: lower than a needle, and duller.
    n = int(0.2 * SR)
    f = curve(n, (0, 620 - 40 * k), (0.08, 260), (0.2, 180))
    zap = band(tone(rng, f, SAW[:8], 14, 2), 0, 2200) * env(n, 0.004, 0.16)
    puff = band(noise(rng, n), 250, 1800) * env(n, 0.003, 0.09)
    return mix(0.2, (0, 0, zap), (-5, 0, puff), (-7, 0, thump(95, 30, 2, 0.15)))


@sound(-17, takes=2)
def minion_end(rng, k):
    # Its shell cracked and its small motor running down.
    n = int(0.5 * SR)
    f = curve(n, (0, 520 + 60 * k), (0.12, 300), (0.5, 70))
    down = band(tone(rng, f, SAW[:10], 16, 3), 0, 2200) * env(n, 0.006, 0.55)
    shell = band(pitch(cut(f"impact_metal_{1 + k}"), 1.35), 150, 5000)
    fizz = band(noise(rng, n), 1500, 5000) * env(n, 0.004, 0.22)
    return mix(0.5, (0, 0, shell), (-3, 0.02, down), (-12, 0, fizz))


# The cards in the hand: warm, short, over the fight and under the guns.


@sound(-17, tail=0.2)
def card_offer(rng, _):
    # Two cards shown: two bells, and one over them.
    return mix(0.95, (0, 0, bell(rng, 587, 0.7, 0.5)), (-1, 0.09, bell(rng, 740, 0.7, 0.5)), (-4, 0.2, bell(rng, 1175, 0.75, 0.3)))


@sound(-17.5)
def card_take(rng, _):
    # A card slapped down and its note.
    n = int(0.09 * SR)
    slap = band(noise(rng, n), 700, 4500) * env(n, 0.003, 0.06)
    return mix(0.4, (-6, 0, slap), (-3, 0.0, thump(170, 25, 1.6, 0.15)), (0, 0.03, bell(rng, 880, 0.36, 0.4)))


@sound(-21)
def card_ready(rng, _):
    # Back in the hand: a soft step up.
    return mix(0.42, (-3, 0, bell(rng, 587, 0.25, 0.2)), (0, 0.08, bell(rng, 880, 0.33, 0.2)))


@sound(-22)
def card_wait(rng, _):
    # Not yet: a knock on something shut.
    n = int(0.14 * SR)
    dull = band(tone(rng, np.full(n, 165.0), HOLLOW, 12, 2), 0, 700) * env(n, 0.004, 0.1)
    return mix(0.24, (0, 0, dull), (-3, 0.085, dull * 0.9), (-10, 0, band(noise(rng, n), 300, 1500) * env(n, 0.003, 0.04)))


# The cards played.


@sound(-15.5)
def grapple_shot(rng, _):
    # A hollow thump and a line singing out after it.
    n = int(0.5 * SR)
    line = tone(rng, curve(n, (0, 500), (0.12, 1500), (0.5, 1900)), SOFT, 25, 3) * env(n, 0.03, 0.55)
    rush = swept(noise(rng, n), curve(n, (0, 1500), (0.12, 4500), (0.5, 1800))) * env(n, 0.015, 0.45)
    thunk = pitch(cut("shot_launcher_0"), 1.35)
    return mix(0.5, (0, 0, band(thunk, 80, 5000)), (-9, 0.02, band(rush, 500)), (-15, 0.03, line))


@sound(-16)
def grapple_bite(rng, _):
    # Steel into rock, and the line snapping tight.
    n = int(0.3 * SR)
    twang = tone(rng, curve(n, (0, 420), (0.04, 330), (0.3, 310)), SAW[:9], 10, 2) * env(n, 0.002, 0.3)
    return mix(
        0.42,
        (0, 0, band(pitch(cut("impact_metal_2"), 1.5), 200, 6000)),
        (-4, 0, band(cut("bullet_concrete_1"), 200, 5000)),
        (-8, 0.03, band(twang, 150, 3000)),
    )


@sound(-20, loop=True)
def grapple_reel(rng, _):
    # A small winch: its teeth thirty a second, its motor, the line's hiss.
    n = SR
    teeth = np.zeros(n)
    m = int(0.02 * SR)
    for i in range(30):
        x = band(noise(rng, m), 900, 3500) * env(m, 0.001, 0.016) * rng.uniform(0.7, 1)
        a = i * n // 30
        teeth[np.arange(a, a + m) % n] += x
    motor = ring_tone(rng, n, 210, SAW[:12], 1)
    return band_loop(teeth / np.max(np.abs(teeth)) + motor * 0.4 + ring_noise(rng, n, 900, 3500) * 0.12, 120, 4200)


@sound(-15)
def card_leap(rng, _):
    # A whoomp underfoot and the air going by.
    n = int(0.7 * SR)
    rush = swept(noise(rng, n), curve(n, (0, 500), (0.14, 3200), (0.7, 500))) * env(n, 0.09, 0.75)
    return mix(0.7, (0, 0, band(pitch(cut("launch_0"), 1.5), 60, 5000)), (-3, 0, thump(62, 70)), (-6, 0.02, band(rush, 200)))


@sound(-15)
def rewind_out(rng, _):
    # Gone: a shield's coming back, run backwards and quicker, swallowed.
    whole = [pitch(cut("shield_charge_0"), k)[::-1] for k in (1.7, 1.73, 2.56)]
    n = int(0.52 * SR)
    back = whole[0][:n] + 0.8 * whole[1][:n] + 0.35 * np.pad(whole[2], (0, n))[:n] + 0.1 * band(noise(rng, n), 600, 3000)
    suck = band(cut("shield_pop_0")[::-1], 200, 6000)[-int(0.4 * SR) :]
    flutter = 1 - 0.5 * (0.5 + 0.5 * np.sin(2 * np.pi * 22 * np.arange(n) / SR))
    return mix(0.56, (-2, 0, ends(back * flutter, 0.03, 0.03)), (0, 0.12, ends(suck, 0.15, 0.012)))


@sound(-15)
def rewind_back(rng, _):
    # Come back: the swell first, then the snap into place.
    swell = ends(band(cut("spawn_0")[::-1], 300, 5500)[-int(0.32 * SR) :], 0.1, 0.01)
    return mix(
        0.85,
        (0, 0, swell),
        (0, 0.31, band(pitch(cut("shield_pop_0"), 1.15), 90, 5000)[: int(0.35 * SR)] * env(int(0.35 * SR), 0.002, 0.4)),
        (-4, 0.31, thump(70, 70)),
        (-7, 0.33, bell(rng, 660, 0.5, 0.5)),
    )


@sound(-12.5, tail=0.2)
def card_shock(rng, _):
    # Air thrown outward: one deep shove, its ring going away. No fire in it.
    n = int(1.0 * SR)
    wave = swept(noise(rng, n), curve(n, (0, 5000), (0.12, 1800), (1.0, 220))) * env(n, 0.006, 0.9)
    ring = tone(rng, curve(n, (0, 260), (1.0, 90)), SAW[:10], 16, 4) * env(n, 0.01, 0.8)
    return mix(
        1.0,
        (0, 0, thump(48, 150, 3.2)),
        (-3, 0, band(pitch(cut("shield_pop_0"), 0.72), 60, 5000)),
        (-4, 0.0, band(wave, 80)),
        (-10, 0.01, band(ring, 60, 1800)),
    )


@sound(-15, tail=0.2)
def bird_call(rng, _):
    # A hawk's cry in glass: down from its top, roughened, breath in it, and
    # its own cold echo.
    n = int(0.75 * SR)
    f = curve(n, (0, 1150), (0.07, 1720), (0.3, 1500), (0.75, 860))
    f = f * (1 + 0.03 * np.sin(2 * np.pi * 27 * np.arange(n) / SR) * curve(n, (0, 0.2), (0.3, 1), (0.75, 0.6)))
    cry = tone(rng, f, [1, 0.5, 0.22, 0.08], 18, 4) * env(n, 0.035, 0.75, 0.2)
    breath = band(noise(rng, n), 1200, 4500) * env(n, 0.03, 0.5, 0.15)
    cry = band(cry / np.max(np.abs(cry)) + 0.12 * breath, 300, 3800)
    dark = band(cry, 300, 1900)
    glass = bell(rng, 1320, 0.6, 0.8)
    return mix(1.25, (0, 0, cry), (-9, 0.17, dark), (-15, 0.36, dark), (-10, 0, glass), (-6, 0, band(pitch(cut("throw_0"), 0.7), 80, 2500)))


@sound(-17, loop=True)
def bird_fly(rng, _):
    # A cold wind with glass in it, beaten by wings five times a second.
    n = 2 * SR
    beat = pulse(n, 10, 0.65)
    wind = ring_noise(rng, n, 350, 1700) * beat
    glass = (ring_tone(rng, n, 1174, SOFT, 2) + 0.6 * ring_tone(rng, n, 1760, SOFT, 3)) * pulse(n, 5, 0.7)
    low = ring_tone(rng, n, 147, SAW[:8], 1) * beat
    return band_loop(wind + 0.11 * glass + 0.35 * low, 90, 4200)


@sound(-11.8, tail=0.4)
def bird_burst(rng, _):
    # Ice, not fire: a great pane cracking, a shield's burst high over it, the
    # pieces ringing down, and cold air falling after.
    shards = np.zeros(int(1.7 * SR))
    for i in range(22):
        at = 0.03 + 1.1 * rng.uniform() ** 1.7
        x = band(pitch(cut(f"tink_{i % 3}"), rng.uniform(0.9, 1.7)), 500, 7000)
        a = int(at * SR)
        x = x[: len(shards) - a]
        shards[a : a + len(x)] += x * (1 - at / 1.5) * rng.uniform(0.4, 1)
    n = int(1.7 * SR)
    fall = swept(noise(rng, n), curve(n, (0, 5500), (0.4, 2600), (1.7, 700))) * env(n, 0.02, 1.7)
    crack = band(pitch(cut("bullet_concrete_0"), 0.6), 100, 5000)
    ring = sum(bell(rng, f, 1.4, 0.9) for f in (740, 988, 1319))
    return mix(
        1.7,
        (0, 0, band(pitch(cut("shield_pop_0"), 1.3), 100, 7000)),
        (-1, 0, crack),
        (-4, 0, thump(55, 130, 3)),
        (-1, 0.0, shards),
        (-5, 0.02, ring),
        (-4, 0.02, band(fall, 400)),
    )


# --- Making and looking ----------------------------------------------------


def names(k):
    return [f"{k}_{i}" for i in range(SOUNDS[k][1])]


def make(key):
    made, takes, loud, loop, tail = SOUNDS[key]
    for k in range(takes):
        name = f"{key}_{k}"
        x = made(np.random.default_rng(zlib.crc32(name.encode())), k)
        if not loop:
            x = ends(x, 0.002, tail)
        x = mastered(x, loud)
        ff([*RAW, "-i", "pipe:0", "-c:a", "libvorbis", "-q:a", str(Q), str(OUT / f"{name}.ogg")], x.astype(np.float32).tobytes())
        size = (OUT / f"{name}.ogg").stat().st_size
        print(f"{name:18} {len(x) / SR:5.2f} s  {k_loud(x):6.1f} LUFS  peak {20 * np.log10(np.max(np.abs(x))):5.1f} dB  {size / 1000:5.1f} kB")


def look(name):
    """A spectrogram over its wave, to judge by eye."""
    LOOKS.mkdir(parents=True, exist_ok=True)
    f = (
        "[0:a]asplit[a][b];[a]showspectrumpic=s=560x300:legend=1:scale=log:fscale=log:drange=70[s];"
        "[b]showwavespic=s=842x120:colors=white[w];[s][w]vstack"
    )
    pic = LOOKS / f"{name}.png"
    r = subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", str(OUT / f"{name}.ogg"), "-filter_complex", f, str(pic)], capture_output=True, text=True)
    if r.returncode:
        sys.exit(r.stderr)
    print(pic)


def main(args):
    if not args:
        for k, (made, takes, loud, loop, _) in SOUNDS.items():
            print(f"{k:14} x{takes}  {loud:6.1f} LUFS{'  loop' if loop else ''}")
        return
    if args[0] == "look":
        for a in args[1:]:
            look(a)
        return
    for k in SOUNDS if args == ["all"] else args:
        if k not in SOUNDS:
            sys.exit(f"no sound {k}")
        make(k)


if __name__ == "__main__":
    main(sys.argv[1:])
