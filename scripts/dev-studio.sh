#!/usr/bin/env bash
# Build refinel-cli, wrap it in a stably-signed .app bundle, and run it.
# Usage:
#   scripts/dev-studio.sh studio examples/tasks.rfl --port 4190
#   scripts/dev-studio.sh studio --ws-url ws://127.0.0.1:4190/ws
#
# Set DEV_SIGN_IDENTITY to override the auto-detected codesigning identity.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/target/RefinelStudio.app"
BUNDLE_ID="dev.refinel.studio"

identity="${DEV_SIGN_IDENTITY:-}"
if [[ -z "$identity" ]]; then
  identity="$(security find-identity -v -p codesigning \
    | sed -n 's/^ *[0-9]*) [0-9A-F]* "\(.*\)"$/\1/p' | head -n 1)"
fi
if [[ -z "$identity" ]]; then
  echo "No codesigning identity found. Set DEV_SIGN_IDENTITY or install a signing certificate." >&2
  exit 1
fi

cargo build --manifest-path "$ROOT/Cargo.toml" -p refinel-cli

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$ROOT/target/debug/refinel" "$APP/Contents/MacOS/refinel"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key>
  <string>refinel</string>
  <key>CFBundleIdentifier</key>
  <string>${BUNDLE_ID}</string>
  <key>CFBundleName</key>
  <string>Refinel Studio</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
</dict>
</plist>
PLIST

codesign --force --sign "$identity" --identifier "$BUNDLE_ID" "$APP"
echo "signed with: $identity" >&2

# Run the signed binary inside the bundle so the same designated requirement
# is used on every launch without going through LaunchServices.
exec "$APP/Contents/MacOS/refinel" "$@"
