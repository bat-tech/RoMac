#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
CARGO_VER="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT_DIR/Cargo.toml" | head -n 1)"
VERSION="${VERSION:-${CARGO_VER:-0.1.0}}"
APP_BUNDLE="$ROOT_DIR/target/bundle/RoMac.app"
DMG_PATH="$ROOT_DIR/target/bundle/RoMac-${VERSION}-arm64.dmg"

if [ ! -d "$APP_BUNDLE" ]; then
  VERSION="$VERSION" bash "$ROOT_DIR/scripts/bundle_app.sh"
fi

STAGING_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGING_DIR"' EXIT

cp -R "$APP_BUNDLE" "$STAGING_DIR/RoMac.app"
ln -s /Applications "$STAGING_DIR/Applications"

rm -f "$DMG_PATH"
/usr/bin/hdiutil create \
  -volname "RoMac ${VERSION}" \
  -srcfolder "$STAGING_DIR" \
  -ov \
  -format UDZO \
  "$DMG_PATH"

echo "DMG created at: $DMG_PATH"
shasum -a 256 "$DMG_PATH"
