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

write_full_dotenv() {
  local env=$1 file=$2
  cat > "$file" <<'EOF'
AXON__SERVER__PUBLIC_URL=https://api.example.com
AXON__SERVER__WEB_URL=https://app.example.com
AXON__SERVER__CORS__ALLOWED_ORIGINS=https://app.example.com
AXON__SERVER__TRUSTED_PROXIES=172.31.0.1/32
AXON__AUTH__MODE=oidc
AXON__AUTH__OIDC__ISSUER=https://id.example.com
AXON__AUTH__OIDC__AUDIENCES=axon-api
AXON__AUTH__OIDC__WEB_CLIENT_ID=axon-web
AXON__AUTH__OIDC__APP_CLIENT_ID=axon-app
AXON__AUTH__OIDC__CLI_CLIENT_ID=axon-cli
AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL=admin@example.com
AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT=
AXON_WEB_API_BASE_URL=https://api.example.com
AXON_WEB_IDP_ORIGIN=https://id.example.com
EOF
  if [ "$env" = production ]; then
    cat >> "$file" <<'EOF'
AXON_SERVER_IMAGE=axon-server:0123456789ab
AXON_WEB_IMAGE=axon-web:0123456789ab
EOF
  fi
}

blank_dotenv_keys() {
  local file=$1
  shift
  local tmp="${file}.tmp" line key matched
  while IFS= read -r line || [ -n "$line" ]; do
    matched=0
    for key in "$@"; do
      case "$line" in
        "$key="*)
          printf '%s=\n' "$key"
          matched=1
          break
          ;;
      esac
    done
    if [ "$matched" = 0 ]; then
      printf '%s\n' "$line"
    fi
  done < "$file" > "$tmp"
  mv "$tmp" "$file"
}

run_compose_config() {
  local dir=$1 env=$2
  (
    local name
    for name in $(compgen -e); do
      case "$name" in
        AXON_*) unset "$name" ;;
      esac
    done
    cd "$dir"
    AXON_ENV="$env" docker compose -f docker/docker-compose.yml -f "docker/docker-compose.$env.yml" config --no-env-resolution
  )
}

