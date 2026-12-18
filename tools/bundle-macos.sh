#!/usr/bin/env bash
# Build Klavion.app, a macOS app bundle with the Klavion icon, so Finder,
# Launchpad and the Dock show it.
#
#   tools/bundle-macos.sh              -> target/bundle/Klavion.app
#   tools/bundle-macos.sh --install    also copy it to ~/Applications
#
# The icon is drawn by src/ui/icon.rs and packed with sips and iconutil
# (both ship with macOS). Klavion's pianos live in your data folder, not
# the bundle: see README.md.
set -euo pipefail
cd "$(dirname "$0")/.."
[ "$(uname -s)" = Darwin ] || { echo "macOS only" >&2; exit 1; }

INSTALL=0
for a in "$@"; do
  case "$a" in
    --install) INSTALL=1 ;;
    *) echo "unknown option: $a" >&2; exit 2 ;;
  esac
done

cargo build --release --bin klavion
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

APP=target/bundle/Klavion.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/klavion "$APP/Contents/MacOS/Klavion"

# icon: drawn by the app's own code -> 1024px BMP -> PNG -> iconset -> .icns
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
cargo run --release --quiet --example icon -- "$TMP/icon.bmp" 1024 >/dev/null
sips -s format png "$TMP/icon.bmp" --out "$TMP/icon.png" >/dev/null
SRC="$TMP/icon.png"
SET="$TMP/Klavion.iconset"
mkdir "$SET"
for s in 16 32 128 256 512; do
  sips -z $s $s "$SRC" --out "$SET/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d "$SRC" --out "$SET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$SET" -o "$APP/Contents/Resources/Klavion.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleDevelopmentRegion</key><string>English</string>
  <key>CFBundleExecutable</key><string>Klavion</string>
  <key>CFBundleIconFile</key><string>Klavion</string>
  <key>CFBundleIdentifier</key><string>audio.klavion.piano.app</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>Klavion</string>
  <key>CFBundleDisplayName</key><string>Klavion</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
printf 'APPL????' > "$APP/Contents/PkgInfo"
# ad-hoc signature so a local build opens
codesign --force --sign - "$APP" >/dev/null 2>&1 || true
echo "built $APP"

if [ "$INSTALL" = 1 ]; then
  mkdir -p "$HOME/Applications"
  rm -rf "$HOME/Applications/Klavion.app"
  cp -R "$APP" "$HOME/Applications/"
  echo "installed ~/Applications/Klavion.app"
fi
