#!/bin/bash
# Builds Basalt.app into ./build. Usage: Scripts/build.sh [debug|release]
set -euo pipefail
cd "$(dirname "$0")/.."

CONFIG="${1:-release}"
case "$CONFIG" in
  debug|release) ;;
  *) echo "usage: Scripts/build.sh [debug|release]" >&2; exit 64 ;;
esac
APP="build/Basalt.app"

swift build -c "$CONFIG" --product Basalt
BIN="$(swift build -c "$CONFIG" --show-bin-path)/Basalt"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/Basalt"
cp Resources/Info.plist "$APP/Contents/Info.plist"

# One version number, the one the program itself reports, stamped into the bundle.
VERSION="$("$BIN" version | awk '{ print $2 }')"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP/Contents/Info.plist"
# The build number moves with every build, so macOS never mistakes a new copy for the old one.
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $(date +%Y%m%d%H%M)" "$APP/Contents/Info.plist"

# The icon: Assets.car for macOS 26 and later, the .icns for anything that still reads one.
# Both are checked in; `swift Scripts/make-icon.swift` regenerates them.
cp Resources/Assets.car Resources/AppIcon.icns "$APP/Contents/Resources/"

# Ad-hoc signature with the hardened runtime, so macOS treats the bundle as one consistent app.
codesign --force --sign - --options runtime --identifier app.basalt.monitor "$APP"
echo "Built $APP ($VERSION, $CONFIG)"
