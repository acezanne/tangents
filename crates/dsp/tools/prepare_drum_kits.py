#!/usr/bin/env python3
"""Regenerate the Drum Sampler's bundled kits in `crates/dsp/assets/drum_kits/`.

Usage (run from the repo root; python3 standard library only):

    python3 -I crates/dsp/tools/prepare_drum_kits.py --cache /some/empty/dir
    python3 -I crates/dsp/tools/prepare_drum_kits.py --cache DIR --measure

The samples are the TR8 folder of https://github.com/MckAudio/MckSamplePacks
(CC0-1.0), pinned at `COMMIT` below. Only the files named in `KITS` are
fetched with curl (into `--cache`, reused when already there), together with the
upstream LICENSE and TR8/README.md for provenance.

`KITS` is the one place the pads are chosen: to re-pick a sound by ear, change
its file there (the alternates column lists the other takes the set has) and
run the script again. It rewrites every `<kit>/<pad>.wav`, the copied LICENSE
and README.md (the provenance and pad tables, generated from `KITS`).

Processing, per file (no per-hit normalisation: a kit keeps its balance):
  1. decode the upstream WAV (PCM 16/24/32-bit int or 32/64-bit float), mix to
     mono if it is not;
  2. onset = first sample within ONSET_DB of the file's peak; keep PREROLL_MS
     before it, with a raised-cosine fade-in over that pre-roll;
  3. end = last 5 ms window whose RMS is above max(peak + TAIL_REL_DB,
     TAIL_ABS_DBFS); a raised-cosine fade-out over the last FADE_MS (or 10% of
     the hit, if shorter) ends there;
  4. one gain per kit (`KIT_GAIN_DB`) plus documented per-pad trims
     (`PAD_TRIM_DB`, empty unless a pad is wildly off);
  5. write mono 48 kHz 24-bit PCM (rounded to nearest; 24-bit needs no dither).

`--measure` prints peak and RMS (over the kept hit) per file and writes nothing.
"""

from __future__ import annotations

import argparse
import math
import shutil
import struct
import subprocess
import sys
from pathlib import Path

REPO = "MckAudio/MckSamplePacks"
COMMIT = "5db40e8fe26785c256845a5bb38921b2654a887f"
RAW = f"https://raw.githubusercontent.com/{REPO}/{COMMIT}/"
OUT = Path(__file__).resolve().parent.parent / "assets" / "drum_kits"

RATE = 48_000
ONSET_DB = -30.0
PREROLL_MS = 0.5
TAIL_REL_DB = -60.0
TAIL_ABS_DBFS = -72.0
FADE_MS = 20.0

PADS = ["bd", "sd", "rim", "cp", "lt", "mt", "ht", "hh", "oh", "rd", "cr", "tb", "sh", "cb"]

