#!/usr/bin/env bash
# Run workspace clippy and fail if any disallowed-methods path in
# backend/clippy.toml no longer resolves (clippy only warns for that).
set -euo pipefail

CI_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(cd "$CI_DIR/../.." && pwd)

log=$(mktemp)
cleanup() {
  rm -f "$log"
}
trap cleanup EXIT INT TERM HUP

rc=0
(
  cd "$REPO/backend"
  cargo clippy --workspace --all-targets --all-features -- -D warnings 2>&1
) | tee "$log" || rc=$?

if [ "$rc" -ne 0 ]; then
  printf 'error: cargo clippy failed (exit %s)\n' "$rc" >&2
  exit 1
fi

if grep -Fq 'does not refer to a reachable function' "$log"; then
  printf 'error: unresolved disallowed-methods path in backend/clippy.toml\n' >&2
  exit 1
fi
