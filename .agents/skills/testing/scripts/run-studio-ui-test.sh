#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat >&2 <<'EOF'
Usage: run-studio-ui-test.sh [options] <rfl_file> <script.json>

Options:
  --out-dir <dir>   Output directory for screenshots and logs (default: temp dir in /tmp)
  --bin <path>      Path to refinel binary (default: <repo>/target/debug/refinel)
  --no-build        Skip `cargo build -p refinel-cli`
  --timeout <sec>   Timeout in seconds (default: 90)
EOF
  exit 2
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../../../.." && pwd)"

OUT_DIR=""
BIN_PATH="$REPO_ROOT/target/debug/refinel"
DO_BUILD=1
TIMEOUT_SEC="${REFINEL_UI_TEST_TIMEOUT_SEC:-90}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --out-dir)
      [[ $# -ge 2 ]] || usage
      OUT_DIR="$2"
      shift 2
      ;;
    --bin)
      [[ $# -ge 2 ]] || usage
      BIN_PATH="$2"
      shift 2
      ;;
    --no-build)
      DO_BUILD=0
      shift
      ;;
    --timeout)
      [[ $# -ge 2 ]] || usage
      TIMEOUT_SEC="$2"
      shift 2
      ;;
    -h|--help)
      usage
      ;;
    --)
      shift
      break
      ;;
    -*)
      echo "error: unknown option: $1" >&2
      usage
      ;;
    *)
      break
      ;;
  esac
done

