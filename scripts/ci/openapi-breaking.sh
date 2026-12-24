#!/usr/bin/env bash
# Check backend/openapi.json for breaking changes against the newest v* tag.
set -euo pipefail

CI_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(cd "$CI_DIR/../.." && pwd)

shallow=$(
  cd "$REPO"
  git rev-parse --is-shallow-repository
) || {
  printf 'error: could not inspect git repository at %s\n' "$REPO" >&2
  exit 1
}
if [ "$shallow" = "true" ]; then
  printf 'error: shallow clone cannot check API compatibility; checkout with fetch-depth: 0\n' >&2
  exit 1
fi

tags=$(
  cd "$REPO"
  git -c versionsort.suffix=- tag --list 'v*' --sort=-v:refname
)
tag=""
IFS= read -r tag <<EOF_TAGS || true
$tags
EOF_TAGS

if [ -z "$tag" ]; then
  printf '::notice::no v* tag exists yet; skipping OpenAPI breaking-change check\n'
  exit 0
fi

base=$(mktemp)
cleanup() {
  rm -f "$base"
}
trap cleanup EXIT INT TERM HUP

if ! ( cd "$REPO" && git show "$tag:backend/openapi.json" ) > "$base" 2>/dev/null; then
  printf 'error: tag %s does not contain backend/openapi.json\n' "$tag" >&2
  exit 1
fi

if ! command -v oasdiff >/dev/null 2>&1; then
  printf 'error: oasdiff not found on PATH\n' >&2
  exit 1
fi

# WARN, because oasdiff rates a removed request parameter or property as a warning.
if ! oasdiff breaking --fail-on WARN --severity-levels "$CI_DIR/oasdiff-levels.txt" "$base" "$REPO/backend/openapi.json"; then
  printf 'error: breaking OpenAPI changes detected against %s\n' "$tag" >&2
  exit 1
fi
