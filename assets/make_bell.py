#!/usr/bin/env python3
"""Synthesize DialedIn's end-of-stack bell.

A single soft strike, closer to a small singing bowl than an alarm: a few
inharmonic partials with slow exponential decay and a gentle beat on the
fundamental. Written to src-tauri/resources/bell.wav (mono, 16-bit).

    python3 assets/make_bell.py
"""
import math
import struct
import wave

RATE = 32000
SECONDS = 6.0
F0 = 392.0  # G4
# (frequency ratio, amplitude, decay time constant in seconds)
PARTIALS = [
    (1.000, 1.00, 2.4),
    (1.0018, 0.55, 2.2),  # slightly detuned twin: a slow shimmer
    (2.71, 0.34, 1.5),
    (5.13, 0.13, 0.8),
    (8.27, 0.04, 0.4),
]
ATTACK = 0.010
PEAK = 0.36  # about -9 dBFS

n = int(RATE * SECONDS)
samples = []
for i in range(n):
    t = i / RATE
    v = 0.0
    for ratio, amp, tau in PARTIALS:
        v += amp * math.exp(-t / tau) * math.sin(2 * math.pi * F0 * ratio * t)
    if t < ATTACK:  # raised-cosine attack, no click
        v *= 0.5 - 0.5 * math.cos(math.pi * t / ATTACK)
    tail = SECONDS - t
    if tail < 0.4:  # fade the last 400 ms to true silence
        v *= tail / 0.4
    samples.append(v)

scale = PEAK / max(abs(s) for s in samples)
with wave.open("src-tauri/resources/bell.wav", "wb") as w:
    w.setnchannels(1)
    w.setsampwidth(2)
    w.setframerate(RATE)
    w.writeframes(b"".join(struct.pack("<h", int(s * scale * 32767)) for s in samples))
print(f"wrote src-tauri/resources/bell.wav ({n} samples at {RATE} Hz)")