# kit -> pad -> (upstream path under TR8/, borrowed-from note or "", alternates in the set)
KITS: dict[str, dict[str, tuple[str, str, str]]] = {
    "tg_808": {
        "bd": ("BD/001_808_Bass_Drum_1.wav", "", "BD/002, 003; long: BD/007, 008"),
        "sd": ("SD/001_808_Snare_Drum_1.wav", "", "SD/002, 003, 004"),
        "rim": ("PERC/008_808_Rim_Shot.wav", "", "claves: PERC/010, 011"),
        "cp": ("PERC/017_808_Hand_Clap.wav", "", "long: PERC/018; noise clap: PERC/022, 023"),
        "lt": ("TOMS/001_808_Low_Tom.wav", "", "short: TOMS/004; long: TOMS/007; conga: TOMS/019; noise tom: TOMS/031"),
        "mt": ("TOMS/002_808_Mid_Tom.wav", "", "short: TOMS/005; long: TOMS/008; conga: TOMS/020; noise tom: TOMS/032"),
        "ht": ("TOMS/003_808_High_Tom.wav", "", "short: TOMS/006; long: TOMS/009; conga: TOMS/021; noise tom: TOMS/033"),
        "hh": ("HATS/002_808_Closed_HiHat.wav", "", "short: HATS/004"),
        "oh": ("HATS/001_808_Open_HiHat.wav", "", "short: HATS/003; long: HATS/005, 006"),
        "rd": ("HATS/026_909_Ride_Cymbal.wav", "909 (no 808 ride in the set)", "short: HATS/027; 707: HATS/028"),
        "cr": ("HATS/017_808_Crash_Cymbal.wav", "", "short: HATS/018; long: HATS/019"),
        "tb": ("PERC/036_707_Tambourine.wav", "707 (no 808 tambourine)", "-"),
        "sh": ("PERC/026_808_Maracas.wav", "", "long: PERC/027; 727 cabasa: PERC/028"),
        "cb": ("PERC/033_808_Cowbell.wav", "", "long: PERC/034"),
    },
    "tg_909": {
        "bd": ("BD/004_909_Bass_Drum_1.wav", "", "BD/005, 006; attack: BD/012, 013, 014"),
        "sd": ("SD/005_909_Snare_Drum_1.wav", "", "SD/006, 007; attack: SD/011, 012"),
        "rim": ("PERC/009_909_Rim_Shot.wav", "", "-"),
        "cp": ("PERC/019_909_Hand_Clap.wav", "", "long: PERC/020"),
        "lt": ("TOMS/010_909_Low_Tom.wav", "", "short: TOMS/013; long: TOMS/016"),
        "mt": ("TOMS/011_909_Mid_Tom.wav", "", "short: TOMS/014; long: TOMS/017"),
        "ht": ("TOMS/012_909_High_Tom.wav", "", "short: TOMS/015; long: TOMS/018"),
        "hh": ("HATS/008_909_Closed_HiHat.wav", "", "short: HATS/010"),
        "oh": ("HATS/007_909_Open_HiHat.wav", "", "short: HATS/009"),
        "rd": ("HATS/026_909_Ride_Cymbal.wav", "", "short: HATS/027"),
        "cr": ("HATS/020_909_Crash_Cymbal.wav", "", "short: HATS/021"),
        "tb": ("PERC/036_707_Tambourine.wav", "707 (no 909 tambourine)", "-"),
        "sh": ("PERC/026_808_Maracas.wav", "808 maracas (no 909 shaker)", "long: PERC/027; 727 cabasa: PERC/028"),
        "cb": ("PERC/033_808_Cowbell.wav", "808 (no 909 cowbell)", "long: PERC/034"),
    },
    "tg_707": {
        "bd": ("BD/009_707_Bass_Drum_1.wav", "", "BD/010, 011"),
        "sd": ("SD/008_707_Snare_Dum_1.wav", "", "SD/009, 010"),
        "rim": ("PERC/012_707_Rim_Shot.wav", "", "short: PERC/013"),
        "cp": ("PERC/021_707_Hand_Clap.wav", "", "-"),
        "lt": ("TOMS/025_707_Low_Tom.wav", "", "short: TOMS/028"),
        "mt": ("TOMS/026_707_Mid_Tom.wav", "", "short: TOMS/029"),
        "ht": ("TOMS/027_707_High_Tom.wav", "", "short: TOMS/030"),
        "hh": ("HATS/012_707_Closed_HiHat.wav", "", "-"),
        "oh": ("HATS/011_707_Open_HiHat.wav", "", "-"),
        "rd": ("HATS/028_707_Ride_Cymbal.wav", "", "short: HATS/029"),
        "cr": ("HATS/022_707_Crash_Cymbal.wav", "", "short: HATS/023"),
        "tb": ("PERC/036_707_Tambourine.wav", "", "-"),
        "sh": ("PERC/028_727_Cabasa.wav", "727 cabasa (no 707 shaker)", "808 maracas: PERC/026, 027"),
        "cb": ("PERC/033_808_Cowbell.wav", "808 (no 707 cowbell in the set)", "long: PERC/034"),
    },
    "tg_606": {
        "bd": ("BD/015_606_Bass_Drum_1.wav", "", "BD/016, 017"),
        "sd": ("SD/013_606_Snare_Drum_1.wav", "", "SD/014, 015, 016"),
        "rim": ("PERC/008_808_Rim_Shot.wav", "808 (no 606 rim)", "909: PERC/009; 707: PERC/012"),
        "cp": ("PERC/017_808_Hand_Clap.wav", "808 (no 606 clap)", "808 long: PERC/018; 909: PERC/019"),
        "lt": ("TOMS/034_606_Floor_Tom.wav", "", "long: TOMS/037"),
        "mt": ("TOMS/035_606_Low_Tom.wav", "", "long: TOMS/038"),
        "ht": ("TOMS/036_606_High_Tom.wav", "", "long: TOMS/039"),
        "hh": ("HATS/014_606_Closed_HiHat.wav", "", "long: HATS/016"),
        "oh": ("HATS/013_606_Open_HiHat.wav", "", "long: HATS/015"),
        "rd": ("HATS/026_909_Ride_Cymbal.wav", "909 (no 606 ride)", "909 short: HATS/027; 707: HATS/028; 606 cymbal short: HATS/025"),
        "cr": ("HATS/024_606_Cymbal.wav", "", "short: HATS/025"),
        "tb": ("PERC/036_707_Tambourine.wav", "707 (no 606 tambourine)", "-"),
        "sh": ("PERC/026_808_Maracas.wav", "808 maracas (no 606 shaker)", "long: PERC/027; 727 cabasa: PERC/028"),
        "cb": ("PERC/033_808_Cowbell.wav", "808 (no 606 cowbell)", "long: PERC/034"),
    },
}

