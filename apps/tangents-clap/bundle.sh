#!/bin/sh
# Packs the release build of the plugins as tangents.clap, the one file (on macOS, the one
# bundle) a CLAP host looks for. Run after `cargo build --release -p tangents-clap`. It goes to
# target/release/; with `--install` it is also copied to this user's CLAP folder, where hosts
# find it at their next scan (~/Library/Audio/Plug-Ins/CLAP on macOS, ~/.clap elsewhere).
# TANGENTS_CLAP_LIB names another library to pack (a universal one, say) and TANGENTS_CLAP_OUT
# where the plugin goes. On Windows there is nothing to pack: copy target\release\tangents_clap.dll
# to %COMMONPROGRAMFILES%\CLAP\tangents.clap.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
out="${TANGENTS_CLAP_OUT:-$root/target/release/tangents.clap}"

if [ "$(uname -s)" = Darwin ]; then
  lib="${TANGENTS_CLAP_LIB:-$root/target/release/libtangents_clap.dylib}"
  [ -f "$lib" ] || { echo "no release build at $lib" >&2; exit 1; }
  rm -rf "$out"
  mkdir -p "$out/Contents/MacOS" "$out/Contents/Resources"
  cp "$lib" "$out/Contents/MacOS/tangents"
  # The licence (GPL-3.0-or-later) and its notice, and upstream SoundCraft's licences.
  for f in LICENSE NOTICE LICENSE-MIT LICENSE-APACHE; do
    cp "$root/$f" "$out/Contents/Resources/$f"
  done
  # The app's fonts for the window, as the app's own bundle carries them, when the checkout has
  # them (git-ignored: see apps/tangents/src/ui/fonts.rs); without them it uses the system font.
  if [ -d "$root/apps/tangents/assets/fonts-trial" ]; then
    cp -R "$root/apps/tangents/assets/fonts-trial" "$out/Contents/Resources/fonts"
  fi
  cat > "$out/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>tangents</string>
  <key>CFBundleExecutable</key><string>tangents</string>
  <key>CFBundleIdentifier</key><string>audio.tangents.clap</string>
  <key>CFBundlePackageType</key><string>BNDL</string>
  <key>CFBundleShortVersionString</key><string>${version:-0}</string>
  <key>CFBundleVersion</key><string>${version:-0}</string>
  <key>LSMinimumSystemVersion</key><string>14.2</string>
</dict>
</plist>
PLIST
  # Signed as the app is (see apps/tangents/bundle-macos.sh): hosts refuse an unsigned library.
  id="${TANGENTS_SIGN_ID:-Apple Development}"
  if [ "${TANGENTS_SIGN:-}" = skip ]; then
    :
  elif security find-identity -v -p codesigning 2>/dev/null | grep -q "$id"; then
    codesign --force -s "$id" "$out" >/dev/null 2>&1 || codesign --force -s - "$out" >/dev/null 2>&1
  else
    codesign --force -s - "$out" >/dev/null 2>&1
  fi
  touch "$out"
  folder="$HOME/Library/Audio/Plug-Ins/CLAP"
else
  lib="${TANGENTS_CLAP_LIB:-$root/target/release/libtangents_clap.so}"
  [ -f "$lib" ] || { echo "no release build at $lib" >&2; exit 1; }
  rm -rf "$out"
  cp "$lib" "$out"
  folder="$HOME/.clap"
fi
echo "$out"

if [ "${1:-}" = --install ]; then
  mkdir -p "$folder"
  rm -rf "$folder/tangents.clap"
  cp -R "$out" "$folder/tangents.clap"
  echo "$folder/tangents.clap"
fi
