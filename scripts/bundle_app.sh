#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
CARGO_VER="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT_DIR/Cargo.toml" | head -n 1)"
VERSION="${VERSION:-${CARGO_VER:-0.1.0}}"
APP_NAME="RoMac"
BUNDLE_DIR="$ROOT_DIR/target/bundle/$APP_NAME.app"
BIN_PATH="$ROOT_DIR/target/release/romac"

echo "Building romac (release v${VERSION})..."
if [ -d "/Library/Developer/CommandLineTools" ]; then
  export DEVELOPER_DIR="/Library/Developer/CommandLineTools"
fi
cargo build --release --manifest-path "$ROOT_DIR/Cargo.toml"

echo "Assembling $BUNDLE_DIR..."
rm -rf "$BUNDLE_DIR" "$ROOT_DIR/target/bundle/RAM Mac.app"
mkdir -p "$BUNDLE_DIR/Contents/MacOS" "$BUNDLE_DIR/Contents/Resources"
cp "$BIN_PATH" "$BUNDLE_DIR/Contents/MacOS/romac"
chmod +x "$BUNDLE_DIR/Contents/MacOS/romac"
cp "$ROOT_DIR/assets/AppIcon.icns" "$BUNDLE_DIR/Contents/Resources/AppIcon.icns"

cat > "$BUNDLE_DIR/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>English</string>
  <key>CFBundleDisplayName</key>
  <string>RoMac</string>
  <key>CFBundleExecutable</key>
  <string>romac</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>com.romac.app</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>RoMac</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSMicrophoneUsageDescription</key>
  <string>RoMac launches Roblox instances that may request microphone access for Roblox Voice Chat.</string>
  <key>NSCameraUsageDescription</key>
  <string>RoMac launches Roblox instances that may request camera access for Roblox camera features.</string>
</dict>
</plist>
PLIST

xattr -cr "$BUNDLE_DIR" || true
codesign --force --deep --sign - "$BUNDLE_DIR"
touch "$BUNDLE_DIR"

echo "Done! App bundle created at:"
echo "  $BUNDLE_DIR"
