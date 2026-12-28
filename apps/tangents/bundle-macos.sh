#!/bin/sh
# Packs the release build as tangents.app (macOS), with its icon and its own microphone
# permission. Run after `cargo build --release -p tangents`. The app goes to target/release/.
# TANGENTS_BIN names another binary to pack (a universal one, say), TANGENTS_APP where the
# app goes and TANGENTS_PLUGINS the folder of plugins to put in it; TANGENTS_SIGN=skip leaves it unsigned for a later signing step.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
bin="${TANGENTS_BIN:-$root/target/release/tangents}"
app="${TANGENTS_APP:-$root/target/release/tangents.app}"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
[ -x "$bin" ] || { echo "no release build at $bin" >&2; exit 1; }

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
# The icon, each size drawn for itself (see src/app_icon.rs, which writes assets/tangents.icns).
cp "$here/assets/tangents.icns" "$app/Contents/Resources/tangents.icns"
cp "$bin" "$app/Contents/MacOS/tangents"
# The MIDI Guide device data (CC BY-SA 4.0): its files as they are, its licence beside them.
rm -rf "$app/Contents/Resources/devices"
mkdir -p "$app/Contents/Resources/devices"
cp -R "$here/assets/devices/midi-guide" "$app/Contents/Resources/devices/midi-guide"
# tg-chop's two default samples (CC0, from freesound), their README beside them; tg-piano's
# upright (Upright Piano KW, FreePats, CC0), its LICENSE.txt and readme.txt beside it; tg-mid's
# General MIDI bank (GeneralUser GS by S. Christian Collins, its licence v2.0), unmodified, its
# LICENSE.txt beside it.
rm -rf "$app/Contents/Resources/samples"
mkdir -p "$app/Contents/Resources/samples"
cp -R "$here/assets/samples/chop" "$app/Contents/Resources/samples/chop"
cp -R "$here/assets/samples/piano" "$app/Contents/Resources/samples/piano"
cp -R "$here/assets/samples/gm" "$app/Contents/Resources/samples/gm"
# tg-piano's high-resolution samples (FLAC, CC0; large and not in git), when they are there.
if [ -d "$here/assets/samples/piano-hd" ]; then
  cp -R "$here/assets/samples/piano-hd" "$app/Contents/Resources/samples/piano-hd"
fi
# The piano room's library: classical MIDI files (public domain, CC0, CC BY, CC BY-SA; each
# file's terms in library.json, the attributions in LICENSES.md), unmodified, with its index,
# when the checkout has it (without it the room hides the library).
rm -rf "$app/Contents/Resources/library"
if [ -f "$here/assets/library/library.json" ]; then
  cp -R "$here/assets/library" "$app/Contents/Resources/library"
fi
# The typography trial's fonts (Quicksand, Karma, Roundo, Sora: SIL OFL 1.1; Clash Display,
# Satoshi, Synonym: ITF FFL 2.0), their
# licences beside them, unmodified, when the checkout has them (git-ignored: see src/ui/fonts.rs);
# without them the app uses the system font.
rm -rf "$app/Contents/Resources/fonts"
if [ -d "$here/assets/fonts-trial" ]; then
  cp -R "$here/assets/fonts-trial" "$app/Contents/Resources/fonts"
fi
# File names with accents (three of the MIDI Guide's) are written decomposed, the form macOS's
# own unzipping and older disk formats give them: the signature seals names byte for byte, and a
# download whose names were rewritten on unpacking is refused as damaged.
find "$app/Contents/Resources" -depth -name '*[! -~]*' | while IFS= read -r f; do
  d=$(dirname "$f")
  n=$(basename "$f" | iconv -f UTF-8 -t UTF-8-MAC)
  if [ "$f" != "$d/$n" ]; then mv "$f" "$d/.renaming.$$" && mv "$d/.renaming.$$" "$d/$n"; fi
done
# The plugins (tg-plate as CLAP, VST3 and Audio Units), as apps/tangents-clap/bundle.sh packs and
# signs them, when they are built: setup's local install offers to place them (see
# src/setup/plugins.rs); without them it says this copy has none. TANGENTS_PLUGINS names the
# folder they are in (target/release/ by default).
rm -rf "$app/Contents/Resources/plugins"
plugins="${TANGENTS_PLUGINS:-$root/target/release}"
for p in tangents.clap tangents.vst3 tangents.component; do
  if [ -d "$plugins/$p" ]; then
    mkdir -p "$app/Contents/Resources/plugins"
    cp -R "$plugins/$p" "$app/Contents/Resources/plugins/$p"
  fi
done
# The licence (GPL-3.0-or-later) and its notice, upstream SoundCraft's licences and the
# attributions of everything bundled (the credits view points here).
for f in LICENSE NOTICE LICENSE-MIT LICENSE-APACHE ATTRIBUTION.md; do
  cp "$root/$f" "$app/Contents/Resources/$f"
done
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>tangents</string>
  <key>CFBundleDisplayName</key><string>tangents</string>
  <key>CFBundleExecutable</key><string>tangents</string>
  <key>CFBundleIdentifier</key><string>audio.tangents.app</string>
  <key>CFBundleIconFile</key><string>tangents</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version:-0}</string>
  <key>CFBundleVersion</key><string>${version:-0}</string>
  <key>LSMinimumSystemVersion</key><string>14.2</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>tangents records audio loops from your input.</string>
</dict>
</plist>
PLIST
# Sign with a stable identity when there is one, so macOS keeps the permissions it was granted
# (microphone, folders) from one build to the next; an ad-hoc signature is a new app each time.
# TANGENTS_SIGN_ID names the identity; the default is the keychain's "Apple Development" one.
id="${TANGENTS_SIGN_ID:-Apple Development}"
if [ "${TANGENTS_SIGN:-}" = skip ]; then
  :
elif security find-identity -v -p codesigning 2>/dev/null | grep -q "$id"; then
  codesign --force -s "$id" "$app" >/dev/null 2>&1 || codesign --force -s - "$app" >/dev/null 2>&1
else
  codesign --force -s - "$app" >/dev/null 2>&1
fi
touch "$app"
echo "$app"