# One gain per kit, in dB (see README: measured levels).
KIT_GAIN_DB: dict[str, float] = {"tg_808": 0.0, "tg_909": 0.0, "tg_707": 0.0, "tg_606": 0.0}
# Per-pad trims in dB, (kit, pad) -> dB; only for a pad that is wildly off. Each is listed in README.
PAD_TRIM_DB: dict[tuple[str, str], float] = {}

LABELS = {"tg_808": "tg-808", "tg_909": "tg-909", "tg_707": "tg-707", "tg_606": "tg-606"}
PAD_NAMES = {
    "bd": "bass drum",
    "sd": "snare",
    "rim": "rim shot",
    "cp": "clap",
    "lt": "low tom",
    "mt": "mid tom",
    "ht": "high tom",
    "hh": "closed hat",
    "oh": "open hat",
    "rd": "ride",
    "cr": "crash",
    "tb": "tambourine",
    "sh": "shaker",
    "cb": "cowbell",
}
NOTES = {
    "bd": "36, 35",
    "sd": "38, 40",
    "rim": "37",
    "cp": "39",
    "lt": "41, 43, 45",
    "mt": "47, 48",
    "ht": "50",
    "hh": "42, 44",
    "oh": "46",
    "rd": "51, 59",
    "cr": "49, 57",
    "tb": "54",
    "sh": "70, 82",
    "cb": "56",
}


def db(x: float) -> float:
    return 20.0 * math.log10(x) if x > 0 else -math.inf


def fetch(cache: Path, rel: str) -> Path:
    dst = cache / rel
    if not dst.exists():
        dst.parent.mkdir(parents=True, exist_ok=True)
        # curl rather than urllib: some Python installs ship without a CA bundle.
        subprocess.run(["curl", "-sSfL", "--max-time", "120", "-o", str(dst), RAW + rel], check=True)
    return dst


def read_wav(path: Path) -> tuple[int, list[float]]:
    """Decodes a RIFF WAVE file to mono floats in [-1, 1]."""
    data = path.read_bytes()
    if data[:4] != b"RIFF" or data[8:12] != b"WAVE":
        raise ValueError(f"{path}: not a RIFF WAVE file")
    fmt = None
    pcm = b""
    pos = 12
    while pos + 8 <= len(data):
        cid, size = data[pos : pos + 4], struct.unpack_from("<I", data, pos + 4)[0]
        body = data[pos + 8 : pos + 8 + size]
        if cid == b"fmt ":
            fmt = struct.unpack_from("<HHIIHH", body)
            if fmt[0] == 0xFFFE and len(body) >= 26:  # WAVE_FORMAT_EXTENSIBLE: subformat tag
                fmt = (struct.unpack_from("<H", body, 24)[0],) + fmt[1:]
        elif cid == b"data":
            pcm = body
        pos += 8 + size + (size & 1)
    if fmt is None:
        raise ValueError(f"{path}: no fmt chunk")
    tag, ch, rate, _, align, bits = fmt
    width = bits // 8
    n = len(pcm) // align
    out = []
    for i in range(n):
        acc = 0.0
        for c in range(ch):
            o = i * align + c * width
            b = pcm[o : o + width]
            if tag == 3 and width == 4:
                v = struct.unpack("<f", b)[0]
            elif tag == 3 and width == 8:
                v = struct.unpack("<d", b)[0]
            elif tag == 1 and width == 2:
                v = struct.unpack("<h", b)[0] / 32768.0
            elif tag == 1 and width == 3:
                v = int.from_bytes(b, "little", signed=True) / 8388608.0
            elif tag == 1 and width == 4:
                v = struct.unpack("<i", b)[0] / 2147483648.0
            else:
                raise ValueError(f"{path}: unsupported format tag {tag}, {bits} bits")
            acc += v
        out.append(acc / ch)
    return rate, out


