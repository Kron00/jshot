#!/bin/bash
# Builds dist/jshot.app. Usage: scripts/bundle.sh [--debug] [--universal]
#
# BUNDLE_ID=... builds a copy that macOS treats as a separate app, for testing
# next to an installed jshot.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET=14.0

PROFILE=release; FLAG=--release; UNIVERSAL=0
for a in "$@"; do case "$a" in
  --debug) PROFILE=debug; FLAG= ;;
  --universal) UNIVERSAL=1 ;;
  *) echo "unknown option $a" >&2; exit 2 ;;
esac; done

APP=dist/jshot.app
rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
if [ "$UNIVERSAL" = 1 ]; then
  for t in aarch64-apple-darwin x86_64-apple-darwin; do cargo build $FLAG -p jshot --target "$t"; done
  lipo -create -output "$APP/Contents/MacOS/jshot" \
    "target/aarch64-apple-darwin/$PROFILE/jshot" "target/x86_64-apple-darwin/$PROFILE/jshot"
else
  cargo build $FLAG -p jshot
  cp "target/$PROFILE/jshot" "$APP/Contents/MacOS/jshot"
fi

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
BUILD="$(git rev-list --count HEAD 2>/dev/null || echo 1)"
sed -e "s/__VERSION__/$VERSION/" -e "s/__BUILD__/$BUILD/" packaging/Info.plist > "$APP/Contents/Info.plist"
[ -n "${BUNDLE_ID:-}" ] && plutil -replace CFBundleIdentifier -string "$BUNDLE_ID" "$APP/Contents/Info.plist"
[ -f packaging/jshot.icns ] && cp packaging/jshot.icns "$APP/Contents/Resources/"

# Prefer a Developer ID, then our fixed self-signed identity, then ad-hoc.
KEYCHAIN="$HOME/Library/Keychains/jshot-signing.keychain-db"
if [ -n "${CODESIGN_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp -s "$CODESIGN_IDENTITY" "$APP"
elif [ -f "$KEYCHAIN" ]; then
  security unlock-keychain -p jshot "$KEYCHAIN"
  # codesign only looks in the search list, so add ours for the call and put the list back.
  OLD=(); while IFS= read -r k; do OLD+=("$(echo "$k" | sed 's/^ *"//;s/"$//')"); done < <(security list-keychains -d user)
  restore() { security list-keychains -d user -s "${OLD[@]}"; }
  trap restore EXIT
  security list-keychains -d user -s "${OLD[@]}" "$KEYCHAIN"
  HASH="$(security find-identity -p codesigning "$KEYCHAIN" | awk '/jshot Self-Signed/{print $2; exit}')"
  codesign --force --options runtime -s "$HASH" --keychain "$KEYCHAIN" "$APP"
else
  echo "warning: ad-hoc signature; run scripts/signing-identity.sh so permissions survive rebuilds" >&2
  codesign --force -s - "$APP"
fi
codesign --verify --strict "$APP"
echo "$APP ($(du -sh "$APP" | cut -f1), $VERSION build $BUILD)"
