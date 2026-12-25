# Attribution

Every asset bundled with or committed to SoundCraft is listed here with its author, source and
license. `cargo xtask assets` fails CI when a tracked asset file has no row.

**Rule:** no Avid, Pro Tools, Adobe or other proprietary icons, images, sounds or presets — ever.
Assets must be original, public domain (CC0) or permissively licensed. See `AGENTS.md`.

## Icons

All UI icons (tools, transport, track buttons) are drawn procedurally in
`crates/ui-egui/src/icons.rs` by the SoundCraft contributors (MIT OR Apache-2.0). No UI icon image
files are used. The app icon (`assets/app-icon/`, a singing nightingale drawn as original SVG by
the SoundCraft contributors) is listed under Files below.

## Audio

The demo session's audio (drums, bass, pad) and its MIDI parts are synthesised in code in
`crates/engine/src/demo.rs` by the SoundCraft contributors (MIT OR Apache-2.0). No sample files
are bundled.

The Drum Sampler's four drum-machine kits (`crates/dsp/assets/drum_kits/`, compiled into
`soundcraft-dsp`) are
one-shot recordings by MckAudio of their own drum machine, from
https://github.com/MckAudio/MckSamplePacks (folder `TR8`), released under CC0-1.0. They were
trimmed and converted by `crates/dsp/tools/prepare_drum_kits.py`; the kit README lists the source
commit, processing and every file used. They are listed under Files below.

Its acoustic kit, tg-live (`crates/dsp/assets/drum_kits/LIVE/`, compiled in likewise), is mixed and
trimmed by the same script from two recordings released under CC0-1.0: Gogodze Phu Vol II by
Karoryfer Samples and Virtuosity Drums by Versilian Studios with Karoryfer Samples, played by
Austin McMahon. The kit README lists every source file.

## Fonts

SoundCraft ships one font file, for the web build only. Everything else is the default fonts
shipped inside the `egui` crate (Ubuntu-Light: Ubuntu Font Licence 1.0; Hack: MIT; Noto Emoji:
OFL-1.1; emoji-icon-font: MIT) and, at runtime, the operating system's own UI fonts when available
(never redistributed).

The browser cannot reach the operating system's fonts, and egui's bundled faces carry no Han
glyphs, so a Simplified Chinese interface would draw boxes. `assets/fonts/NotoSansSC-SoundCraftSubset.ttf`
is therefore compiled into the web build alone (`crates/ui-egui/src/fonts.rs`): a subset of the
Noto Sans SC variable font, pinned at weight 400 and reduced with fontTools to the UI glyph set
(the zh-Hans catalog, GB 2312 level-1 common characters, ASCII, Latin-1 letters and the UI's
punctuation, arrows and triangles; about 1.1 MiB). It is SIL Open Font License 1.1 — see
`assets/fonts/OFL.txt`. Native builds never embed it and keep drawing with system fonts.

## Bundled egui font icons

These dependency fonts are embedded by the pinned egui font definitions; no font file is added
here. The subset uses default_fonts; the parent face uses monochrome_emoji_fonts.

| Asset | Author | Source | Licence |
|---|---|---|---|
| `epaint_default_fonts/fonts/egui-icons.ttf` | John Slegers (emoji-icon-font) | https://github.com/storytold/egui/blob/6d518fc799681571963842f95b55a6b68431b15a/crates/epaint_default_fonts/fonts/egui-icons.txt; original https://github.com/jslegers/emoji-icon-font | MIT (complete copyright and permission text in NOTICE) |
| `epaint_default_fonts/fonts/emoji-icon-font.ttf` | John Slegers | https://github.com/storytold/egui/blob/6d518fc799681571963842f95b55a6b68431b15a/crates/epaint_default_fonts/fonts/emoji-icon-font-mit-license.txt; original https://github.com/jslegers/emoji-icon-font | MIT (complete copyright and permission text in NOTICE) |

## Files