check_config_env() {
  local env=$1 name="config-$1"
  local base="$REPO/docker/docker-compose.yml"
  local overlay="$REPO/docker/docker-compose.$env.yml"
  if [ ! -f "$base" ] || [ ! -f "$overlay" ]; then
    fail "$name" "missing docker-compose.yml or docker-compose.$env.yml"
    return
  fi

  local tmp
  tmp=$(mktemp -d)
  TMP_DIR="$tmp"
  mkdir -p "$tmp/docker"
  cp "$base" "$tmp/docker/docker-compose.yml"
  cp "$overlay" "$tmp/docker/docker-compose.$env.yml"

  local dotenv="$tmp/docker/.env"
  write_full_dotenv "$env" "$dotenv"

  local out err
  out="$tmp/out"
  err="$tmp/err"
  if ! run_compose_config "$tmp" "$env" > "$out" 2> "$err"; then
    fail "$name" "full config failed to resolve: $(cat "$err")"
    rm -rf "$tmp"
    TMP_DIR=""
    return
  fi

  local published_count grace_count
  published_count=$(grep -c 'published:' "$out" || true)
  if [ "$published_count" -ne 2 ]; then
    fail "$name" "expected 2 published ports, found $published_count"
    rm -rf "$tmp"
    TMP_DIR=""
    return
  fi
  if ! grep -Eq 'published: *"8080"|published: *8080' "$out" || ! grep -Eq 'published: *"8082"|published: *8082' "$out"; then
    fail "$name" "expected published ports 8080 and 8082"
    rm -rf "$tmp"
    TMP_DIR=""
    return
  fi
  if [ "$(grep -c 'host_ip: 127.0.0.1' "$out" || true)" -ne 2 ]; then
    fail "$name" "expected both published ports bound to host_ip: 127.0.0.1"
    rm -rf "$tmp"
    TMP_DIR=""
    return
  fi
  grace_count=$(grep -c 'stop_grace_period: 40s' "$out" || true)
  if [ "$grace_count" -ne 3 ]; then
    fail "$name" "expected 3 stop_grace_period: 40s entries, found $grace_count"
    rm -rf "$tmp"
    TMP_DIR=""
    return
  fi

  local required="AXON__SERVER__PUBLIC_URL AXON__SERVER__WEB_URL AXON__SERVER__TRUSTED_PROXIES AXON_WEB_API_BASE_URL"
  if [ "$env" = production ]; then
    required="$required AXON_SERVER_IMAGE AXON_WEB_IMAGE"
  fi
  local var
  for var in $required; do
    write_full_dotenv "$env" "$dotenv"
    blank_dotenv_keys "$dotenv" "$var"
    if run_compose_config "$tmp" "$env" > "$out" 2> "$err"; then
      fail "$name" "expected failure when $var is blank"
      rm -rf "$tmp"
      TMP_DIR=""
      return
    fi
    if ! grep -q "$var" "$err"; then
      fail "$name" "stderr did not name $var when blank: $(cat "$err")"
      rm -rf "$tmp"
      TMP_DIR=""
      return
    fi
  done

  write_full_dotenv "$env" "$dotenv"
  blank_dotenv_keys "$dotenv" \
    AXON__SERVER__CORS__ALLOWED_ORIGINS \
    AXON__AUTH__OIDC__ISSUER \
    AXON__AUTH__OIDC__AUDIENCES \
    AXON__AUTH__OIDC__WEB_CLIENT_ID \
    AXON__AUTH__OIDC__APP_CLIENT_ID \
    AXON__AUTH__OIDC__CLI_CLIENT_ID \
    AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL \
    AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT \
    AXON_WEB_IDP_ORIGIN
  if ! run_compose_config "$tmp" "$env" > "$out" 2> "$err"; then
    fail "$name" "failed with all optional vars blank: $(cat "$err")"
    rm -rf "$tmp"
    TMP_DIR=""
    return
  fi

  write_full_dotenv "$env" "$dotenv"
  blank_dotenv_keys "$dotenv" AXON__AUTH__MODE
  if ! run_compose_config "$tmp" "$env" > "$out" 2> "$err"; then
    fail "$name" "failed with blank AXON__AUTH__MODE: $(cat "$err")"
    rm -rf "$tmp"
    TMP_DIR=""
    return
  fi
  if [ "$(grep -c '^      AXON__AUTH__MODE: oidc$' "$out" || true)" -ne 2 ]; then
    fail "$name" "expected AXON__AUTH__MODE: oidc for both server services when blank"
    rm -rf "$tmp"
    TMP_DIR=""
    return
  fi

  write_full_dotenv "$env" "$dotenv"
  blank_dotenv_keys "$dotenv" \
    AXON__AUTH__OIDC__ISSUER \
    AXON__AUTH__OIDC__AUDIENCES \
    AXON__AUTH__OIDC__WEB_CLIENT_ID \
    AXON__AUTH__OIDC__APP_CLIENT_ID \
    AXON__AUTH__OIDC__CLI_CLIENT_ID \
    AXON_WEB_IDP_ORIGIN
  sed 's/^AXON__AUTH__MODE=.*/AXON__AUTH__MODE=api_key/' "$dotenv" > "$dotenv.tmp"
  mv "$dotenv.tmp" "$dotenv"
  if ! run_compose_config "$tmp" "$env" > "$out" 2> "$err"; then
    fail "$name" "failed in api_key mode with blank OIDC vars: $(cat "$err")"
    rm -rf "$tmp"
    TMP_DIR=""
    return
  fi
  if [ "$(grep -c '^      AXON__AUTH__MODE: api_key$' "$out" || true)" -ne 2 ]; then
    fail "$name" "expected AXON__AUTH__MODE: api_key for both server services"
    rm -rf "$tmp"
    TMP_DIR=""
    return
  fi

  rm -rf "$tmp"
  TMP_DIR=""
  ok "$name"
}

check_config() {
  check_config_env qa
  check_config_env production
}

main() {
  local target=${1:-all}
  case "$target" in
    context)
      check_context
      ;;
    config)
      check_config
      ;;
    all)
      check_context
      check_config
      ;;
    *)
      printf 'usage: %s [context|config]\n' "$0" >&2
      exit 2
      ;;
  esac
  if [ "$FAILED" -ne 0 ]; then
    exit 1
  fi
}

main "$@"
