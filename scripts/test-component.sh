#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

REGISTERED_COMPONENTS=(
  vstack
  hstack
  box_zstack
  grid
  text
  span
  button
  text_field
  text_area
  password_field
  image
  icon
  toggle
  checkbox
  slider
  select
  option
  date_picker
  spinner
  divider
  spacer
  progress
  segmented
  stepper
  alert
  sheet
  dialog
  tabs
  tab
  radio_group
  disclosure
  disclosure_header
  link
  if
  for
)

print_valid_components() {
  echo "Valid components:"
  printf '  %s\n' "${REGISTERED_COMPONENTS[@]}"
  echo "Aliases:"
  echo "  box -> box_zstack"
  echo "  zstack -> box_zstack"
  echo "  hyphens (-) are normalized to underscores (_)"
}

normalize_component() {
  local raw="$1"
  local normalized="${raw//-/_}"
  case "$normalized" in
    box|zstack)
      echo "box_zstack"
      ;;
    *)
      echo "$normalized"
      ;;
  esac
}

is_registered() {
  local target="$1"
  local c
  for c in "${REGISTERED_COMPONENTS[@]}"; do
    if [[ "$c" == "$target" ]]; then
      return 0
    fi
  done
  return 1
}

if [[ $# -eq 0 ]]; then
  echo "Usage: scripts/test-component.sh <component...> | --list" >&2
  print_valid_components >&2
  exit 1
fi

if [[ "$1" == "--list" ]]; then
  print_valid_components
  exit 0
fi

RESOLVED_COMPONENTS=()
for arg in "$@"; do
  comp="$(normalize_component "$arg")"
  if ! is_registered "$comp"; then
    echo "error: unknown component '$arg'" >&2
    print_valid_components >&2
    exit 1
  fi
  already=0
  for existing in "${RESOLVED_COMPONENTS[@]:-}"; do
    if [[ "$existing" == "$comp" ]]; then
      already=1
      break
    fi
  done
  if [[ "$already" -eq 0 ]]; then
    RESOLVED_COMPONENTS+=("$comp")
  fi
done

has_android_sdk() {
  local sdk
  for sdk in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "$HOME/Library/Android/sdk" "$HOME/Android/Sdk"; do
    if [[ -n "$sdk" && -d "$sdk/platforms" ]]; then
      if compgen -G "$sdk/platforms/android-*/android.jar" >/dev/null 2>&1; then
        return 0
      fi
    fi
  done
  return 1
}

EXTRA_ENV=()
if has_android_sdk; then
  EXTRA_ENV+=("REFINEL_REQUIRE_COMPOSE_TYPECHECK=1")
fi

TEST_FILTERS=("no_rest_patterns_or_wildcards_in_component_conversions")
for comp in "${RESOLVED_COMPONENTS[@]}"; do
  case "$comp" in
    if|for)
      TEST_FILTERS+=("contract::r#${comp}")
      ;;
    *)
      TEST_FILTERS+=("contract::${comp}")
      ;;
  esac
done

nix develop --command cargo test -p refinel-core --test view_ir_tests

if [[ ${#EXTRA_ENV[@]} -gt 0 ]]; then
  env "${EXTRA_ENV[@]}" nix develop --command cargo test -p refinel-codegen --test contract_tests -- --exact "${TEST_FILTERS[@]}"
else
  nix develop --command cargo test -p refinel-codegen --test contract_tests -- --exact "${TEST_FILTERS[@]}"
fi