| Path | Author | Source | License |
|---|---|---|---|
| `docs/brand/artcraft-logo.svg` | ArtCraft Team | ArtCraft brand assets | ArtCraft brand terms (`docs/brand/LICENSE-brand.txt`) |
| `docs/brand/artcraft-logo.png` | ArtCraft Team | ArtCraft brand assets | ArtCraft brand terms |
| `docs/brand/artcraft-logo-white.svg` | ArtCraft Team | ArtCraft brand assets | ArtCraft brand terms |
| `docs/brand/artcraft-logo-white.png` | ArtCraft Team | ArtCraft brand assets | ArtCraft brand terms |
| `docs/brand/artcraft-mark.svg` | ArtCraft Team | ArtCraft brand assets | ArtCraft brand terms |
| `docs/brand/artcraft-mark.png` | ArtCraft Team | ArtCraft brand assets | ArtCraft brand terms |
| `docs/brand/artcraft-mark-black.svg` | ArtCraft Team | ArtCraft brand assets | ArtCraft brand terms |
| `docs/brand/artcraft-mark-black.png` | ArtCraft Team | ArtCraft brand assets | ArtCraft brand terms |
| `assets/fonts/NotoSansSC-SoundCraftSubset.ttf` | Google LLC / Noto Project Authors | Noto Sans SC variable font, subset to the UI glyph set and pinned at weight 400 (generated with fontTools by `docs/i18n/tools/subset_web_font.py`) | SIL Open Font License 1.1 (`assets/fonts/OFL.txt`) |
| `assets/fonts/OFL.txt` | Noto Project Authors / SIL | SIL Open Font License 1.1 text | OFL-1.1 |
| `assets/app-icon/icon.svg` | SoundCraft contributors | original (hand-placed SVG paths; placeholder app icon) | MIT OR Apache-2.0 |
| `packaging/macos/dmg/` (all files) | @XusBadia | original (macOS DMG window background and layout, from the app icon; see `packaging/macos/dmg/README.md`) | MIT OR Apache-2.0 |
| `assets/app-icon/soundcraft-1024.png` | SoundCraft contributors | original, rendered from `icon.svg` | MIT OR Apache-2.0 |
| `assets/app-icon/soundcraft-macos-512.png` | SoundCraft contributors | original, rendered from `icon.svg` | MIT OR Apache-2.0 |
| `assets/app-icon/soundcraft.icns` | SoundCraft contributors | original, rendered from `icon.svg` | MIT OR Apache-2.0 |
| `assets/app-icon/soundcraft.ico` | SoundCraft contributors | original, rendered from `icon.svg` | MIT OR Apache-2.0 |
| `assets/app-icon/hicolor/` | SoundCraft contributors | original, rendered from `icon.svg` (16–512 px PNGs and the scalable SVG) | MIT OR Apache-2.0 |
| `assets/app-icon/soundcraft-nightly.png` | SoundCraft contributors | original, rendered from `icon.svg` with the Nightly badge | MIT OR Apache-2.0 |
| `assets/app-icon/soundcraft-nightly-macos-512.png` | SoundCraft contributors | original, rendered from `icon.svg` with the Nightly badge | MIT OR Apache-2.0 |
| `assets/app-icon/soundcraft-nightly.icns` | SoundCraft contributors | original, rendered from `icon.svg` with the Nightly badge | MIT OR Apache-2.0 |
| `assets/app-icon/soundcraft-nightly.ico` | SoundCraft contributors | original, rendered from `icon.svg` with the Nightly badge | MIT OR Apache-2.0 |
| `crates/dsp/assets/drum_kits/` (but `LIVE/`) | MckAudio (recordings); trimmed and converted by SoundCraft contributors | https://github.com/MckAudio/MckSamplePacks `TR8` at `5db40e8fe26785c256845a5bb38921b2654a887f` (see `crates/dsp/assets/drum_kits/README.md`) | CC0-1.0 (`crates/dsp/assets/drum_kits/LICENSE`) |
| `crates/dsp/assets/drum_kits/LIVE/` (part, per file in the kit README) | Karoryfer Samples (Gogodze Phu Vol II); mixed, trimmed and converted by `crates/dsp/tools/prepare_drum_kits.py` | https://github.com/sfzinstruments/karoryfer.gogodze-phu-vol-ii, release v1.001 | CC0-1.0 (`crates/dsp/assets/drum_kits/LICENSE-gogodze-phu-vol-ii`) |
| `crates/dsp/assets/drum_kits/LIVE/` (part, per file in the kit README) | Versilian Studios with Karoryfer Samples, played by Austin McMahon (Virtuosity Drums); mixed, trimmed and converted by `crates/dsp/tools/prepare_drum_kits.py` | https://github.com/sfzinstruments/virtuosity_drums at `9f04cf9a734527edfbb0a4eee1f674e45bbf71bc` | CC0-1.0 (`crates/dsp/assets/drum_kits/LICENSE-virtuosity-drums`) |
| `docs/images/` | SoundCraft contributors | screenshots of SoundCraft rendered from the synthesised demo session | MIT OR Apache-2.0 |

---

# tangents

The material below ships with tangents (the `tangents` package, `apps/tangents`), beside or
inside the app, in addition to the upstream SoundCraft material above that tangents still uses
(the Drum Sampler kits). It is shown in the app's credits view (`apps/tangents/src/app/credits.rs`,
whose tests fail when a folder under `apps/tangents/assets/samples` or `apps/tangents/assets/devices`
has no entry). tangents itself is GPL-3.0-or-later (see `LICENSE` and `NOTICE`).