[[ $# -eq 2 ]] || usage
RFL_SRC="$1"
SCRIPT_SRC="$2"

[[ -f "$RFL_SRC" ]] || { echo "error: rfl file not found: $RFL_SRC" >&2; exit 1; }
[[ -f "$SCRIPT_SRC" ]] || { echo "error: script file not found: $SCRIPT_SRC" >&2; exit 1; }

if [[ "$DO_BUILD" -eq 1 ]]; then
  if command -v cargo >/dev/null 2>&1; then
    (cd "$REPO_ROOT" && env -u CARGO_TARGET_DIR CARGO_HOME="$HOME/.cargo" cargo build -p refinel-cli --no-default-features --features studio-fast --target-dir "$REPO_ROOT/target")
  elif command -v nix >/dev/null 2>&1; then
    (cd "$REPO_ROOT" && env -u CARGO_TARGET_DIR CARGO_HOME="$HOME/.cargo" nix develop --command cargo build -p refinel-cli --no-default-features --features studio-fast --target-dir "$REPO_ROOT/target")
  else
    echo "error: neither cargo nor nix found in PATH" >&2
    exit 1
  fi
fi

[[ -x "$BIN_PATH" ]] || { echo "error: refinel binary not executable: $BIN_PATH" >&2; exit 1; }

BASE_TMP="${TMPDIR:-/tmp}"
BASE_TMP="${BASE_TMP%/}"

if [[ -z "$OUT_DIR" ]]; then
  OUT_DIR="$(mktemp -d "$BASE_TMP/refinel-ui-test.XXXXXX")"
else
  mkdir -p "$OUT_DIR"
fi
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

WORK_RFL="$OUT_DIR/$(basename "$RFL_SRC")"
cp "$RFL_SRC" "$WORK_RFL"
if [[ -d "$(dirname "$RFL_SRC")/components" ]]; then
  rm -rf "$OUT_DIR/components"
  cp -R "$(dirname "$RFL_SRC")/components" "$OUT_DIR/components"
fi
if [[ -d "$(dirname "$RFL_SRC")/assets" ]]; then
  rm -rf "$OUT_DIR/assets"
  cp -R "$(dirname "$RFL_SRC")/assets" "$OUT_DIR/assets"
fi

CAPTURE_SWIFT="$REPO_ROOT/scripts/ui_test_capture.swift"
CAPTURE_BIN="$BASE_TMP/refinel-ui-test-capture-bin"

NEEDS_CAPTURE=0
if grep -q '"capture_sck"' "$SCRIPT_SRC"; then
  NEEDS_CAPTURE=1
fi

if [[ "$NEEDS_CAPTURE" -eq 1 || "$(grep -c '__CAPTURE_BIN__' "$SCRIPT_SRC" || true)" -gt 0 ]]; then
  [[ -f "$CAPTURE_SWIFT" ]] || { echo "error: capture helper not found: $CAPTURE_SWIFT" >&2; exit 1; }
  if [[ ! -x "$CAPTURE_BIN" || "$CAPTURE_SWIFT" -nt "$CAPTURE_BIN" ]]; then
    if command -v swiftc >/dev/null 2>&1; then
      swiftc "$CAPTURE_SWIFT" -o "$CAPTURE_BIN"
    else
      CAPTURE_BIN="$CAPTURE_SWIFT"
    fi
  fi
fi

RESOLVED_SCRIPT="$OUT_DIR/script.resolved.json"
shopt -u patsub_replacement 2>/dev/null || true
RAW_CONTENT="$(cat "$SCRIPT_SRC")"
RAW_CONTENT="${RAW_CONTENT//__CAPTURE_BIN__/$CAPTURE_BIN}"
RAW_CONTENT="${RAW_CONTENT//__OUT_DIR__/$OUT_DIR}"
printf '%s\n' "$RAW_CONTENT" > "$RESOLVED_SCRIPT"

LOG_FILE="$OUT_DIR/studio.log"
STORAGE_ROOT="$OUT_DIR/storage"
mkdir -p "$STORAGE_ROOT/config" "$STORAGE_ROOT/data" "$STORAGE_ROOT/cache"

REFINEL_UI_TEST_SCRIPT="$RESOLVED_SCRIPT" \
REFINEL_CONFIG_DIR="${REFINEL_CONFIG_DIR:-$STORAGE_ROOT/config}" \
REFINEL_DATA_DIR="${REFINEL_DATA_DIR:-$STORAGE_ROOT/data}" \
REFINEL_CACHE_DIR="${REFINEL_CACHE_DIR:-$STORAGE_ROOT/cache}" \
"$BIN_PATH" studio "$WORK_RFL" --port 0 >"$LOG_FILE" 2>&1 &
STUDIO_PID=$!

(
  sleep "$TIMEOUT_SEC"
  if kill -0 "$STUDIO_PID" 2>/dev/null; then
    echo "[ui-test] timed out after ${TIMEOUT_SEC}s; terminating pid $STUDIO_PID" >>"$LOG_FILE"
    kill "$STUDIO_PID" 2>/dev/null || true
    sleep 1
    kill -9 "$STUDIO_PID" 2>/dev/null || true
  fi
) &
WATCHDOG_PID=$!

set +e
wait "$STUDIO_PID"
STATUS=$?
set -e

kill "$WATCHDOG_PID" 2>/dev/null || true
wait "$WATCHDOG_PID" 2>/dev/null || true

cat "$LOG_FILE" >&2

if [[ "$STATUS" -ne 0 ]]; then
  echo "error: refinel studio exited with status $STATUS (log: $LOG_FILE)" >&2
  exit "$STATUS"
fi

if grep -qE '\[ui-test\] (capture failed|spawn failed|ASSERTION FAILED|invalid script|failed to read script|timed out)' "$LOG_FILE"; then
  echo "error: UI test reported failures in log: $LOG_FILE" >&2
  exit 1
fi

CAPTURED_PATHS=()
while IFS= read -r line; do
  if [[ "$line" =~ \[ui-test\]\ captured\ .*\ -\>\ (.+)$ ]]; then
    CAPTURED_PATHS+=("${BASH_REMATCH[1]}")
  fi
done < "$LOG_FILE"

if [[ "$NEEDS_CAPTURE" -eq 1 && "${#CAPTURED_PATHS[@]}" -eq 0 ]]; then
  echo "error: script requested capture_sck but no screenshots were captured" >&2
  exit 1
fi

if [[ "${#CAPTURED_PATHS[@]}" -gt 0 ]]; then
  for p in "${CAPTURED_PATHS[@]}"; do
    if [[ ! -s "$p" ]]; then
      echo "error: captured screenshot missing or empty: $p" >&2
      exit 1
    fi
    echo "$p"
  done
fi
