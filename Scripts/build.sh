#!/bin/bash
# Builds Loop.app into ./build. Usage: Scripts/build.sh [debug|release]
set -euo pipefail
cd "$(dirname "$0")/.."

CONFIG="${1:-release}"
case "$CONFIG" in
  debug|release) ;;
  *) echo "usage: Scripts/build.sh [debug|release]" >&2; exit 64 ;;
esac
APP="build/Loop.app"
# The bundle is put together and signed outside the repository: a synced folder (iCloud
# Documents) attaches Finder information to new files moments after they appear, and codesign
# refuses a bundle carrying any. Only the finished, signed bundle is copied into ./build.
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
OUT="$APP"
APP="$STAGE/Loop.app"

if [ "$CONFIG" = release ]; then cargo build --release -p loop-app --bin loop; else cargo build -p loop-app --bin loop; fi
BIN="target/$CONFIG/loop"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/Loop"
# A release build is already stripped by its Cargo profile.
cp Resources/Info.plist "$APP/Contents/Info.plist"

# One version number, the workspace's in Cargo.toml, stamped into the bundle.
VERSION="$(awk -F'"' '/^\[workspace.package\]/ { w = 1 } w && /^version *=/ { print $2; exit }' Cargo.toml)"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP/Contents/Info.plist"
# The build number moves with every build, so macOS never mistakes a new copy for the old one.
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $(date +%Y%m%d%H%M)" "$APP/Contents/Info.plist"

# The icon: Assets.car for macOS 26 and later, the .icns for anything that still reads one.
# Both are checked in; `cargo run --bin make-icon` regenerates them.
cp Resources/Assets.car Resources/AppIcon.icns "$APP/Contents/Resources/"
# The typeface, OpenMono's styles as WOFF2, with their licence (SIL Open
# Font License); Loop registers each style the first time it draws in it.
cp -R Resources/Fonts "$APP/Contents/Resources/"

# Copied files can carry extended attributes (provenance, Finder information) that make codesign
# refuse the bundle, and `xattr -c` can't strip all of them; a copy made without them carries none.
ditto --norsrc --noextattr --noacl "$APP" "$APP.clean"
rm -rf "$APP"
mv "$APP.clean" "$APP"

# Signed with the hardened runtime (and the entitlement to send Apple events, which the Tweaks page's toggles
# page uses to ask Finder to empty the Trash), so macOS treats the bundle as one consistent app. A real
# certificate (LOOP_SIGN_IDENTITY, else the first Developer ID or Apple Development identity in
# the keychain) ties privacy grants such as Full Disk Access to the identifier and team, so they
# survive every rebuild. Without one the signature is ad-hoc, whose own requirement is the
# build's hash: grants would silently stop matching after each rebuild while System Settings
# still shows them on, so an explicit requirement on the bundle identifier stands in.
IDENTITIES="$(security find-identity -v -p codesigning 2>/dev/null || true)"
IDENTITY="${LOOP_SIGN_IDENTITY:-}"
if [ -z "$IDENTITY" ]; then
  IDENTITY="$(sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' <<<"$IDENTITIES" | head -n1)"
fi
if [ -z "$IDENTITY" ]; then
  IDENTITY="$(sed -n 's/.*"\(Apple Development: [^"]*\)".*/\1/p' <<<"$IDENTITIES" | head -n1)"
fi
if [ -n "$IDENTITY" ]; then
  TIMESTAMP=()
  case "$IDENTITY" in "Developer ID Application:"*) TIMESTAMP=(--timestamp) ;; esac
  codesign --force --sign "$IDENTITY" --options runtime --entitlements Resources/Loop.entitlements ${TIMESTAMP[@]+"${TIMESTAMP[@]}"} \
    --identifier app.loop.monitor "$APP"
  echo "Signed as $IDENTITY"
else
  codesign --force --sign - --options runtime --entitlements Resources/Loop.entitlements --identifier app.loop.monitor \
    -r='designated => identifier "app.loop.monitor"' "$APP"
  echo "Signed ad-hoc (no signing certificate in the keychain)"
fi
codesign --verify --strict "$APP"

mkdir -p "$(dirname "$OUT")"
rm -rf "$OUT"
ditto --norsrc --noextattr --noacl "$APP" "$OUT"
echo "Built $OUT ($VERSION, $CONFIG)"
echo "To install: ditto --norsrc --noextattr --noacl $OUT /Applications/Loop.app"
