#!/usr/bin/env bash
# Run every tests/scripts/test_*.sh (optionally filtered by name) in its own
# bash process and report PASS, SKIP or FAIL per file.
set -u
SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
filter=${1-}

if ! command -v pwsh >/dev/null 2>&1; then
  printf 'note: pwsh not found; PowerShell halves skipped\n'
fi

passed=0
skipped=0
failed=0

for file in "$SCRIPT_DIR"/test_*.sh; do
  [ -e "$file" ] || continue
  base=$(basename "$file")
  case "$base" in
    *"$filter"*) ;;
    *) continue ;;
  esac
  out=$(mktemp)
  bash "$file" > "$out" 2>&1
  rc=$?
  if [ "$rc" = 0 ]; then
    printf 'PASS %s\n' "$base"
    passed=$((passed + 1))
  elif [ "$rc" = 77 ]; then
    reason=$(cat "$out")
    printf 'SKIP (%s) %s\n' "$reason" "$base"
    skipped=$((skipped + 1))
  else
    printf 'FAIL %s\n' "$base"
    cat "$out"
    failed=$((failed + 1))
  fi
  rm -f "$out"
done

printf '%s passed, %s skipped, %s failed\n' "$passed" "$skipped" "$failed"
if [ "$failed" -gt 0 ]; then
  exit 1
fi
exit 0