## Shipped beside the app (`Resources/` in each bundle)

| Path | What | Author | Source | Licence |
|---|---|---|---|---|
| `apps/tangents/assets/samples/piano/` | tg-piano's sound: Upright Piano KW, version 2022-02-21 (MP3 samples) | Gonzalo and Roberto, FreePats project (recorded January 2017) | http://freepats.zenvoid.org/Piano/acoustic-grand-piano.html#UprightKW (see `readme.txt` beside it) | CC0 1.0 Universal (`LICENSE.txt` beside it) |
| `apps/tangents/assets/samples/gm/GeneralUser-GS.sf2` | tg-mid's General MIDI bank: GeneralUser GS v2.0.3, unmodified | S. Christian Collins | https://www.schristiancollins.com | GeneralUser GS License v2.0 (`LICENSE.txt` beside it) |
| `apps/tangents/assets/samples/chop/dubsiren.wav` | tg-chop's left default sample, "siren" | zoltan87 | https://freesound.org/people/zoltan87/sounds/187768/ | CC0 1.0 (stated in `README.md` beside it) |
| `apps/tangents/assets/samples/chop/airhorn.wav` | tg-chop's right default sample, "airhorn" | jacksonacademyashmore | https://freesound.org/people/jacksonacademyashmore/sounds/414208/ | CC0 1.0 (stated in `README.md` beside it) |
| `apps/tangents/assets/devices/midi-guide/` | MIDI Guide device data (the parameters of "midi out" instruments), unmodified | Pencil Research and contributors | https://github.com/pencilresearch/midi at `215c64e8d3b33e0b248f62f75531b409a002ea2f`, shown at https://midi.guide | CC BY-SA 4.0 (`LICENSE` beside it) |
| `apps/tangents/assets/library/mutopia/` | The piano room's library: MIDI files of works by J. S. Bach and of piano sonatas by L. van Beethoven, unmodified | The Mutopia Project's maintainers (each piece's own; the Beethoven typesetters named per file in `LICENSES.md` beside it) | https://www.mutopiaproject.org (each file's piece page in `library.json`) | Per piece: Public Domain, CC BY 3.0, CC BY-SA 2.5, 3.0 or 4.0 (the CC BY-SA files remain under CC BY-SA; per-file list in `LICENSES.md`) |
| `apps/tangents/assets/library/pdmx/` | The piano room's library: MIDI files of works by J. S. Bach, unmodified | MuseScore users, via PDMX (Phillip Long, Zachary Novack, Taylor Berg-Kirkpatrick, Julian McAuley) | https://zenodo.org/records/15571083 | Scores CC0 1.0 or the Public Domain Mark 1.0; the dataset CC BY 4.0 |

## Compiled into the binary

| Item | Author | Source | Licence |
|---|---|---|---|
| tg-808, tg-909, tg-707 and tg-606 kits (`crates/dsp/assets/drum_kits/`, the Drum Sampler's, listed above) | MckAudio (recordings) | https://github.com/MckAudio/MckSamplePacks | CC0-1.0 (`crates/dsp/assets/drum_kits/LICENSE`) |
| tg-live kit (`crates/dsp/assets/drum_kits/LIVE/`, the Drum Sampler's, listed above) | Karoryfer Samples; Versilian Studios with Karoryfer Samples, played by Austin McMahon | https://github.com/sfzinstruments/karoryfer.gogodze-phu-vol-ii, https://github.com/sfzinstruments/virtuosity_drums | CC0-1.0 (`LICENSE-gogodze-phu-vol-ii` and `LICENSE-virtuosity-drums` in `crates/dsp/assets/drum_kits/`) |
| `Iced-Icons.ttf`, the icon font embedded by the `iced_graphics` 0.14 crate | the iced authors; generated with Fontello (the font's own copyright string: "Copyright (C) 2020 by original authors @ fontello.com") | https://github.com/iced-rs/iced | shipped inside `iced_graphics`, whose licence is MIT; the glyphs' own sources are not stated |

tangents' own app icon (`apps/tangents/assets/icon.png`, `icon-window.png`, `tangents.icns`,
`tangents.ico`) is drawn in code by `apps/tangents/src/app_icon.rs`, the wordmark by
`apps/tangents/src/ui/wordmark.rs`, and the interface's icons by `apps/tangents/src/ui/icons.rs`;
the drum synth is synthesised in code. Text is drawn with the operating system's own fonts,
which are not redistributed. tangents does not use the egui fonts listed above (it does not link
egui), nor the ArtCraft brand assets.

## Crates

The open source crates the tangents binary links or builds with are listed, with versions,
licences and repositories, in `apps/tangents/src/app/credits/crates.tsv` (generated; a test
fails when it is stale or when a crate's licence is not on the GPL-compatible allow-list).
