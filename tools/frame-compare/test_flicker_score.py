#!/usr/bin/env python3
"""Unit tests for flicker_score.py (pure stdlib)."""

import math
import random
import struct
import tempfile
import unittest
import zlib
from pathlib import Path

import flicker_score


def write_png_rgb(path: Path, w: int, h: int, pixels):
    def chunk(ctype, payload):
        crc = zlib.crc32(ctype + payload) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + ctype + payload + struct.pack(">I", crc)

    raw = bytearray()
    for y in range(h):
        raw.append(0)
        row = y * w
        for x in range(w):
            r, g, b = pixels[row + x]
            raw.extend((r, g, b))
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 1)) + chunk(b"IEND", b"")
    path.write_bytes(data)


class FlickerScoreTests(unittest.TestCase):
    def test_identical_frames_score_zero(self):
        with tempfile.TemporaryDirectory() as tmp:
            w, h = 64, 64
            base = [(40, 50, 60)] * (w * h)
            paths = []
            for i in range(8):
                p = Path(tmp) / f"f{i:02d}.png"
                write_png_rgb(p, w, h, base)
                paths.append(p)
            res = flicker_score.measure_sequence(paths, block=8)
            self.assertEqual(res["flicker_score"], 0.0)
            self.assertEqual(res["pixel_neighbor_diff_mean"], 0.0)
            self.assertIsNone(res["dominant_period_frames"])

    def test_coherent_patch_flicker_beats_uncorrelated_grain_and_finds_period(self):
        with tempfile.TemporaryDirectory() as tmp:
            w, h = 64, 64
            rng = random.Random(7)
            grain_paths = []
            flicker_paths = []
            for t in range(16):
                # Pure pixel-level +/- 8 random grain (uncorrelated)
                g_pix = []
                for _ in range(w * h):
                    v = 60 + rng.choice((-8, 8))
                    g_pix.append((v, v, v))
                gp = Path(tmp) / f"g{t:02d}.png"
                write_png_rgb(gp, w, h, g_pix)
                grain_paths.append(gp)

                # Static scene with a 16x16 shadow patch flickering every 2 frames (+8 / -8)
                f_pix = [(60, 60, 60)] * (w * h)
                delta = 8 if (t % 2 == 0) else -8
                for y in range(16, 32):
                    for x in range(16, 32):
                        v = 60 + delta
                        f_pix[y * w + x] = (v, v, v)
                fp = Path(tmp) / f"f{t:02d}.png"
                write_png_rgb(fp, w, h, f_pix)
                flicker_paths.append(fp)

            g_res = flicker_score.measure_sequence(grain_paths, block=8)
            f_res = flicker_score.measure_sequence(flicker_paths, block=8)
            self.assertGreater(f_res["flicker_score"], g_res["flicker_score"] * 4.0)
            self.assertAlmostEqual(f_res["flicker_score"], 16.0, places=2)
            self.assertAlmostEqual(f_res["dominant_period_frames"], 2.0, places=2)
            self.assertGreater(f_res["spatial_coherence"], 0.9)
            self.assertLess(g_res["spatial_coherence"], 0.25)

    def test_mask_excludes_fps_counter_region(self):
        with tempfile.TemporaryDirectory() as tmp:
            w, h = 64, 64
            paths = []
            for t in range(8):
                pix = [(50, 50, 50)] * (w * h)
                v = 250 if (t % 2 == 0) else 0
                for y in range(0, 16):
                    for x in range(0, 16):
                        pix[y * w + x] = (v, v, v)
                p = Path(tmp) / f"m{t:02d}.png"
                write_png_rgb(p, w, h, pix)
                paths.append(p)
            unmasked = flicker_score.measure_sequence(paths, block=8)
            masked = flicker_score.measure_sequence(paths, block=8, masks=[(0, 0, 16, 16)])
            self.assertGreater(unmasked["flicker_score"], 200.0)
            self.assertEqual(masked["flicker_score"], 0.0)


if __name__ == "__main__":
    unittest.main()
