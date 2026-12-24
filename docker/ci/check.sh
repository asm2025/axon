#!/usr/bin/env bash
# Real-Docker checks for the build context allowlist and compose resolution.
set -euo pipefail

CI_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(cd "$CI_DIR/../.." && pwd)

FAILED=0
TMP_DIR=""

cleanup() {
  if [ -n "$TMP_DIR" ] && [ -d "$TMP_DIR" ]; then
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT INT TERM

ok() {
  printf 'ok %s\n' "$1"
}

fail() {
  printf 'FAIL %s: %s\n' "$1" "$2"
  FAILED=1
}

check_context() {
  if [ ! -f "$REPO/.dockerignore" ]; then
    fail context ".dockerignore not found"
    return
  fi

  local tmp
  tmp=$(mktemp -d)
  TMP_DIR=$tmp

  cp "$REPO/.dockerignore" "$tmp/.dockerignore"
  cat > "$tmp/ctx.Dockerfile" <<'EOF'
FROM scratch
COPY . /
EOF

  local absent_files="
!ref/vault.7z
!ref/vault/qa/axon.env
!ref/backups/a.dump
!tmp/x
.git/x
.env
docker/.env
docker/shared/nginx/certs/axon.local.key
docker/zitadel/machinekey/axon-bootstrap.json
backend/config/local.toml
backend/.env
backend/target/x
backend/crates/core/target/x
backend/qa.env
backend/dev.key
backend/crates/core/a.pem
backend/a.crt
backend/mutants.out/x
web/a.p12
web/a.pfx
web/a.jks
web/a.keystore
web/coverage/x
web/test-results/x
web/playwright-report/x
web/node_modules/x
web/dist/x
web/.env.local
app/x
deploy/env/qa.env
new-secret-folder/x
"

  local present_files="
backend/Cargo.toml
backend/.cargo/config.toml
backend/.sqlx/q.json
backend/config/default.toml
backend/crates/core/src/lib.rs
web/package.json
web/src/main.tsx
docker/web/web.conf.template
"

  local path
  while IFS= read -r path; do
    [ -n "$path" ] || continue
    mkdir -p "$tmp/$(dirname "$path")"
    printf 'x\n' > "$tmp/$path"
  done <<EOF
$absent_files
$present_files
EOF

  if ! ( cd "$tmp" && docker build -q -f ctx.Dockerfile --output type=local,dest=out . >/dev/null ); then
    fail context "docker build failed"
    return
  fi

  local actual expected diff_out
  actual=$(cd "$tmp/out" && find . -type f | sed 's|^\./||' | LC_ALL=C sort)
  expected=$(printf '%s\n' "$present_files" | sed '/^$/d' | LC_ALL=C sort)

  if [ "$actual" != "$expected" ]; then
    diff_out=$(diff -u <(printf '%s\n' "$expected") <(printf '%s\n' "$actual") || true)
    fail context "context file list mismatch: $diff_out"
    return
  fi

  ok context
}

main() {
  local target=${1:-all}
  case "$target" in
    context)
      check_context
      ;;
    all)
      check_context
      ;;
    *)
      printf 'usage: %s [context]\n' "$0" >&2
      exit 2
      ;;
  esac
  if [ "$FAILED" -ne 0 ]; then
    exit 1
  fi
}

main "$@"
