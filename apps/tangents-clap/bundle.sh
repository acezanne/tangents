#!/bin/sh
# Packs the release build of the plugins as tangents.clap, the one file (on macOS, the one
# bundle) a CLAP host looks for, and the same library as tangents.vst3 and, on macOS, as
# tangents.component (Audio Units): the library carries all three formats' entry points
# (src/ffi/wrapped.rs). Run after `cargo build --release -p tangents-clap`. They go to
# target/release/; with `--install` they are also copied to this user's plugin folders, where
# hosts find them at their next scan (~/Library/Audio/Plug-Ins/{CLAP,VST3,Components} on macOS,
# ~/.clap and ~/.vst3 elsewhere).
# TANGENTS_CLAP_LIB names another library to pack (a universal one, say) and TANGENTS_CLAP_OUT
# where the CLAP plugin goes (the others go beside it). On Windows (run from a POSIX shell, as
# git's) the library is tangents.clap as it is, and for VST3 it stands in a folder; hosts look
# in %COMMONPROGRAMFILES%\CLAP and \VST3.
# The app offers what is packed here in its setup screen when it carries it: in tangents.app by
# apps/tangents/bundle-macos.sh, elsewhere in Resources/plugins/ beside the app's bin/ (see
# apps/tangents/src/setup/plugins.rs).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
out="${TANGENTS_CLAP_OUT:-$root/target/release/tangents.clap}"

if [ "$(uname -s)" = Darwin ]; then
  lib="${TANGENTS_CLAP_LIB:-$root/target/release/libtangents_clap.dylib}"
  [ -f "$lib" ] || { echo "no release build at $lib" >&2; exit 1; }
  # A macOS bundle of the library at $1, its identifier's last word $2, and what else goes
  # into its Info.plist ($3: nothing, or the Audio Units' entries).
  pack() {
    rm -rf "$1"
    mkdir -p "$1/Contents/MacOS" "$1/Contents/Resources"
    cp "$lib" "$1/Contents/MacOS/tangents"
    printf 'BNDL????' > "$1/Contents/PkgInfo"
    # The licence (GPL-3.0-or-later) and its notice, and upstream SoundCraft's licences.
    for f in LICENSE NOTICE LICENSE-MIT LICENSE-APACHE; do
      cp "$root/$f" "$1/Contents/Resources/$f"
    done
    # The app's fonts for the window, as the app's own bundle carries them, when the checkout has
    # them (git-ignored: see apps/tangents/src/ui/fonts.rs); without them it uses the system font.
    if [ -d "$root/apps/tangents/assets/fonts-trial" ]; then
      cp -R "$root/apps/tangents/assets/fonts-trial" "$1/Contents/Resources/fonts"
    fi
    cat > "$1/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>tangents</string>
  <key>CFBundleExecutable</key><string>tangents</string>
  <key>CFBundleIdentifier</key><string>audio.tangents.$2</string>
  <key>CFBundlePackageType</key><string>BNDL</string>
  <key>CFBundleSignature</key><string>????</string>
  <key>CFBundleShortVersionString</key><string>${version:-0}</string>
  <key>CFBundleVersion</key><string>${version:-0}</string>
  <key>LSMinimumSystemVersion</key><string>14.2</string>$3
</dict>
</plist>
PLIST
    # Signed as the app is (see apps/tangents/bundle-macos.sh): hosts refuse an unsigned library.
    id="${TANGENTS_SIGN_ID:-Apple Development}"
    if [ "${TANGENTS_SIGN:-}" = skip ]; then
      :
    elif security find-identity -v -p codesigning 2>/dev/null | grep -q "$id"; then
      codesign --force -s "$id" "$1" >/dev/null 2>&1 || codesign --force -s - "$1" >/dev/null 2>&1
    else
      codesign --force -s - "$1" >/dev/null 2>&1
    fi
    touch "$1"
  }
  # An Audio Unit of the bundle: its type ($1: aufx an effect, aumu an instrument), its
  # subtype ($2), its name ($3) and which of the library's plugins it is ($4, as src/kinds.rs
  # orders them). Type, subtype and the maker's code (Tgnt) are what a host's projects store:
  # never changed once given out.
  unit() {
    cat <<UNIT
    <dict>
      <key>type</key><string>$1</string>
      <key>subtype</key><string>$2</string>
      <key>manufacturer</key><string>Tgnt</string>
      <key>name</key><string>tangents: $3</string>
      <key>description</key><string>$3</string>
      <key>factoryFunction</key><string>GetPluginFactoryAUV2_$4</string>
      <key>version</key><integer>$au_version</integer>
    </dict>
UNIT
  }
  # The version as Audio Units count it: 0xMMmmpp.
  au_version=$(echo "${version:-0.0.0}" | awk -F. '{ print ($1 * 65536) + ($2 * 256) + $3 }')
  units="
  <key>AudioComponents</key>
  <array>
$(unit aufx tgPf "tg-plate" 0)
$(unit aumu tgPi "tg-plate (instrument)" 1)
  </array>"
  vst3="$(dirname "$out")/tangents.vst3"
  component="$(dirname "$out")/tangents.component"
  pack "$out" clap ""
  pack "$vst3" vst3 ""
  pack "$component" component "$units"
  made="$out $vst3 $component"
  folders="$HOME/Library/Audio/Plug-Ins/CLAP $HOME/Library/Audio/Plug-Ins/VST3 $HOME/Library/Audio/Plug-Ins/Components"
elif case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) true ;; *) false ;; esac; then
  lib="${TANGENTS_CLAP_LIB:-$root/target/release/tangents_clap.dll}"
  [ -f "$lib" ] || { echo "no release build at $lib" >&2; exit 1; }
  rm -rf "$out"
  cp "$lib" "$out"
  # As VST3: a folder, the library in it under the machine's name, named as the folder is.
  vst3="$(dirname "$out")/tangents.vst3"
  rm -rf "$vst3"
  mkdir -p "$vst3/Contents/x86_64-win"
  cp "$lib" "$vst3/Contents/x86_64-win/tangents.vst3"
  made="$out $vst3"
  # (`--install` places nothing here: those folders are the administrator's. The app's setup
  # screen places them.)
  folders=""
else
  lib="${TANGENTS_CLAP_LIB:-$root/target/release/libtangents_clap.so}"
  [ -f "$lib" ] || { echo "no release build at $lib" >&2; exit 1; }
  rm -rf "$out"
  cp "$lib" "$out"
  # As VST3: a folder, the library in it under the machine's name.
  vst3="$(dirname "$out")/tangents.vst3"
  rm -rf "$vst3"
  mkdir -p "$vst3/Contents/$(uname -m)-linux"
  cp "$lib" "$vst3/Contents/$(uname -m)-linux/tangents.so"
  made="$out $vst3"
  folders="$HOME/.clap $HOME/.vst3"
fi
for m in $made; do echo "$m"; done

if [ "${1:-}" = --install ] && [ -z "$folders" ]; then
  echo "not installed: use the app's setup screen, or copy them by hand" >&2
  exit 1
fi
if [ "${1:-}" = --install ]; then
  set -- $folders
  for m in $made; do
    mkdir -p "$1"
    rm -rf "$1/$(basename "$m")"
    cp -R "$m" "$1/$(basename "$m")"
    echo "$1/$(basename "$m")"
    shift
  done
fi
