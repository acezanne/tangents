<p align="center"><img src="docs/readme/hero.jpg" width="100%" alt="tangents, handwritten as a glowing line, over a thin wave line. “If the tools do not exist, you are spiritually obliged to create them” — lorde"></p>

<p align="center">a playful-minimal-futuristic environment for creating music and exploring sounds.</p>

<p align="center">tangents is a work in progress and such is this description.</p>

<p align="center">status: early beta (v0.79)</p>

<p align="center">
<a href="https://github.com/acezanne/tangents/actions/workflows/tangents-macos.yml"><img alt="macos build" src="https://github.com/acezanne/tangents/actions/workflows/tangents-macos.yml/badge.svg?branch=build-mac"></a>
<a href="https://github.com/acezanne/tangents/actions/workflows/tangents-windows.yml"><img alt="windows build" src="https://github.com/acezanne/tangents/actions/workflows/tangents-windows.yml/badge.svg?branch=build-windows"></a>
<a href="https://github.com/acezanne/tangents/actions/workflows/tangents-linux.yml"><img alt="linux build" src="https://github.com/acezanne/tangents/actions/workflows/tangents-linux.yml/badge.svg?branch=build-linux"></a>
<a href="https://github.com/acezanne/tangents/releases"><img alt="latest release" src="https://img.shields.io/github/v/release/acezanne/tangents?include_prereleases&label=release&color=a77bff"></a>
<a href="LICENSE"><img alt="licence: GPL-3.0-or-later" src="https://img.shields.io/badge/licence-GPL--3.0--or--later-7f9bff"></a>
</p>

<p align="center">
<a href="https://github.com/acezanne/tangents/releases/tag/v0.79-beta"><b>download</b></a> ·
<a href="https://tangents-beta.netlify.app/">web site</a> ·
<a href="https://tangents-beta.netlify.app/manual/">manual</a>
</p>

<table>
<tr>
<td width="20%" valign="top"><img src="docs/readme/tile-shapes.png" width="100%" alt="drawn curves in note colours on the canvas, their points showing"><br><b>shapes that play</b><br>draw lines, curves and waves on the canvas and hear them as notes</td>
<td width="20%" valign="top"><img src="docs/readme/tile-chords.png" width="100%" alt="the chord sheet's coloured table above the chord row with G chosen"><br><b>chords and scales</b><br>a chord row for the key you are in, and a sheet with all the others</td>
<td width="20%" valign="top"><img src="docs/readme/tile-capture.png" width="100%" alt="lanes that keep chords, controls and notes, above a recorded take with a loop picked from it"><br><b>capture and loop</b><br>the last ten minutes of playing are kept: pick a section and use it</td>
<td width="20%" valign="top"><img src="docs/readme/tile-devices.png" width="100%" alt="tg-stack, an amp: its danger zone warning, volume and tone pads, speakers and room feedback"><br><b>the tg- devices</b><br>instruments and effects of its own, such as the guitar amp tg-stack</td>
<td width="20%" valign="top"><img src="docs/readme/tile-piano-room.png" width="100%" alt="an upright piano drawn in white lines on a dark floor, two candles and a metronome beside it"><br><b>piano room</b><br>a separate room with an upright piano, for playing without a project</td>
</tr>
</table>

## Status

tangents is an early beta. Things still change, and project files may not open in later versions.

## Download and install

