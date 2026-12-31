#!/usr/bin/env python3
"""Measure temporal flicker across a sequence of static-camera PNG frames.

Pure Python 3 standard library (no Pillow/NumPy required). Streams 8-bit
grayscale/RGB/RGBA PNGs one frame at a time, computing one headline scalar
flicker score plus diagnostics that separate spatially coherent shadow and
reflection flicker from pixel-level grain.

Usage:
    py -3 tools/frame-compare/flicker_score.py <dir-or-pngs...> [--mask x0,y0,x1,y1] [--block 8] [--json out.json]
"""

import argparse
from array import array
import glob
import json
import math
from pathlib import Path
import struct
import zlib


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def decode_png_frame(path: Path, block: int, masks):
    """Decode one 8-bit PNG into (w, h, luma_u16_array, block_means, valid_mask).

    Luma is stored scaled by 100 in uint16 (0..25500) to avoid huge Python float lists
    while keeping 0.01-level precision across 0..255.
    """
    data = path.read_bytes()
    if len(data) < 33 or data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"not a PNG file: {path}")
    pos = 8
    w = h = bd = ct = 0
    idat = bytearray()
    while pos + 8 <= len(data):
        length, ctype = struct.unpack(">I4s", data[pos : pos + 8])
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            w, h, bd, ct = struct.unpack(">IIBB", chunk[:10])
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break
    if bd != 8 or ct not in (0, 2, 6):
        raise ValueError(f"unsupported PNG format (depth={bd}, color_type={ct}) in {path}")
    bpp = 1 if ct == 0 else (3 if ct == 2 else 4)
    raw = zlib.decompress(bytes(idat))
    stride = w * bpp
    if len(raw) < h * (stride + 1):
        raise ValueError(f"truncated PNG data in {path}")

    bw = w // block
    bh = h // block
    bw_px = bw * block
    bh_px = bh * block
    block_sums = [0] * (bw * bh)
    valid = [True] * (bw * bh)
    if masks:
        for by in range(bh):
            y0 = by * block
            y1 = y0 + block
            row_off = by * bw
            for bx in range(bw):
                x0 = bx * block
                x1 = x0 + block
                if any(x0 < mx1 and x1 > mx0 and y0 < my1 and y1 > my0 for mx0, my0, mx1, my1 in masks):
                    valid[row_off + bx] = False

    luma = array("H", [0]) * (w * h)
    prev = bytearray(stride)
    # Integer Rec.709 weights summing to 10000: 2126 + 7152 + 722 = 10000; // 100 -> 0..25500
    for y in range(h):
        row_start = y * (stride + 1)
        ft = raw[row_start]
        row = bytearray(raw[row_start + 1 : row_start + 1 + stride])
        if ft == 1:
            for i in range(bpp, stride):
                row[i] = (row[i] + row[i - bpp]) & 255
        elif ft == 2:
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 255
        elif ft == 3:
            for i in range(bpp):
                row[i] = (row[i] + (prev[i] >> 1)) & 255
            for i in range(bpp, stride):
                row[i] = (row[i] + ((row[i - bpp] + prev[i]) >> 1)) & 255
        elif ft == 4:
            for i in range(bpp):
                row[i] = (row[i] + prev[i]) & 255
            for i in range(bpp, stride):
                row[i] = (row[i] + _paeth(row[i - bpp], prev[i], prev[i - bpp])) & 255
        elif ft != 0:
            raise ValueError(f"unknown PNG filter {ft} in {path}")

        base = y * w
        in_bh = y < bh_px
        by_off = (y // block) * bw if in_bh else 0
        if bpp == 1:
            for x in range(w):
                lv = row[x] * 100
                luma[base + x] = lv
                if in_bh and x < bw_px:
                    block_sums[by_off + (x // block)] += lv
        else:
            o = 0
            for x in range(w):
                lv = (2126 * row[o] + 7152 * row[o + 1] + 722 * row[o + 2] + 50) // 100
                luma[base + x] = lv
                if in_bh and x < bw_px:
                    block_sums[by_off + (x // block)] += lv
                o += bpp
        prev = row

    scale = 1.0 / (100.0 * block * block)
    means = [s * scale if v else 0.0 for s, v in zip(block_sums, valid)]
    return w, h, bw, bh, luma, means, valid


def parse_masks(specs):
    rects = []
    for spec in specs:
        parts = [int(v.strip()) for v in spec.split(",")]
        if len(parts) != 4:
            raise ValueError(f"mask must be x0,y0,x1,y1: {spec}")
        rects.append(tuple(parts))
    return rects


def dominant_period(series_list):
    """Aggregate DFT power spectrum across active blocks (returns period in frames, power share)."""
    n = len(series_list[0]) if series_list else 0
    if n < 4:
        return None, 0.0
    half = n // 2
    power = [0.0] * (half + 1)
    two_pi_over_n = 2.0 * math.pi / n
    for s in series_list:
        mu = sum(s) / n
        centered = [v - mu for v in s]
        for k in range(1, half + 1):
            re = 0.0
            im = 0.0
            w = two_pi_over_n * k
            for t, v in enumerate(centered):
                ang = w * t
                re += v * math.cos(ang)
                im -= v * math.sin(ang)
            power[k] += re * re + im * im
    total = sum(power[1:])
    if total <= 1e-12:
        return None, 0.0
    best_k = max(range(1, half + 1), key=lambda k: power[k])
    return n / best_k, power[best_k] / total


def measure_sequence(paths, block: int = 8, masks=()):
    if len(paths) < 2:
        raise ValueError("need at least 2 frames to measure flicker")

    w0 = h0 = bw0 = bh0 = 0
    valid_mask = None
    block_frames = []
    prev_luma = None
    pix_diff_total = 0
    pix_pairs = 0
    pixel_keep = None

    for p in paths:
        w, h, bw, bh, luma, means, valid = decode_png_frame(p, block, masks)
        if prev_luma is None:
            w0, h0, bw0, bh0 = w, h, bw, bh
            valid_mask = valid
            if masks:
                pixel_keep = bytearray(1 for _ in range(w0 * h0))
                for mx0, my0, mx1, my1 in masks:
                    x0, x1 = max(0, mx0), min(w0, mx1)
                    y0, y1 = max(0, my0), min(h0, my1)
                    for y in range(y0, y1):
                        row = y * w0
                        for x in range(x0, x1):
                            pixel_keep[row + x] = 0
                pix_pairs = sum(pixel_keep)
            else:
                pix_pairs = w0 * h0
        else:
            if (w, h) != (w0, h0):
                raise ValueError(f"size mismatch: {p} is {w}x{h}, expected {w0}x{h0}")
            if pixel_keep is None:
                pix_diff_total += sum(abs(a - b) for a, b in zip(luma, prev_luma))
            else:
                pix_diff_total += sum(abs(a - b) for a, b, k in zip(luma, prev_luma, pixel_keep) if k)
        prev_luma = luma
        block_frames.append(means)

    n = len(block_frames)
    pixel_neighbor_diff = (pix_diff_total / 100.0) / max(pix_pairs * (n - 1), 1)

    nb = bw0 * bh0
    blk_nd = []
    blk_sd = []
    blk_series = []
    for idx in range(nb):
        if not valid_mask[idx]:
            continue
        series = [block_frames[t][idx] for t in range(n)]
        nd = sum(abs(series[t + 1] - series[t]) for t in range(n - 1)) / (n - 1)
        mu = sum(series) / n
        sd = math.sqrt(sum((v - mu) ** 2 for v in series) / n)
        blk_nd.append(nd)
        blk_sd.append(sd)
        blk_series.append((sd, idx, series))

    blk_nd_sorted = sorted(blk_nd)
    blk_sd_sorted = sorted(blk_sd)
    m = len(blk_nd_sorted)
    if m == 0:
        raise ValueError("all blocks were masked out")

    def pct(arr, q):
        return arr[min(len(arr) - 1, int(round(q * (len(arr) - 1))))]

    mean_blk_nd = sum(blk_nd) / m
    p95_blk_nd = pct(blk_nd_sorted, 0.95)
    p99_blk_nd = pct(blk_nd_sorted, 0.99)
    max_blk_nd = blk_nd_sorted[-1]
    mean_blk_sd = sum(blk_sd) / m
    p99_blk_sd = pct(blk_sd_sorted, 0.99)
    coherence = (mean_blk_nd / pixel_neighbor_diff) if pixel_neighbor_diff > 1e-9 else 0.0

    blk_series.sort(key=lambda item: item[0], reverse=True)
    top_k = max(1, min(64, m // 50))
    top_series = [item[2] for item in blk_series[:top_k] if item[0] > 1e-6]
    dom_period, dom_share = dominant_period(top_series)

    hotspots = []
    for sd, idx, series in blk_series[:5]:
        bx, by = idx % bw0, idx // bw0
        nd = sum(abs(series[t + 1] - series[t]) for t in range(n - 1)) / (n - 1)
        hotspots.append({
            "x": bx * block,
            "y": by * block,
            "block": block,
            "mean_luma": round(sum(series) / n, 3),
            "temporal_std": round(sd, 4),
            "neighbor_diff": round(nd, 4),
            "range": round(max(series) - min(series), 4),
        })

    # Headline scalar flicker score: p99 of block-level neighbor-frame absolute luma delta (0..255).
    score = p99_blk_nd

    return {
        "frames": n,
        "size": [w0, h0],
        "block": block,
        "flicker_score": round(score, 4),
        "block_neighbor_diff_mean": round(mean_blk_nd, 4),
        "block_neighbor_diff_p95": round(p95_blk_nd, 4),
        "block_neighbor_diff_p99": round(p99_blk_nd, 4),
        "block_neighbor_diff_max": round(max_blk_nd, 4),
        "block_temporal_std_mean": round(mean_blk_sd, 4),
        "block_temporal_std_p99": round(p99_blk_sd, 4),
        "pixel_neighbor_diff_mean": round(pixel_neighbor_diff, 4),
        "spatial_coherence": round(coherence, 4),
        "dominant_period_frames": round(dom_period, 3) if dom_period is not None else None,
        "dominant_period_power_share": round(dom_share, 4),
        "top_hotspots": hotspots,
    }


def collect_paths(inputs):
    out = []
    for raw in inputs:
        p = Path(raw)
        if p.is_dir():
            out.extend(sorted(p.glob("*.png")))
        elif any(ch in raw for ch in "*?["):
            out.extend(sorted(Path(m) for m in glob.glob(raw)))
        else:
            out.append(p)
    return out


def main(argv=None):
    ap = argparse.ArgumentParser(description="Compute a single flicker score for a sequence of static-camera PNG frames.")
    ap.add_argument("inputs", nargs="+", help="Directory of PNGs, glob pattern, or ordered list of PNG files")
    ap.add_argument("--block", type=int, default=8, help="Spatial averaging block size in pixels (default: 8)")
    ap.add_argument("--mask", action="append", default=[], help="Exclude rectangle x0,y0,x1,y1 (e.g. FPS overlay); repeatable")
    ap.add_argument("--json", type=Path, help="Optional path to write full JSON metrics")
    args = ap.parse_args(argv)

    paths = collect_paths(args.inputs)
    masks = parse_masks(args.mask)
    result = measure_sequence(paths, block=args.block, masks=masks)
    if args.json:
        args.json.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")

    print(f"FLICKER_SCORE={result['flicker_score']:.4f}")
    print(
        f"frames={result['frames']} size={result['size'][0]}x{result['size'][1]} block={result['block']} "
        f"blk_nd(mean/p95/p99/max)={result['block_neighbor_diff_mean']:.4f}/"
        f"{result['block_neighbor_diff_p95']:.4f}/{result['block_neighbor_diff_p99']:.4f}/"
        f"{result['block_neighbor_diff_max']:.4f} "
        f"pix_nd={result['pixel_neighbor_diff_mean']:.4f} coherence={result['spatial_coherence']:.3f} "
        f"period={result['dominant_period_frames']} ({100*result['dominant_period_power_share']:.1f}%)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
