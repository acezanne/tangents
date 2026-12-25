#!/usr/bin/env python3
"""Regenerate the Drum Sampler's bundled kits in `crates/dsp/assets/drum_kits/`.

Usage (run from the repo root; python3 standard library only):

    python3 -I crates/dsp/tools/prepare_drum_kits.py --cache /some/empty/dir
    python3 -I crates/dsp/tools/prepare_drum_kits.py --live-src corpus/drums-acoustic
    (either, both, or with --measure: levels only, nothing written)

Two sources, prepared independently: without `--cache` the drum-machine kits' files are left as
they are, without `--live-src` tg-live's are (README.md and table.rs are always rewritten, their
levels measured from the prepared files). The acoustic kit tg-live has its own table and steps,
see `LIVE` below. The rest of this text is about the four drum-machine kits.

The samples are the TR8 folder of https://github.com/MckAudio/MckSamplePacks
(CC0-1.0), pinned at `COMMIT` below. Only the files named in `KITS` are
fetched with curl (into `--cache`, reused when already there), together with the
upstream LICENSE and TR8/README.md for provenance.

`KITS` is the one place the pads and their variations are chosen: to re-pick a
sound by ear, change its file there and run the script again. Each upstream file
used is prepared once into `<GROUP>/<file>.wav` (the upstream path under TR8/),
however many pads or kits use it. The script rewrites those files, the copied
LICENSE, README.md (the provenance and pad tables) and the drum sampler's
generated table `crates/dsp/src/plugins/drum_sampler/table.rs` (the files it
embeds and, per kit and pad, its variations' names and files); a prepared file
no longer used is deleted.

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
import array
import math
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = "MckAudio/MckSamplePacks"
COMMIT = "5db40e8fe26785c256845a5bb38921b2654a887f"
RAW = f"https://raw.githubusercontent.com/{REPO}/{COMMIT}/"
OUT = Path(__file__).resolve().parent.parent / "assets" / "drum_kits"
TABLE = Path(__file__).resolve().parent.parent / "src" / "plugins" / "drum_sampler" / "table.rs"

RATE = 48_000
ONSET_DB = -30.0
PREROLL_MS = 0.5
TAIL_REL_DB = -60.0
TAIL_ABS_DBFS = -72.0
FADE_MS = 20.0

PADS = ["bd", "sd", "rim", "cp", "lt", "mt", "ht", "hh", "oh", "rd", "cr", "tb", "sh", "cb"]

# kit -> pad -> (upstream path under TR8/, borrowed-from note or "", its variations).
# The variations are the pad's other takes in the set, (short name, upstream path), after its own
# sound (variation 0, named "1"): the drum sampler's per-pad `<pad>_var` parameter picks one.
# Names are short and lowercase (the app shows them); a file several pads or kits use is stored once.
KITS: dict[str, dict[str, tuple[str, str, list[tuple[str, str]]]]] = {
    "tg_808": {
        "bd": (
            "BD/001_808_Bass_Drum_1.wav",
            "",
            [("2", "BD/002_808_Bass_Drum_2.wav"), ("3", "BD/003_808_Bass_Drum_3.wav"), ("long", "BD/007_808_Bass_Drum_Long_1.wav"), ("long 2", "BD/008_808_Bass_Drum_Long_2.wav")],
        ),
        "sd": (
            "SD/001_808_Snare_Drum_1.wav",
            "",
            [("2", "SD/002_808_Snare_Drum_2.wav"), ("3", "SD/003_808_Snare_Drum_3.wav"), ("4", "SD/004_808_Snare_Drum_4.wav")],
        ),
        "rim": (
            "PERC/008_808_Rim_Shot.wav",
            "",
            [("claves", "PERC/010_808_Claves_1.wav"), ("claves 2", "PERC/011_808_Claves_2.wav")],
        ),
        "cp": (
            "PERC/017_808_Hand_Clap.wav",
            "",
            [("long", "PERC/018_808_Hand_Clap_Long.wav"), ("noise", "PERC/022_808_Noise_Clap.wav"), ("noise long", "PERC/023_808_Noise_Clap_Long.wav")],
        ),
        "lt": (
            "TOMS/001_808_Low_Tom.wav",
            "",
            [("short", "TOMS/004_808_Low_Tom_Short.wav"), ("long", "TOMS/007_808_Low_Tom_Long.wav"), ("conga", "TOMS/019_808_Low_Conga.wav"), ("noise", "TOMS/031_808_NoiseTom_Low.wav")],
        ),
        "mt": (
            "TOMS/002_808_Mid_Tom.wav",
            "",
            [("short", "TOMS/005_808_Mid_Tom_Short.wav"), ("long", "TOMS/008_808_Mid_Tom_Long.wav"), ("conga", "TOMS/020_808_Mid_Conga.wav"), ("noise", "TOMS/032_808_NoiseTom_Mid.wav")],
        ),
        "ht": (
            "TOMS/003_808_High_Tom.wav",
            "",
            [("short", "TOMS/006_808_High_Tom_Short.wav"), ("long", "TOMS/009_808_High_Tom_Long.wav"), ("conga", "TOMS/021_808_High_Conga.wav"), ("noise", "TOMS/033_808_NoiseTom_High.wav")],
        ),
        "hh": (
            "HATS/002_808_Closed_HiHat.wav",
            "",
            [("short", "HATS/004_808_Closed_HiHat_Short.wav")],
        ),
        "oh": (
            "HATS/001_808_Open_HiHat.wav",
            "",
            [("short", "HATS/003_808_Open_HiHat_Short.wav"), ("long", "HATS/005_808_Open_HiHat_Long.wav"), ("long 2", "HATS/006_808_Open_HiHat_Long.wav")],
        ),
        "rd": (
            "HATS/026_909_Ride_Cymbal.wav",
            "909 (no 808 ride in the set)",
            [("short", "HATS/027_909_Ride_Cymbal_Short.wav"), ("2", "HATS/028_707_Ride_Cymbal.wav")],
        ),
        "cr": (
            "HATS/017_808_Crash_Cymbal.wav",
            "",
            [("short", "HATS/018_808_Crash_Cymbal_Short.wav"), ("long", "HATS/019_808_Crash_Cymbal_Long.wav")],
        ),
        "tb": ("PERC/036_707_Tambourine.wav", "707 (no 808 tambourine)", []),
        "sh": (
            "PERC/026_808_Maracas.wav",
            "",
            [("long", "PERC/027_808_Maracas_Long.wav"), ("cabasa", "PERC/028_727_Cabasa.wav")],
        ),
        "cb": (
            "PERC/033_808_Cowbell.wav",
            "",
            [("long", "PERC/034_808_Cowbell_Long.wav")],
        ),
    },
    "tg_909": {
        "bd": (
            "BD/004_909_Bass_Drum_1.wav",
            "",
            [("2", "BD/005_909_Bass_Drum_2.wav"), ("3", "BD/006_909_Bass_Drum_3.wav"), ("attack", "BD/012_909_AttackBD_1.wav"), ("attack 2", "BD/013_909_AttackBD_2.wav"), ("attack 3", "BD/014_909_AttackBD_3.wav")],
        ),
        "sd": (
            "SD/005_909_Snare_Drum_1.wav",
            "",
            [("2", "SD/006_909_Snare_Drum_2.wav"), ("3", "SD/007_909_Snare_Drum_3.wav"), ("attack", "SD/011_909_AttackSD_1.wav"), ("attack 2", "SD/012_909_AttackSD_2.wav")],
        ),
        "rim": ("PERC/009_909_Rim_Shot.wav", "", []),
        "cp": (
            "PERC/019_909_Hand_Clap.wav",
            "",
            [("long", "PERC/020_909_Hand_Clap_Long.wav")],
        ),
        "lt": (
            "TOMS/010_909_Low_Tom.wav",
            "",
            [("short", "TOMS/013_909_Low_Tom_Short.wav"), ("long", "TOMS/016_909_Low_Tom_Long.wav")],
        ),
        "mt": (
            "TOMS/011_909_Mid_Tom.wav",
            "",
            [("short", "TOMS/014_909_Mid_Tom_Short.wav"), ("long", "TOMS/017_909_Mid_Tom_Long.wav")],
        ),
        "ht": (
            "TOMS/012_909_High_Tom.wav",
            "",
            [("short", "TOMS/015_909_High_Tom_Short.wav"), ("long", "TOMS/018_909_High_Tom_Long.wav")],
        ),
        "hh": (
            "HATS/008_909_Closed_HiHat.wav",
            "",
            [("short", "HATS/010_909_Closed_HiHat_Short.wav")],
        ),
        "oh": (
            "HATS/007_909_Open_HiHat.wav",
            "",
            [("short", "HATS/009_909_Open_HiHat_Short.wav")],
        ),
        "rd": (
            "HATS/026_909_Ride_Cymbal.wav",
            "",
            [("short", "HATS/027_909_Ride_Cymbal_Short.wav")],
        ),
        "cr": (
            "HATS/020_909_Crash_Cymbal.wav",
            "",
            [("short", "HATS/021_909_Crash_Cymbal_Short.wav")],
        ),
        "tb": ("PERC/036_707_Tambourine.wav", "707 (no 909 tambourine)", []),
        "sh": (
            "PERC/026_808_Maracas.wav",
            "808 maracas (no 909 shaker)",
            [("long", "PERC/027_808_Maracas_Long.wav"), ("cabasa", "PERC/028_727_Cabasa.wav")],
        ),
        "cb": (
            "PERC/033_808_Cowbell.wav",
            "808 (no 909 cowbell)",
            [("long", "PERC/034_808_Cowbell_Long.wav")],
        ),
    },
    "tg_707": {
        "bd": (
            "BD/009_707_Bass_Drum_1.wav",
            "",
            [("2", "BD/010_707_Bass_Drum_2.wav"), ("3", "BD/011_707_Bass_Drum_3.wav")],
        ),
        "sd": (
            "SD/008_707_Snare_Dum_1.wav",
            "",
            [("2", "SD/009_707_Snare_Dum_2.wav"), ("3", "SD/010_707_Snare_Dum_3.wav")],
        ),
        "rim": (
            "PERC/012_707_Rim_Shot.wav",
            "",
            [("short", "PERC/013_707_Rim_Shot_Short.wav")],
        ),
        "cp": ("PERC/021_707_Hand_Clap.wav", "", []),
        "lt": (
            "TOMS/025_707_Low_Tom.wav",
            "",
            [("short", "TOMS/028_707_Low_Tom_Short.wav")],
        ),
        "mt": (
            "TOMS/026_707_Mid_Tom.wav",
            "",
            [("short", "TOMS/029_707_Mid_Tom_Short.wav")],
        ),
        "ht": (
            "TOMS/027_707_High_Tom.wav",
            "",
            [("short", "TOMS/030_707_High_Tom_Short.wav")],
        ),
        "hh": ("HATS/012_707_Closed_HiHat.wav", "", []),
        "oh": ("HATS/011_707_Open_HiHat.wav", "", []),
        "rd": (
            "HATS/028_707_Ride_Cymbal.wav",
            "",
            [("short", "HATS/029_707_Ride_Cymbal_Short.wav")],
        ),
        "cr": (
            "HATS/022_707_Crash_Cymbal.wav",
            "",
            [("short", "HATS/023_707_Crash_Cymbal_Short.wav")],
        ),
        "tb": ("PERC/036_707_Tambourine.wav", "", []),
        "sh": (
            "PERC/028_727_Cabasa.wav",
            "727 cabasa (no 707 shaker)",
            [("maracas", "PERC/026_808_Maracas.wav"), ("maracas long", "PERC/027_808_Maracas_Long.wav")],
        ),
        "cb": (
            "PERC/033_808_Cowbell.wav",
            "808 (no 707 cowbell in the set)",
            [("long", "PERC/034_808_Cowbell_Long.wav")],
        ),
    },
    "tg_606": {
        "bd": (
            "BD/015_606_Bass_Drum_1.wav",
            "",
            [("2", "BD/016_606_Bass_Drum_2.wav"), ("3", "BD/017_606_Bass_Drum_3.wav")],
        ),
        "sd": (
            "SD/013_606_Snare_Drum_1.wav",
            "",
            [("2", "SD/014_606_Snare_Drum_2.wav"), ("3", "SD/015_606_Snare_Drum_3.wav"), ("4", "SD/016_606_Snare_Drum_4.wav")],
        ),
        "rim": (
            "PERC/008_808_Rim_Shot.wav",
            "808 (no 606 rim)",
            [("2", "PERC/009_909_Rim_Shot.wav"), ("3", "PERC/012_707_Rim_Shot.wav"), ("claves", "PERC/010_808_Claves_1.wav"), ("claves 2", "PERC/011_808_Claves_2.wav")],
        ),
        "cp": (
            "PERC/017_808_Hand_Clap.wav",
            "808 (no 606 clap)",
            [("long", "PERC/018_808_Hand_Clap_Long.wav"), ("2", "PERC/019_909_Hand_Clap.wav"), ("noise", "PERC/022_808_Noise_Clap.wav"), ("noise long", "PERC/023_808_Noise_Clap_Long.wav")],
        ),
        "lt": (
            "TOMS/034_606_Floor_Tom.wav",
            "",
            [("long", "TOMS/037_606_Floor_Tom_Long.wav")],
        ),
        "mt": (
            "TOMS/035_606_Low_Tom.wav",
            "",
            [("long", "TOMS/038_606_Low_Tom_Long.wav")],
        ),
        "ht": (
            "TOMS/036_606_High_Tom.wav",
            "",
            [("long", "TOMS/039_606_High_Tom_Long.wav")],
        ),
        "hh": (
            "HATS/014_606_Closed_HiHat.wav",
            "",
            [("long", "HATS/016_606_Closed_HiHat_Long.wav")],
        ),
        "oh": (
            "HATS/013_606_Open_HiHat.wav",
            "",
            [("long", "HATS/015_606_Open_HiHat_Long.wav")],
        ),
        "rd": (
            "HATS/026_909_Ride_Cymbal.wav",
            "909 (no 606 ride)",
            [("short", "HATS/027_909_Ride_Cymbal_Short.wav"), ("2", "HATS/028_707_Ride_Cymbal.wav"), ("3", "HATS/025_606_Cymbal_Short.wav")],
        ),
        "cr": (
            "HATS/024_606_Cymbal.wav",
            "",
            [("short", "HATS/025_606_Cymbal_Short.wav")],
        ),
        "tb": ("PERC/036_707_Tambourine.wav", "707 (no 606 tambourine)", []),
        "sh": (
            "PERC/026_808_Maracas.wav",
            "808 maracas (no 606 shaker)",
            [("long", "PERC/027_808_Maracas_Long.wav"), ("cabasa", "PERC/028_727_Cabasa.wav")],
        ),
        "cb": (
            "PERC/033_808_Cowbell.wav",
            "808 (no 606 cowbell)",
            [("long", "PERC/034_808_Cowbell_Long.wav")],
        ),
    },
}

# ---- tg-live: the acoustic kit -----------------------------------------------------------------
#
# From two CC0-1.0 multi-microphone recordings, read from a local folder (`--live-src`, laid out as
# `LIVE_ROOTS` below; nothing is fetched):
#
#   gogodze     https://github.com/sfzinstruments/karoryfer.gogodze-phu-vol-ii, release v1.001
#   virtuosity  https://github.com/sfzinstruments/virtuosity_drums, commit 9f04cf9a7345
#
# To re-pick a sound by ear, change its line in `LIVE` and run the script with `--live-src`.
# A hit is (variation name, prepared file under LIVE/, hit gain dB, cut, microphones):
#   - microphones: one entry per microphone file of the same hit (same velocity layer and round
#     robin), with its gain in dB. They are summed as recorded: no time or polarity change.
#   - hit gain: brings the hit to the pad's main hit (another kit, layer or microphone); the main
#     hit's is 0 by definition.
#   - cut: None, or (seconds kept, seconds of raised-cosine fade at its end) for long tails.
# The pad's trim (`LIVE_TRIM_DB`) and the kit's gain (`KIT_GAIN_DB`) are added to every hit.
#
# Per file: decode with macOS's /usr/bin/afconvert (FLAC and WAV, 44.1 kHz sources resampled to
# 48 kHz), average a stereo file's channels, sum the microphones with their gains, trim as the
# other kits but with LIVE_TAIL_REL_DB and LIVE_FADE_MS (a recorded room has a noise floor), cut,
# apply the gains, write.
LIVE_ROOTS = {"gogodze": "gogodze/unpacked/Gogodze_Phu_vol_II", "virtuosity": "virtuosity/repo"}
LIVE_TAIL_REL_DB = -50.0
LIVE_FADE_MS = 60.0

Mics = list[tuple[str, float]]
Take = tuple[str, str, float, "tuple[float, float] | None", Mics]


def gog(hit: str, **mics: float) -> Mics:
    """Microphones of a gogodze hit (kick, snare, oh, side, retro, front, wndw), e.g. ks_vl5_rr1."""
    return [(f"gogodze/Samples/{m}_mic/{hit}.wav", g) for m, g in mics.items()]


def vir(hit: str, **mics: float) -> Mics:
    """Microphones of a virtuosity kit hit (kickmic, snaremic, oh, mid, lofi), e.g. hh/hh_half_vl3_rr1."""
    piece, name = hit.split("/")
    return [(f"virtuosity/Samples/{m}/{piece}/{m}_{name}.flac", g) for m, g in mics.items()]


def perc(hit: str, **mics: float) -> Mics:
    """Microphones of a virtuosity percussion hit (close, oh), e.g. cowbell/Cowbell1_Normal_v3_rr1."""
    ends = {"close": "_Close", "oh": "_Overhead"}
    return [(f"virtuosity/Samples/perc/{m}/{hit}{ends[m]}.wav", g) for m, g in mics.items()]


LIVE: dict[str, tuple[str, list[Take]]] = {
    "bd": ("", [
        ("1", "kick", 0.0, None, gog("ks_vl5_rr1", kick=0, snare=-3, oh=-6)),
        ("soft", "kick_soft", 4.0, None, gog("ks_vl2_rr1", kick=0, snare=-3, oh=-6)),
        ("jazz", "kick_jazz", -6.5, None, vir("kick/kick_snoff_vl4_rr1", kickmic=0, oh=6)),
        ("lofi", "kick_lofi", -3.0, None, gog("ks_vl2_rr1", retro=0)),
    ]),
    "sd": ("", [
        ("1", "snare", 0.0, None, gog("sc_vl5_rr1", snare=0, oh=-8)),
        ("edge", "snare_edge", 0.5, None, gog("se_vl4_rr1", snare=0, oh=-8)),
        ("muted", "snare_muted", -0.5, None, vir("snare/snare_muted_vl14", snaremic=0, oh=-8)),
        ("jazz", "snare_jazz", -2.5, None, vir("snare/snare_center_vl30", snaremic=0, oh=-8)),
        ("lofi", "snare_lofi", -3.5, None, gog("sc_vl4_rr1", retro=0)),
    ]),
    "rim": ("", [
        ("1", "sidestick", 0.0, None, gog("ss_vl4_rr3", snare=0, oh=-6)),
        ("cross", "cross_stick", -5.0, None, vir("snare/snare_crossstick_vl12", snaremic=0, oh=-8)),
        ("shot", "rimshot", -14.0, None, vir("snare/snare_rimshot_vl8", snaremic=0, oh=-8)),
        ("click", "stick_click", -9.0, None, vir("snare/snare_stickshot2_vl15", snaremic=0, oh=-8)),
    ]),
    "cp": ("a snare flam, no hand clap in either source", [
        ("1", "flam_lofi", 0.0, None, vir("snare/snare_flam_vl10", lofi=0)),
        ("dry", "flam", 0.5, None, vir("snare/snare_flam_vl10", snaremic=0, oh=-8)),
        ("buzz", "buzz_lofi", 5.0, (0.6, 0.3), vir("snare/snare_buzz_vl9", lofi=0)),
        ("stick", "stick_shot_lofi", 0.5, None, vir("snare/snare_stickshot1_vl6", lofi=0)),
    ]),
    "lt": ("", [
        ("1", "low_tom", 0.0, None, gog("tl_vl4_rr1", side=0, oh=-8, front=-3)),
        ("muted", "low_tom_muted", 7.5, None, vir("ltom/ltom_muted_vl13", oh=0, snaremic=-6)),
        ("jazz", "low_tom_jazz", 2.0, (1.6, 1.0), vir("ltom/ltom_center_vl14", oh=0, snaremic=-6)),
        ("lofi", "low_tom_lofi", -5.0, None, gog("tl_vl4_rr1", retro=0)),
    ]),
    "mt": ("", [
        ("1", "mid_tom", 0.0, None, gog("tm_vl4_rr1", side=0, oh=-8, front=-3)),
        ("soft", "mid_tom_soft", -0.5, None, gog("tm_vl2_rr1", side=0, oh=-8, front=-3)),
        ("jazz", "mid_tom_jazz", 1.5, None, vir("htom/htom_offcenter_vl13", oh=0, snaremic=-6)),
        ("lofi", "mid_tom_lofi", -4.0, None, gog("tm_vl4_rr1", retro=0)),
    ]),
    "ht": ("", [
        ("1", "high_tom", 0.0, None, gog("th_vl4_rr1", side=0, oh=-8, front=-3)),
        ("jazz", "high_tom_jazz", -7.0, None, vir("htom/htom_center_vl14", oh=0, snaremic=-6)),
        ("timbale", "timbale", -3.0, None, [("virtuosity/Samples/perc/oh/timbales/timb13_vl4_rr1.wav", 0.0)]),
        ("lofi", "high_tom_lofi", -5.0, None, gog("th_vl4_rr1", retro=0)),
    ]),
    "hh": ("", [
        ("1", "hat_closed", 0.0, None, gog("hc_vl4_rr3", side=0, oh=-8)),
        ("tight", "hat_tight", 2.5, None, gog("ht_vl6_rr2", side=0, oh=-8)),
        ("foot", "hat_foot", 6.5, None, gog("hf_vl3_rr2", side=0, oh=-8)),
        ("jazz", "hat_closed_jazz", 2.5, None, vir("hh/hh_closed_vl3_rr1", oh=0, snaremic=-6)),
        ("lofi", "hat_closed_lofi", -6.0, None, gog("hc_vl4_rr3", retro=0)),
    ]),
    "oh": ("", [
        ("1", "hat_open", 0.0, (1.8, 1.4), gog("ho_vl4_rr1", side=0, oh=-8)),
        ("half open", "hat_half_open", 4.5, (1.2, 0.8), gog("hh_vl3_rr1", side=0, oh=-8)),
        ("loose", "hat_loose", 0.5, None, gog("hl_vl4_rr3", side=0, oh=-8)),
        ("jazz", "hat_open_jazz", -0.5, (1.8, 1.4), vir("hh/hh_34_vl3_rr1", oh=0, snaremic=-6)),
    ]),
    "rd": ("", [
        ("1", "ride", 0.0, (2.6, 2.0), vir("ride/ride_ride_vl3_rr1", oh=0, mid=0)),
        ("bell", "ride_bell", -5.5, (2.6, 2.0), vir("ride/ride_bell_vl3_rr1", oh=0, mid=0)),
        ("flat", "ride_flat", -2.0, (2.2, 1.7), vir("flatride/flatride_ride_vl3_rr2", oh=0, mid=0)),
        ("lofi", "ride_lofi", -2.5, (2.2, 1.7), vir("ride/ride_ride_vl3_rr1", lofi=0)),
    ]),
    "cr": ("", [
        ("1", "crash", 0.0, (3.0, 2.4), vir("crash/crash_crash_vl3_rr1", oh=0)),
        ("sizzle", "crash_sizzle", 0.5, (3.0, 2.4), vir("crash/crash_sizzle_vl3_rr1", oh=0)),
        ("flat", "crash_flat", -3.5, (2.4, 1.9), vir("flatride/flatride_crash_vl3", oh=0)),
        ("soft", "crash_soft", 3.0, (2.4, 1.9), vir("crash/crash_crash_vl2_rr1", oh=0)),
    ]),
    "tb": ("", [
        ("1", "tambourine", 0.0, None, perc("tambourine/Tamb1_Shake_rr6", close=0, oh=0)),
        ("2", "tambourine_2", 1.0, (0.5, 0.2), perc("tambourine/Tamb1_Shake_rr2", close=0, oh=0)),
        ("bells", "sleigh_bells", 3.5, None, perc("sleighbells/Sleighbells_Hit_rr2", close=0, oh=0)),
    ]),
    "sh": ("", [
        ("1", "shaker_down", 0.0, None, perc("shaker/LShaker_Shake1D_rr1", close=0, oh=0)),
        ("up", "shaker_up", 6.5, None, perc("shaker/LShaker_Shake1U_rr2", close=0, oh=0)),
        ("cabasa", "cabasa", -3.0, None, perc("cabasa/Cabasa1_Rub_v2_rr2", close=0, oh=0)),
    ]),
    "cb": ("", [
        ("1", "cowbell", 0.0, None, perc("cowbell/Cowbell1_Normal_v3_rr1", close=0, oh=0)),
        ("soft", "cowbell_soft", 10.5, None, perc("cowbell/Cowbell1_Normal_v2_rr1", close=0, oh=0)),
        ("agogo", "agogo", 17.5, None, perc("agogo/Agogo_Low_v2_rr1", close=0, oh=0)),
    ]),
}
# Per-pad trims in dB, over the kit's gain: the pads' balance.
LIVE_TRIM_DB: dict[str, float] = {
    "bd": -2.0, "sd": 4.5, "rim": 16.0, "cp": 4.0, "lt": 2.0, "mt": 5.0, "ht": 6.0,
    "hh": 17.5, "oh": 14.5, "rd": 12.5, "cr": 11.5, "tb": 11.5, "sh": 10.0, "cb": -4.5,
}  # fmt: skip

KITS["tg_live"] = {
    pad: (f"LIVE/{takes[0][1]}.wav", note, [(name, f"LIVE/{file}.wav") for name, file, *_ in takes[1:]])
    for pad, (note, takes) in LIVE.items()
}

# One gain per kit, in dB (see README: measured levels).
KIT_GAIN_DB: dict[str, float] = {"tg_808": 0.0, "tg_909": 0.0, "tg_707": 0.0, "tg_606": 0.0, "tg_live": 3.0}
# Per-pad trims in dB, (kit, pad) -> dB; only for a pad that is wildly off. Each is listed in README.
PAD_TRIM_DB: dict[tuple[str, str], float] = {("tg_live", pad): db for pad, db in LIVE_TRIM_DB.items()}

LABELS = {"tg_808": "tg-808", "tg_909": "tg-909", "tg_707": "tg-707", "tg_606": "tg-606", "tg_live": "tg-live"}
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


def trim(x: list[float], rate: int, tail_rel_db: float = TAIL_REL_DB, fade_ms: float = FADE_MS) -> list[float]:
    peak = max(abs(v) for v in x)
    if peak == 0.0:
        raise ValueError("silent file")
    onset_lvl = peak * 10 ** (ONSET_DB / 20)
    onset = next(i for i, v in enumerate(x) if abs(v) >= onset_lvl)
    pre = int(rate * PREROLL_MS / 1000)
    start = max(0, onset - pre)
    win = int(rate * 0.005)
    floor = max(peak * 10 ** (tail_rel_db / 20), 10 ** (TAIL_ABS_DBFS / 20))
    end = onset + win
    for w in range(onset, len(x), win):
        seg = x[w : w + win]
        if math.sqrt(sum(v * v for v in seg) / len(seg)) > floor:
            end = min(len(x), w + win)
    y = x[start:end]
    fin = onset - start
    for i in range(fin):
        y[i] *= 0.5 - 0.5 * math.cos(math.pi * i / fin)
    fade = min(int(rate * fade_ms / 1000), max(1, len(y) // 10))
    for i in range(fade):
        y[len(y) - fade + i] *= 0.5 + 0.5 * math.cos(math.pi * (i + 1) / fade)
    return y


def stats(y: list[float]) -> tuple[float, float]:
    return db(max(abs(v) for v in y)), db(math.sqrt(sum(v * v for v in y) / len(y)))


def read_wav_f32(path: Path) -> list[float]:
    """Decodes afconvert's 32-bit float WAVE to mono floats (channels averaged), quickly."""
    data = path.read_bytes()
    ch, pos, pcm = 1, 12, b""
    while pos + 8 <= len(data):
        cid, size = data[pos : pos + 4], struct.unpack_from("<I", data, pos + 4)[0]
        if cid == b"fmt ":
            ch, rate = struct.unpack_from("<HI", data, pos + 10)
            if rate != RATE:
                raise ValueError(f"{path}: {rate} Hz")
        elif cid == b"data":
            pcm = data[pos + 8 : pos + 8 + size]
        pos += 8 + size + (size & 1)
    v = array.array("f")
    v.frombytes(pcm[: len(pcm) // (4 * ch) * (4 * ch)])
    if sys.byteorder == "big":
        v.byteswap()
    return [sum(v[i : i + ch]) / ch for i in range(0, len(v), ch)]


def live_file(root: Path, rel: str) -> Path:
    """The local file of a source path of `LIVE`."""
    source, rest = rel.split("/", 1)
    return root / LIVE_ROOTS[source] / rest


def live_hit(root: Path, tmp: Path, cut: tuple[float, float] | None, mics: Mics) -> list[float]:
    """A tg-live hit before its gains: its microphones summed, trimmed and cut."""
    tracks = []
    for rel, gain_db in mics:
        src, dst = live_file(root, rel), tmp / "hit.wav"
        if not src.is_file():
            raise FileNotFoundError(src)
        subprocess.run(
            ["/usr/bin/afconvert", "-f", "WAVE", "-d", f"LEF32@{RATE}", "--src-complexity", "bats", "-r", "127", str(src), str(dst)],
            check=True,
        )
        g = 10 ** (gain_db / 20)
        tracks.append([v * g for v in read_wav_f32(dst)])
    y = trim([sum(vs) for vs in zip(*tracks)], RATE, LIVE_TAIL_REL_DB, LIVE_FADE_MS)
    if cut and len(y) > int(cut[0] * RATE):
        y = y[: int(cut[0] * RATE)]
        fade = int(cut[1] * RATE)
        for i in range(fade):
            y[len(y) - fade + i] *= 0.5 + 0.5 * math.cos(math.pi * (i + 1) / fade)
    return y


def variations(kit: str, pad: str) -> list[tuple[str, str]]:
    """Pad `pad` of `kit`'s variations, its own sound first (named "1")."""
    src, _, vs = KITS[kit][pad]
    return [("1", src)] + vs


def files() -> list[str]:
    """Every upstream file used, once, in the order first used (kit, pad, variation)."""
    out: list[str] = []
    for kit in KITS:
        for pad in PADS:
            for _, src in variations(kit, pad):
                if src not in out:
                    out.append(src)
    return out


def table() -> str:
    """The drum sampler's generated table (see `crates/dsp/src/plugins/drum_sampler/kits.rs`)."""
    used = files()
    most = max(len(variations(k, p)) for k in KITS for p in PADS)
    out = [
        "//! The bundled kits' files and variations. Generated by `crates/dsp/tools/prepare_drum_kits.py`",
        "//! from its `KITS` table: do not edit by hand.",
        "",
        "/// The most variations a pad has (its own sound included).",
        f"pub const MAX_VARIATIONS: usize = {most};",
        "",
        "/// Every prepared file, each once (`crates/dsp/assets/drum_kits/<path>`).",
        f"pub(super) static FILES: [&[u8]; {len(used)}] = [",
    ]
    out += [f'    include_bytes!("../../../assets/drum_kits/{src}"),' for src in used]
    out += [
        "];",
        "",
        "/// Per kit and pad (in `PADS` order): its variations, (name, index in [`FILES`]), its own",
        "/// sound first.",
        f"pub(super) static VARIATIONS: [[&[(&str, usize)]; {len(PADS)}]; {len(KITS)}] = [",
    ]
    for kit in KITS:
        out.append("    [")
        for pad in PADS:
            items = ", ".join(f'("{n}", {used.index(src)})' for n, src in variations(kit, pad))
            out.append(f"        &[{items}],")
        out.append("    ],")
    out.append("];")
    return "\n".join(out) + "\n"


def readme(prepared: dict[str, tuple[float, float, float]]) -> str:
    rows = {kit: [(pad, *prepared[pads[pad][0]]) for pad in PADS] for kit, pads in KITS.items()}
    machine = [f for f in prepared if not f.startswith("LIVE/")]
    total, count = sum((OUT / f).stat().st_size for f in machine), len(machine)
    out = [
        "# Drum Sampler kits",
        "",
        "Bundled with the Drum Sampler (`drum_sampler`, `crates/dsp/src/plugins/drum_sampler.rs`), which",
        "embeds these files with `include_bytes!`. Generated by `crates/dsp/tools/prepare_drum_kits.py`;",
        "edit the `KITS` table there and re-run it to re-pick a sound. Do not edit this file by hand.",
        "",
        "The four drum-machine kits come first; the acoustic kit tg-live has its own sources, licence texts",
        "and steps, under \"tg-live\" at the end.",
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
        "Gain: " + ", ".join(f"{LABELS[k]} {g:+.1f} dB" for k, g in KIT_GAIN_DB.items() if k != "tg_live") + ".",
        "Per-pad trims: " + (", ".join(f"{LABELS[k]} {p} {g:+.1f} dB" for (k, p), g in PAD_TRIM_DB.items() if k != "tg_live") or "none") + ".",
        "",
        "Each file is stored once, as `<GROUP>/<file>.wav` (its upstream path under `TR8/`), however",
        "many pads or kits use it.",
        "",
        f"Total size of the WAV files: {total / 1e6:.2f} MB ({count} files).",
        "",
        "## Kits",
        "",
        "Files are `TR8/<path>` upstream. Peak and RMS are measured on the prepared file (RMS over the",
        "whole kept hit, so long tails read lower). Variations are the pad's other takes in the set,",
        "by short name and file, after its own sound (variation \"1\"); the drum sampler's per-pad",
        "variation parameter (`<pad>_var`) picks one.",
    ]
    for kit, pads in KITS.items():
        if kit == "tg_live":
            continue
        out += ["", f"### {LABELS[kit]}", "", "| pad | notes | file | borrowed from | peak dBFS | RMS dBFS | length s | variations |", "|---|---|---|---|---|---|---|---|"]
        for pad, (pk, rms, secs) in zip(PADS, [(r[1], r[2], r[3]) for r in rows[kit]]):
            src, borrowed, vs = pads[pad]
            alts = "; ".join(f"{n}: `{v}`" for n, v in vs) or "-"
            out.append(f"| {pad} ({PAD_NAMES[pad]}) | {NOTES[pad]} | `{src}` | {borrowed or '-'} | {pk:.1f} | {rms:.1f} | {secs:.2f} | {alts} |")
    return "\n".join(out + live_readme(prepared)) + "\n"


def live_readme(prepared: dict[str, tuple[float, float, float]]) -> list[str]:
    out = [
        "",
        "## tg-live",
        "",
        "A dry acoustic kit from two recordings, both CC0-1.0 (public domain dedication):",
        "",
        "- `gogodze`: Gogodze Phu Vol II by Karoryfer Samples (Karoryfer Lecolds, 2018), a muted kit after",
        "  a 1973 record. https://github.com/sfzinstruments/karoryfer.gogodze-phu-vol-ii, release v1.001",
        "  (zip sha256 `3ff7728f82001af2144e42d94c29770cded57389018e27d4a281f1a0496f7d49`). Licence text:",
        "  `LICENSE-gogodze-phu-vol-ii`.",
        "- `virtuosity`: Virtuosity Drums by Versilian Studios with Karoryfer Samples, played by Austin",
        "  McMahon, a jazz kit and hand percussion. https://github.com/sfzinstruments/virtuosity_drums,",
        "  commit `9f04cf9a734527edfbb0a4eee1f674e45bbf71bc`. Licence text: `LICENSE-virtuosity-drums`.",
        "",
        "Prepared from local copies of both (`--live-src`, nothing is fetched). Per file: decode with",
        "macOS's `afconvert` (44.1 kHz sources resampled to 48 kHz); average a stereo file's channels;",
        "sum the hit's microphones (same velocity layer and round robin) with the gains below, with no",
        "time or polarity change; trim as above, but the tail ends at",
        f"max(peak {LIVE_TAIL_REL_DB:.0f} dB, {TAIL_ABS_DBFS:.0f} dBFS) with a {LIVE_FADE_MS:.0f} ms fade; cut long tails where a cut is given",
        "(seconds kept, of which the last so many are a raised-cosine fade); apply the gains; write mono",
        "48 kHz 24-bit PCM. The room and window microphones are not used.",
        "",
        "Gains: every file has the kit's gain, its pad's trim and its own hit gain. The trims are the",
        "kit's balance: set by measured level, so the kit sits near the drum-machine kits (whose every hit",
        "peaks at -1 dBFS) without raising each hit to full scale. The hit gain brings a variation from",
        "another kit, layer or microphone near its pad's main hit; \"soft\" ones stay below it. The sounds",
        "were picked by their file names, mappings and measurements, not by ear.",
        "",
        f"Kit gain: {KIT_GAIN_DB['tg_live']:+.1f} dB. Pad trims: " + ", ".join(f"{p} {g:+.1f}" for p, g in LIVE_TRIM_DB.items()) + " dB.",
        "",
        f"Size of its WAV files: {sum((OUT / f).stat().st_size for f in prepared if f.startswith('LIVE/')) / 1e6:.2f} MB ({sum(f.startswith('LIVE/') for f in prepared)} files).",
        "",
        "| pad | variation | file | source hit | microphones, dB | hit gain dB | cut s | peak dBFS | RMS dBFS | length s |",
        "|---|---|---|---|---|---|---|---|---|---|",
    ]
    for pad, (note, takes) in LIVE.items():
        for i, (name, file, gain, cut, mics) in enumerate(takes):
            label = f"{pad} ({PAD_NAMES[pad]}{': ' + note if note else ''})" if i == 0 else pad
            pk, rms, secs = prepared[f"LIVE/{file}.wav"]
            kept = f"{cut[0]:g} (fade {cut[1]:g})" if cut else "-"
            out.append(
                f"| {label} | {name} | `LIVE/{file}.wav` | {mics[0][0].split('/')[0]} | "
                + ", ".join(f"`{rel.split('/', 2)[2]}` {g:+g}" for rel, g in mics)
                + f" | {gain:+.1f} | {kept} | {pk:.1f} | {rms:.1f} | {secs:.2f} |"
            )
    return out


def check_tables() -> None:
    for kit, pads in KITS.items():
        assert list(pads) == PADS, kit
        for pad in PADS:
            names = [n for n, _ in variations(kit, pad)]
            assert len(set(names)) == len(names), (kit, pad)
            assert all(n == n.lower() and 0 < len(n) <= 12 for n in names), (kit, pad)
    assert list(LIVE_TRIM_DB) == PADS
    live = [take[1] for _, takes in LIVE.values() for take in takes]
    assert len(set(live)) == len(live), "a tg-live file belongs to one take"
    # One gain for every drum-machine file: one shared by kits is stored once, so their gains must agree.
    machines = [k for k in KITS if k != "tg_live"]
    assert len({KIT_GAIN_DB[k] for k in machines}) == 1, "a shared file has one gain"
    assert all(k == "tg_live" for k, _ in PAD_TRIM_DB), "a shared file has one gain"


def put(src: str, y: list[float], write: bool, prepared: dict[str, tuple[float, float, float]]) -> None:
    """Measures the prepared hit `y`, and writes it as `src` when `write`."""
    pk, rms = stats(y)
    if pk > 0.0:
        raise ValueError(f"{src}: clips ({pk:+.1f} dBFS)")
    prepared[src] = (pk, rms, len(y) / RATE)
    print(f"{src:40} {len(y) / RATE:5.2f}s pk {pk:6.1f} rms {rms:6.1f}")
    if write:
        dst = OUT / src
        dst.parent.mkdir(parents=True, exist_ok=True)
        write_wav24(dst, RATE, y)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--cache", type=Path, help="prepare the drum-machine kits; the directory for their downloaded upstream files")
    ap.add_argument("--live-src", type=Path, help="prepare tg-live; the local folder of its sources (see LIVE_ROOTS)")
    ap.add_argument("--measure", action="store_true", help="print levels, write nothing")
    a = ap.parse_args()
    if not (a.cache or a.live_src):
        ap.error("give --cache, --live-src or both")
    check_tables()
    write = not a.measure
    prepared: dict[str, tuple[float, float, float]] = {}
    takes = {f"LIVE/{take[1]}.wav": (pad, take) for pad, (_, ts) in LIVE.items() for take in ts}
    if a.cache:
        meta = {rel: fetch(a.cache, rel) for rel in ("LICENSE", "TR8/README.md")}
        g = 10 ** (KIT_GAIN_DB["tg_808"] / 20)
        for src in files():
            if src in takes:
                continue
            rate, x = read_wav(fetch(a.cache, "TR8/" + src))
            if rate != RATE:
                raise ValueError(f"{src}: {rate} Hz, expected {RATE}")
            put(src, [v * g for v in trim(x, rate)], write, prepared)
        if write:
            shutil.copyfile(meta["LICENSE"], OUT / "LICENSE")
    if a.live_src:
        with tempfile.TemporaryDirectory() as tmp:
            for src, (pad, (_, _, gain, cut, mics)) in takes.items():
                g = 10 ** ((KIT_GAIN_DB["tg_live"] + PAD_TRIM_DB["tg_live", pad] + gain) / 20)
                put(src, [v * g for v in live_hit(a.live_src, Path(tmp), cut, mics)], write, prepared)
        if write:
            for source, name in (("gogodze", "gogodze-phu-vol-ii"), ("virtuosity", "virtuosity-drums")):
                shutil.copyfile(live_file(a.live_src, f"{source}/LICENSE"), OUT / f"LICENSE-{name}")
    if write:
        # The files of a source not given: as they were prepared before.
        for src in files():
            if src not in prepared:
                _, y = read_wav(OUT / src)
                prepared[src] = (*stats(y), len(y) / RATE)
        for old in OUT.rglob("*.wav"):
            if str(old.relative_to(OUT)) not in prepared:
                old.unlink()
        for d in sorted((p for p in OUT.rglob("*") if p.is_dir()), reverse=True):
            if not any(d.iterdir()):
                d.rmdir()
        (OUT / "README.md").write_text(readme(prepared))
        TABLE.write_text(table())
        total = sum((OUT / f).stat().st_size for f in prepared)
        print(f"wrote {OUT} ({total / 1e6:.2f} MB of WAV in {len(prepared)} files) and {TABLE}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