def write_wav24(path: Path, rate: int, x: list[float]) -> None:
    frames = bytearray()
    for v in x:
        q = max(-8388608, min(8388607, round(v * 8388608.0)))
        frames += q.to_bytes(3, "little", signed=True)
    hdr = b"RIFF" + struct.pack("<I", 36 + len(frames)) + b"WAVE"
    hdr += b"fmt " + struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 3, 3, 24)
    hdr += b"data" + struct.pack("<I", len(frames))
    path.write_bytes(hdr + bytes(frames) + (b"\0" if len(frames) & 1 else b""))


def trim(x: list[float], rate: int) -> list[float]:
    peak = max(abs(v) for v in x)
    if peak == 0.0:
        raise ValueError("silent file")
    onset_lvl = peak * 10 ** (ONSET_DB / 20)
    onset = next(i for i, v in enumerate(x) if abs(v) >= onset_lvl)
    pre = int(rate * PREROLL_MS / 1000)
    start = max(0, onset - pre)
    win = int(rate * 0.005)
    floor = max(peak * 10 ** (TAIL_REL_DB / 20), 10 ** (TAIL_ABS_DBFS / 20))
    end = onset + win
    for w in range(onset, len(x), win):
        seg = x[w : w + win]
        if math.sqrt(sum(v * v for v in seg) / len(seg)) > floor:
            end = min(len(x), w + win)
    y = x[start:end]
    fin = onset - start
    for i in range(fin):
        y[i] *= 0.5 - 0.5 * math.cos(math.pi * i / fin)
    fade = min(int(rate * FADE_MS / 1000), max(1, len(y) // 10))
    for i in range(fade):
        y[len(y) - fade + i] *= 0.5 + 0.5 * math.cos(math.pi * (i + 1) / fade)
    return y


def stats(y: list[float]) -> tuple[float, float]:
    return db(max(abs(v) for v in y)), db(math.sqrt(sum(v * v for v in y) / len(y)))


def readme(rows: dict[str, list[tuple[str, float, float, float]]], total: int) -> str:
    out = [
        "# Drum Sampler kits",
        "",
        "Bundled with the Drum Sampler (`drum_sampler`, `crates/dsp/src/plugins/drum_sampler.rs`), which",
        "embeds these files with `include_bytes!`. Generated by `crates/dsp/tools/prepare_drum_kits.py`;",
        "edit the `KITS` table there and re-run it to re-pick a sound. Do not edit this file by hand.",
        "",
        "## Source and licence",
        "",
        f"- Source: https://github.com/{REPO}, folder `TR8`, commit `{COMMIT}`.",
        "- Licence: CC0-1.0 (public domain dedication), upstream `LICENSE` copied here as `LICENSE`.",
        "- Recordist's statement (upstream `TR8/README.md`): \"I recorded all one-shot sample sounds of the",
        "  TR8 with a ZOOM U-24 and the MckRecord utility.\" The recordings are of the repository owner's",
        "  own Roland TR-8, a drum machine modelling the TR-808, TR-909, TR-707/727 and TR-606.",
        "- The kit names (tg-808, tg-909, tg-707, tg-606) only say which modelled machine a kit's",
        "  sounds come from; no trademark is used in code or interface text.",
        "",
        "## Processing",
        "",
        "Upstream files are mono 48 kHz 24-bit PCM, 1.2-2.5 s each, and every one is already",
        "peak-normalised to -1 dBFS upstream: the recordings carry no kit-internal balance to keep, so",
        "no kit gain is applied here and the balance is left to the instrument's per-pad level",
        "parameters (all 0 dB by default). Per file:",
        f"trim leading silence to a {PREROLL_MS} ms pre-roll (onset = first sample within {abs(ONSET_DB):.0f} dB of",
        "the peak) with a raised-cosine fade-in over the pre-roll; trim the tail after the last 5 ms",
        f"window above max(peak {TAIL_REL_DB:.0f} dB, {TAIL_ABS_DBFS:.0f} dBFS) with a raised-cosine fade-out of",
        f"{FADE_MS:.0f} ms (10% of the hit when shorter); write mono 48 kHz 24-bit PCM. No per-hit normalisation.",
        "",
        "Gain: " + ", ".join(f"{LABELS[k]} {g:+.1f} dB" for k, g in KIT_GAIN_DB.items()) + ".",
        "Per-pad trims: " + (", ".join(f"{LABELS[k]} {p} {g:+.1f} dB" for (k, p), g in PAD_TRIM_DB.items()) or "none") + ".",
        "",
        f"Total size of the WAV files: {total / 1e6:.2f} MB.",
        "",
        "## Kits",
        "",
        "Files are `TR8/<path>` upstream. Peak and RMS are measured on the prepared file (RMS over the",
        "whole kept hit, so long tails read lower). Alternates are other takes in the set, by number.",
    ]
    for kit, pads in KITS.items():
        out += ["", f"### {LABELS[kit]}", "", "| pad | notes | file | borrowed from | peak dBFS | RMS dBFS | length s | alternates |", "|---|---|---|---|---|---|---|---|"]
        for pad, (pk, rms, secs) in zip(PADS, [(r[1], r[2], r[3]) for r in rows[kit]]):
            src, borrowed, alts = pads[pad]
            out.append(f"| {pad} ({PAD_NAMES[pad]}) | {NOTES[pad]} | `{src}` | {borrowed or '-'} | {pk:.1f} | {rms:.1f} | {secs:.2f} | {alts} |")
    return "\n".join(out) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--cache", type=Path, required=True, help="directory for the downloaded upstream files")
    ap.add_argument("--measure", action="store_true", help="print levels, write nothing")
    a = ap.parse_args()
    for kit, pads in KITS.items():
        assert list(pads) == PADS, kit
    meta = {rel: fetch(a.cache, rel) for rel in ("LICENSE", "TR8/README.md")}
    rows: dict[str, list[tuple[str, float, float, float]]] = {}
    total = 0
    for kit, pads in KITS.items():
        rows[kit] = []
        if not a.measure:
            (OUT / kit).mkdir(parents=True, exist_ok=True)
        for pad in PADS:
            src = pads[pad][0]
            rate, x = read_wav(fetch(a.cache, "TR8/" + src))
            if rate != RATE:
                raise ValueError(f"{src}: {rate} Hz, expected {RATE}")
            raw_pk, _ = stats(x)
            y = trim(x, rate)
            g = 10 ** ((KIT_GAIN_DB[kit] + PAD_TRIM_DB.get((kit, pad), 0.0)) / 20)
            y = [v * g for v in y]
            pk, rms = stats(y)
            rows[kit].append((pad, pk, rms, len(y) / rate))
            print(f"{LABELS[kit]:7} {pad:4} {src:36} raw {len(x) / rate:5.2f}s pk {raw_pk:6.1f} -> {len(y) / rate:5.2f}s pk {pk:6.1f} rms {rms:6.1f}")
            if not a.measure:
                dst = OUT / kit / f"{pad}.wav"
                write_wav24(dst, rate, y)
                total += dst.stat().st_size
    if not a.measure:
        shutil.copyfile(meta["LICENSE"], OUT / "LICENSE")
        (OUT / "README.md").write_text(readme(rows, total))
        print(f"wrote {OUT} ({total / 1e6:.2f} MB of WAV)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
