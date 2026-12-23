#!/usr/bin/env bash
# Build refinel-cli, wrap it in a stably-signed .app bundle, and run it.
# Press Cmd+R or Ctrl+R in Studio to rebuild refinel-cli and restart Studio.
# Studio stays open while the rebuild runs, and keeps running if it fails,
# showing the failure in Studio.
# Usage:
#   scripts/dev-studio.sh studio examples/tasks.rfl --port 4190
#   scripts/dev-studio.sh studio --ws-url ws://127.0.0.1:4190/ws
#
# Set DEV_SIGN_IDENTITY to override the auto-detected codesigning identity.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/target/RefinelStudio.app"
STAGE="$ROOT/target/.RefinelStudio.staging"
BUILD_STATUS_FILE="$ROOT/target/.RefinelStudio.build-status"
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

if [[ -n "${DEV_STUDIO_CARGO:-}" ]]; then
  read -r -a CARGO <<< "$DEV_STUDIO_CARGO"
elif command -v cargo >/dev/null 2>&1; then
  CARGO=(cargo)
elif command -v nix >/dev/null 2>&1; then
  CARGO=(nix develop --command cargo)
else
  echo "Neither cargo nor nix found in PATH." >&2
  exit 1
fi

CARGO_BUILD_ARGS=(--no-default-features --features studio-fast)
if [[ -n "${DEV_STUDIO_CARGO_ARGS:-}" ]]; then
  read -r -a CARGO_BUILD_ARGS <<< "$DEV_STUDIO_CARGO_ARGS"
fi

build_cli() {
  (cd "$ROOT" && "${CARGO[@]}" build -p refinel-cli "${CARGO_BUILD_ARGS[@]}")
}

stage_app() {
  rm -rf "$STAGE"
  mkdir -p "$STAGE/Contents/MacOS" "$STAGE/Contents/Resources"
  cp "$ROOT/target/debug/refinel" "$STAGE/Contents/MacOS/refinel"

  cat > "$STAGE/Contents/Info.plist" <<PLIST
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

  codesign --force --sign "$identity" --identifier "$BUNDLE_ID" "$STAGE"
}

child_pid=""
restart_requested=0

write_build_status() {
  local tmp="$BUILD_STATUS_FILE.tmp.$$"
  if printf '%s\n' "$1" >"$tmp" 2>/dev/null; then
    mv -f "$tmp" "$BUILD_STATUS_FILE" 2>/dev/null || rm -f "$tmp"
  fi
}

stop_child() {
  if [[ -z "$child_pid" ]]; then
    return
  fi
  if kill -0 "$child_pid" 2>/dev/null; then
    kill "$child_pid" 2>/dev/null || true
    for _ in 1 2 3 4 5 6 7 8 9 10; do
      kill -0 "$child_pid" 2>/dev/null || break
      sleep 0.2
    done
    if kill -0 "$child_pid" 2>/dev/null; then
      kill -9 "$child_pid" 2>/dev/null || true
    fi
  fi
  wait "$child_pid" 2>/dev/null || true
  child_pid=""
}

cleanup() {
  stop_child
  rm -f "$BUILD_STATUS_FILE.tmp.$$" 2>/dev/null || true
  rm -rf "$STAGE" 2>/dev/null || true
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'restart_requested=1' USR1

start_child() {
  # The signed binary runs inside the bundle so the same designated requirement
  # is used on every launch without going through LaunchServices.
  REFINEL_DEV_STUDIO_SUPERVISOR_PID="$$" \
    REFINEL_DEV_STUDIO_STATUS_FILE="$BUILD_STATUS_FILE" \
    "$APP/Contents/MacOS/refinel" "$@" &
  child_pid=$!
}

build_cli
stage_app
rm -rf "$APP"
mv "$STAGE" "$APP"
write_build_status "idle"
start_child "$@"

while true; do
  set +e
  wait "$child_pid"
  status=$?
  set -e

  if [[ "$restart_requested" -eq 1 ]]; then
    restart_requested=0
    if kill -0 "$child_pid" 2>/dev/null; then
      echo "[dev-studio] rebuilding refinel-cli..." >&2
      write_build_status "building"
      if build_cli && stage_app; then
        write_build_status "idle"
        stop_child
        rm -rf "$APP"
        mv "$STAGE" "$APP"
        start_child "$@"
      else
        write_build_status "failed"
        echo "[dev-studio] build failed; keeping current Studio running" >&2
        rm -rf "$STAGE" 2>/dev/null || true
      fi
      continue
    fi
  fi

  if kill -0 "$child_pid" 2>/dev/null; then
    continue
  fi
  child_pid=""
  exit "$status"
done