The builds are on the [release page](https://github.com/acezanne/tangents/releases/tag/v0.79-beta).

| System | File | Needs |
|---|---|---|
| macOS | `tangents-macos-universal.zip` | macOS 14.2 or later, Apple silicon or Intel |
| Windows | `tangents-windows-x86_64.zip` | x86_64 |
| Linux | `tangents-linux-x86_64.tar.gz` | x86_64, glibc 2.35 or later |

**macOS.** Unzip and move `tangents.app` to Applications. The app is signed and notarised.

**Windows.** Unzip and run `bin\tangents.exe`. The build has ASIO support. It is not signed, so
SmartScreen may stop it at the first start: choose *More info*, then *Run anyway*.

**Linux.** Unpack and run `tangents/bin/tangents`. The program uses the system's ALSA and udev
libraries (`libasound.so.2`, `libudev.so.1`), X11 or Wayland, and a Vulkan or OpenGL driver.

On Windows and Linux, keep `bin` and `Resources` together. At the first start a setup page offers to
install tangents on the computer, to make a portable copy, or to run it from where it is. More in the
[manual](https://tangents-beta.netlify.app/manual/).

## Plug-ins

tangents hosts CLAP and VST3 plug-ins, and Audio Units on macOS.

It also comes with a plug-in of its own for other hosts: the device tg-plate, as an effect and as an
instrument, in the same formats. The plug-ins are packed in the app, and its setup page puts them in the
system's plug-in folders with a local install (later: settings → help & credits → setup…).

## Building from source

tangents is written in Rust and is the `tangents` package (`apps/tangents`) of this workspace. It needs
Rust 1.95 or later; the build also fetches some crates from GitHub.

```sh
cargo build --release -p tangents
./target/release/tangents
```

**Fonts.** The interface fonts are not in the repository. The app looks for them in `Resources/fonts`
beside its `bin` folder (in the macOS bundle: `Contents/Resources/fonts`), then in the checkout's
`apps/tangents/assets/fonts-trial/`, one folder a family, e.g. `satoshi/Satoshi-Regular.otf`. Without
them it builds and runs with the system font.

**macOS.** `sh apps/tangents/bundle-macos.sh` packs the release build as `target/release/tangents.app`.

**Linux.** The packages to build with, on Ubuntu 22.04:

```sh
sudo apt-get install pkg-config libxkbcommon-dev libwayland-dev libx11-dev libxcb1-dev \
  libxcursor-dev libxrandr-dev libxi-dev libfontconfig1-dev libfreetype-dev \
  mesa-vulkan-drivers libgl1-mesa-dev libasound2-dev libudev-dev
```

**Windows.** ASIO support is a feature, off by default:

```sh
cargo build --release -p tangents --features asio
```

It needs LLVM (libclang; `LIBCLANG_PATH` names its `bin` folder) and Steinberg's ASIO SDK. The build
downloads the SDK unless `CPAL_ASIO_DIR` names a copy. The
[Windows workflow](.github/workflows/tangents-windows.yml) shows the settings the released build uses.

**The plug-ins** are the package `tangents-clap`. The script packs them into `target/release/`; with
`--install` it also copies them to your plug-in folders. It needs a POSIX shell, on Windows for
example git's.

```sh
cargo build --release -p tangents-clap
sh apps/tangents-clap/bundle.sh
```

Pack them before running `bundle-macos.sh` to have them in the app.

The workflows in `.github/workflows/tangents-*.yml` make the released builds. They run on a push to
`build-mac`, `build-windows` or `build-linux`.

## Command line and MCP

`tangents` opens the window. With a command it works without one, for scripts and software agents. An install
does not put it on the terminal's search path: give its full path there.

```sh
tangents --help
tangents guide
tangents --data-dir ./sketches project new "night drive"
tangents --data-dir ./sketches pattern set "night drive" drums "bd*4, ~ sd ~ sd, hh*8"
tangents --data-dir ./sketches bounce "night drive" --out mix.wav
```

Commands that use a project need one of two options: `--data-dir <folder>` works in a folder of its
own, `--real` in the normal data folder with your projects. An edit to an existing project goes into a
new version of it, unless `--in-place` is given.

`project export` packs a project into one file, `.tgp`, with its sounds, custom kits and undo history.
`project import` makes a new project of one. In the window: "export…" in a project's menu, and the import
button or a drop on the welcome screen.

`tangents mcp` offers the commands as tools over the Model Context Protocol, on standard input and
output. An MCP host starts it, for example with:

```json
{"mcpServers": {"tangents": {
  "command": "/Applications/tangents.app/Contents/MacOS/tangents",
  "args": ["mcp", "--data-dir", "/path/to/folder"]
}}}
```

The data folder is set when the server starts; a tool cannot change it. The manual lists the tools.

On Windows, `tangents.exe` opens no console window, so its command-line modes print only when their
output is redirected or piped, e.g. `tangents.exe --help | more`. Errors go to
`%APPDATA%\tangents\logs\tangents.log`.

## Repository layout

| Folder | What is in it |
|---|---|
| `apps/tangents` | the app: interface, project model, command line, assets |
| `apps/tangents-clap` | tg-plate as a plug-in for other hosts |
| `crates/dsp` | effects, instruments, meters |
| `crates/engine`, `crates/mix`, `crates/playback` | the engine: commands and editing, mixing, audio and MIDI devices |
| `crates/clap-host`, `crates/vst3-host`, `crates/au-host` | the plug-in hosts |
| `manual`, `site` | the manual and the web site |
| `promo`, `docs/readme` | the pictures on this page and what they are made with |
| `apps/soundcraft*`, `crates/ui-egui`, most of `docs` | soundcraft's own apps, interface and documents (see below) |

## Issues

At this stage only critical bugs will be considered: crashes, lost work, a build that does not start.
Please file them as [issues](https://github.com/acezanne/tangents/issues).

It is strongly recommended to write the report with the help of an AI assistant, so that it is
actionable and complete: the system and tangents version, what you did step by step, what you
expected and what happened instead. The log helps too (settings → help & credits → open log folder).
It can contain names of folders and files, so look through it first.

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
