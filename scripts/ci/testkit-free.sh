#!/usr/bin/env bash
# Verify that neither release feature of axon pulls in testkit.
set -euo pipefail

CI_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(cd "$CI_DIR/../.." && pwd)

for feature in server cli; do
  rc=0
  out=$(
    cd "$REPO/backend"
    cargo tree -e normal,build,features -p axon --no-default-features --features "$feature"
  ) || rc=$?

  if [ "$rc" -ne 0 ]; then
    printf 'error: cargo tree failed for feature %s (exit %s)\n' "$feature" "$rc" >&2
    exit 1
  fi

  if [ -z "$out" ]; then
    printf 'error: cargo tree produced no output for feature %s\n' "$feature" >&2
    exit 1
  fi

  # No `printf | grep -q` here: grep exits at the first match, printf then dies
  # on the closed pipe, and pipefail turns the match into "not found".
  case "$out" in
    *testkit*)
      printf 'error: feature %s includes testkit in its dependency tree\n' "$feature" >&2
      exit 1
      ;;
  esac
done
