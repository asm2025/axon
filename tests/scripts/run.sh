#!/usr/bin/env bash
# Run every tests/scripts/test_*.sh (optionally filtered by name) in its own
# bash process and report PASS, SKIP or FAIL per file.
#
# Environment:
#   AXON_TEST_JOBS   Parallel worker count (default: 1)
#   AXON_TEST_SHARD  Shard selector i/n, 1-based (default: 1/1)
#   CI               When non-empty, a missing pwsh is an error
set -u
SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
filter=${1-}

is_positive_int() {
  case "$1" in
    ''|0*|*[!0-9]*) return 1 ;;
    *) return 0 ;;
  esac
}

jobs=${AXON_TEST_JOBS:-1}
if ! is_positive_int "$jobs"; then
  printf 'error: invalid AXON_TEST_JOBS=%s (expected a positive integer)\n' "$jobs" >&2
  exit 2
fi

shard=${AXON_TEST_SHARD:-1/1}
case "$shard" in
  */*/*|'')
    printf 'error: invalid AXON_TEST_SHARD=%s (expected i/n)\n' "$shard" >&2
    exit 2
    ;;
  */*)
    shard_index=${shard%%/*}
    shard_total=${shard#*/}
    ;;
  *)
    printf 'error: invalid AXON_TEST_SHARD=%s (expected i/n)\n' "$shard" >&2
    exit 2
    ;;
esac

if ! is_positive_int "$shard_index" || ! is_positive_int "$shard_total" || [ "$shard_index" -gt "$shard_total" ]; then
  printf 'error: invalid AXON_TEST_SHARD=%s (expected i/n with 1 <= i <= n)\n' "$shard" >&2
  exit 2
fi

if ! command -v pwsh >/dev/null 2>&1; then
  if [ -n "${CI:-}" ]; then
    printf 'error: pwsh not found on PATH and CI is set\n' >&2
    exit 1
  fi
  printf 'note: pwsh not found; PowerShell halves skipped\n'
fi

all_names=""
for file in "$SCRIPT_DIR"/test_*.sh; do
  [ -e "$file" ] || continue
  base=$(basename "$file")
  case "$base" in
    *"$filter"*)
      all_names="${all_names}${base}"$'\n'
      ;;
  esac
done

sorted_names=$(printf '%s' "$all_names" | LC_ALL=C sort)

WORK_DIR=$(mktemp -d)
cleanup() {
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT INT TERM HUP

pos=0
count=0
while IFS= read -r base; do
  [ -n "$base" ] || continue
  pos=$((pos + 1))
  if [ $(( (pos - 1) % shard_total + 1 )) -eq "$shard_index" ]; then
    printf '%s\n' "$SCRIPT_DIR/$base" > "$WORK_DIR/$count.path"
    printf '%s\n' "$base" > "$WORK_DIR/$count.name"
    count=$((count + 1))
  fi
done <<EOF_NAMES
$sorted_names
EOF_NAMES

if [ "$count" -eq 0 ]; then
  printf 'error: no test file was selected\n' >&2
  exit 1
fi

cat > "$WORK_DIR/worker.sh" <<'EOF_WORKER'
#!/usr/bin/env bash
set -u
work=$1
idx=$2
file=$(cat "$work/$idx.path")
base=$(cat "$work/$idx.name")
start=$SECONDS
"$BASH" "$file" > "$work/$idx.out" 2>&1
rc=$?
elapsed=$((SECONDS - start))
printf '%s\n' "$rc" > "$work/$idx.rc"
if [ "$rc" = 0 ]; then
  printf 'PASS %s (%ss)\n' "$base" "$elapsed"
elif [ "$rc" = 77 ]; then
  reason=$(cat "$work/$idx.out")
  printf 'SKIP (%s) %s (%ss)\n' "$reason" "$base" "$elapsed"
else
  printf 'FAIL %s (%ss)\n' "$base" "$elapsed"
fi
exit 0
EOF_WORKER

idx=0
while [ "$idx" -lt "$count" ]; do
  printf '%s\n' "$idx"
  idx=$((idx + 1))
done | xargs -P "$jobs" -n 1 "$BASH" "$WORK_DIR/worker.sh" "$WORK_DIR"

passed=0
skipped=0
failed=0

idx=0
while [ "$idx" -lt "$count" ]; do
  base=$(cat "$WORK_DIR/$idx.name")
  if [ -f "$WORK_DIR/$idx.rc" ]; then
    rc=$(cat "$WORK_DIR/$idx.rc")
  else
    rc=1
  fi
  if [ "$rc" = 0 ]; then
    passed=$((passed + 1))
  elif [ "$rc" = 77 ]; then
    skipped=$((skipped + 1))
  else
    failed=$((failed + 1))
    printf -- '--- %s ---\n' "$base"
    if [ -f "$WORK_DIR/$idx.out" ]; then
      cat "$WORK_DIR/$idx.out"
    fi
  fi
  idx=$((idx + 1))
done

printf '%s passed, %s skipped, %s failed\n' "$passed" "$skipped" "$failed"
if [ "$failed" -gt 0 ]; then
  exit 1
fi
exit 0
