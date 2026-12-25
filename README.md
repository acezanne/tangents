# tangents

A playful, minimal, futuristic baby DAW for sketching electronic music.

tangents is a sketchbook more than a studio: thin glowing vector lines on deep space, lowercase
labels, as little chrome as possible. You draw shapes on a canvas and they play: lines, curves,
waves and brush strokes become notes, and the same shapes can drive sound. Beside the canvas
there is a piano roll, drum tracks (the tg-808, tg-909, tg-707, tg-606 and tg-live kits), audio tracks
you can record into, chords and song parts, auto-automate (move a control while it plays and
keep the movement), a modulation matrix, and a small family of built-in devices, the tg- devices
(tg-piano, tg-mid, tg-chop, tg-space, tg-duck and others).

**Status: pre-beta.** Things change quickly and project files may not open in later versions.

## Building

tangents is written in Rust and lives in this repository as the `tangents` package
(`apps/tangents`). With a current stable Rust toolchain (1.95 or newer):

```sh
cargo build --release -p tangents
./target/release/tangents
```

On macOS, `sh apps/tangents/bundle-macos.sh` packs the release build as `tangents.app`. The
Linux and Windows builds are made by the workflows in `.github/workflows/tangents-*.yml`, which
also show the system packages Linux needs. On Windows, `tangents.exe` opens no console window, so
its command-line modes print only when their output is redirected or piped, e.g.
`tangents.exe --smoke | more`; errors go to `%APPDATA%\tangents\logs\tangents.log`.

## Licence

tangents is free software under the GNU General Public License, version 3 or later
(GPL-3.0-or-later); see [LICENSE](LICENSE) and [NOTICE](NOTICE).

## Based on soundcraft

tangents is a fork of [soundcraft](https://github.com/storytold/soundcraft), an open source DAW
in Rust, and builds on its engine. soundcraft's own code remains available from its authors
under the MIT License or the Apache License, Version 2.0; its notices are kept unchanged
([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE), the second half of
[NOTICE](NOTICE), and [ATTRIBUTION.md](ATTRIBUTION.md)). soundcraft's original README is kept at
[docs/soundcraft-README.md](docs/soundcraft-README.md).

## Credits

The app's credits (settings → help & credits → credits) name who made tangents, its lineage,
everything third-party it carries and the open source crates it is built from. The bundled
material (samples, the General MIDI bank, the MIDI Guide device data, the drum kits) is listed
with its authors, sources and licences in [ATTRIBUTION.md](ATTRIBUTION.md), under "tangents".
