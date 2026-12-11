#!/bin/sh
# Packs the release build as tangents.app (macOS), with its icon and its own microphone
# permission. Run after `cargo build --release -p tangents`. The app goes to target/release/.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
bin="$root/target/release/tangents"
app="$root/target/release/tangents.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
[ -x "$bin" ] || { echo "no release build at $bin" >&2; exit 1; }

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
set="$tmp/tangents.iconset"
mkdir "$set"
for s in 16 32 128 256 512; do
  sips -z "$s" "$s" "$here/assets/icon.png" --out "$set/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z "$d" "$d" "$here/assets/icon.png" --out "$set/icon_${s}x${s}@2x.png" >/dev/null
done

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
iconutil -c icns "$set" -o "$app/Contents/Resources/tangents.icns"
cp "$bin" "$app/Contents/MacOS/tangents"
# The MIDI Guide device data (CC BY-SA 4.0): its files as they are, its licence beside them.
rm -rf "$app/Contents/Resources/devices"
mkdir -p "$app/Contents/Resources/devices"
cp -R "$here/assets/devices/midi-guide" "$app/Contents/Resources/devices/midi-guide"
# tg-chop's two default samples (CC0, from freesound), their README beside them.
rm -rf "$app/Contents/Resources/samples"
mkdir -p "$app/Contents/Resources/samples"
cp -R "$here/assets/samples/chop" "$app/Contents/Resources/samples/chop"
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
  <key>LSMinimumSystemVersion</key><string>11.0</string>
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
if security find-identity -v -p codesigning 2>/dev/null | grep -q "$id"; then
  codesign --force -s "$id" "$app" >/dev/null 2>&1 || codesign --force -s - "$app" >/dev/null 2>&1
else
  codesign --force -s - "$app" >/dev/null 2>&1
fi
touch "$app"
echo "$app"
