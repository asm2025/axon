#!/usr/bin/env bash
# Smoke stack check: builds axon-server:smoke and axon-web:smoke (unless --no-build),
# starts docker/ci/docker-compose.smoke.yml, verifies health, readiness, auth config,
# web config/headers/404s, and clean SIGTERM shutdown, then always tears the stack down.
set -euo pipefail

CI_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
COMPOSE_FILE="$CI_DIR/docker-compose.smoke.yml"

NO_BUILD=0
case "${1-}" in
  "")
    ;;
  --no-build)
    NO_BUILD=1
    ;;
  *)
    printf 'usage: %s [--no-build]\n' "$0" >&2
    exit 2
    ;;
esac

if [ "$#" -gt 1 ]; then
  printf 'usage: %s [--no-build]\n' "$0" >&2
  exit 2
fi

FAILED=0

ok() {
  printf 'ok %s\n' "$1"
}

fail() {
  printf 'FAIL %s: %s\n' "$1" "$2"
  FAILED=1
}

# -p, because an exported COMPOSE_PROJECT_NAME outranks the file's `name:` and cleanup would
# then remove the containers and volumes of that project.
dc() {
  ( cd "$CI_DIR" && docker compose -p axon-smoke -f docker-compose.smoke.yml "$@" )
}

cleanup() {
  local rc=$?
  if [ -f "$COMPOSE_FILE" ]; then
    if [ "$FAILED" -ne 0 ] || [ "$rc" -ne 0 ]; then
      dc logs --no-color || true
    fi
    dc down --volumes --remove-orphans >/dev/null 2>&1 || true
  fi
}
trap cleanup EXIT INT TERM

if [ ! -f "$COMPOSE_FILE" ]; then
  fail compose "missing $COMPOSE_FILE"
  exit 1
fi

if [ "$NO_BUILD" -eq 0 ]; then
  if ! dc build; then
    fail build "docker compose build failed"
    exit 1
  fi
fi

if ! dc up -d --wait --no-build; then
  fail up "docker compose up -d --wait --no-build failed"
  exit 1
fi

port_of() {
  local service=$1 internal=$2 line
  line=$(dc port "$service" "$internal" | head -1 | tr -d '\r')
  printf '%s' "${line##*:}"
}

API_PORT=$(port_of axon-api 8080)
WORKER_PORT=$(port_of axon-worker 8081)
WEB_PORT=$(port_of axon-web 8082)

check_status() {
  local name=$1 url=$2 expected=$3 code
  code=$(curl -sS -w '\n%{http_code}' "$url" 2>/dev/null | tail -n 1 || true)
  if [ "$code" = "$expected" ]; then
    ok "$name"
  else
    fail "$name" "expected HTTP $expected, got '${code:-000}' ($url)"
  fi
}

check_status "api /health" "http://127.0.0.1:${API_PORT}/health" 200
check_status "api /ready" "http://127.0.0.1:${API_PORT}/ready" 200
check_status "worker /health" "http://127.0.0.1:${WORKER_PORT}/health" 200
check_status "worker /ready" "http://127.0.0.1:${WORKER_PORT}/ready" 200

auth_cfg=$(curl -sS "http://127.0.0.1:${API_PORT}/api/v1/auth/config" 2>/dev/null || true)
case "$auth_cfg" in
  *'"issuer":"http://axon-oidc:8080"'*)
    ok "api /api/v1/auth/config"
    ;;
  *)
    fail "api /api/v1/auth/config" "unexpected body: $auth_cfg"
    ;;
esac

web_cfg=$(curl -sS "http://127.0.0.1:${WEB_PORT}/config.json" 2>/dev/null || true)
expected_web_cfg='{"API_BASE_URL":"http://127.0.0.1:8080","ENV":"development"}'
if [ "$web_cfg" = "$expected_web_cfg" ]; then
  ok "web /config.json"
else
  fail "web /config.json" "expected '$expected_web_cfg', got '$web_cfg'"
fi

check_web_page() {
  local name=$1 path=$2 expected_status=$3 headers code
  headers=$(curl -sS -D - -o /dev/null "http://127.0.0.1:${WEB_PORT}${path}" 2>/dev/null | tr -d '\r' || true)
  code=$(printf '%s\n' "$headers" | head -1 | awk '{print $2}')
  if [ "$code" != "$expected_status" ]; then
    fail "$name" "expected HTTP $expected_status, got '${code:-000}'"
    return
  fi
  if ! printf '%s\n' "$headers" | grep -iq '^cache-control: no-cache$'; then
    fail "$name" "missing Cache-Control: no-cache"
    return
  fi
  if ! printf '%s\n' "$headers" | grep -iq "^content-security-policy: .*connect-src 'self' http://127.0.0.1:8080 http://axon-oidc:8080;"; then
    fail "$name" "missing expected CSP connect-src directive"
    return
  fi
  ok "$name"
}

check_web_page "web /" "/" 200
check_web_page "web /teams/x" "/teams/x" 200
check_web_page "web /assets/missing.js" "/assets/missing.js" 404

web_index=$(curl -sS "http://127.0.0.1:${WEB_PORT}/" 2>/dev/null || true)
inline_scripts=$(printf '%s' "$web_index" | grep -Eo '<script[^>]*>' | grep -Ev 'src=' || true)
if [ -z "$inline_scripts" ]; then
  ok "web / has no inline scripts"
else
  fail "web / has no inline scripts" "found script tag without src: $inline_scripts"
fi

asset_path=$(printf '%s' "$web_index" | grep -Eo '/assets/[^"[:space:]]+\.(js|css)' | head -1 || true)
if [ -z "$asset_path" ]; then
  fail "web hashed asset" "no /assets/*.js or /assets/*.css reference in /"
else
  headers=$(curl -sS -D - -o /dev/null "http://127.0.0.1:${WEB_PORT}${asset_path}" 2>/dev/null | tr -d '\r' || true)
  code=$(printf '%s\n' "$headers" | head -1 | awk '{print $2}')
  if [ "$code" != "200" ]; then
    fail "web hashed asset" "expected HTTP 200 for $asset_path, got '${code:-000}'"
  elif ! printf '%s\n' "$headers" | grep -iq '^cache-control: public, max-age=31536000, immutable$'; then
    fail "web hashed asset" "missing immutable Cache-Control for $asset_path"
  else
    ok "web hashed asset cache"
  fi
fi

headers=$(curl -sS -D - -o /dev/null "http://127.0.0.1:${WEB_PORT}/theme-init.js" 2>/dev/null | tr -d '\r' || true)
code=$(printf '%s\n' "$headers" | head -1 | awk '{print $2}')
if [ "$code" != "200" ]; then
  fail "web /theme-init.js" "expected HTTP 200, got '${code:-000}'"
elif ! printf '%s\n' "$headers" | grep -iq '^cache-control: no-cache$'; then
  fail "web /theme-init.js" "missing Cache-Control: no-cache"
else
  ok "web /theme-init.js"
fi

css_path=$(printf '%s' "$web_index" | grep -Eo '/assets/[^"[:space:]]+\.css' | head -1 || true)
if [ -z "$css_path" ]; then
  fail "web self-hosted font" "no /assets/*.css reference in /"
else
  css_body=$(curl -sS "http://127.0.0.1:${WEB_PORT}${css_path}" 2>/dev/null || true)
  font_path=$(printf '%s' "$css_body" | grep -Eo '/assets/[^"[:space:])]+\.woff2' | head -1 || true)
  if [ -z "$font_path" ]; then
    fail "web self-hosted font" "no /assets/*.woff2 reference in $css_path"
  else
    headers=$(curl -sS -D - -o /dev/null "http://127.0.0.1:${WEB_PORT}${font_path}" 2>/dev/null | tr -d '\r' || true)
    code=$(printf '%s\n' "$headers" | head -1 | awk '{print $2}')
    if [ "$code" != "200" ]; then
      fail "web self-hosted font" "expected HTTP 200 for $font_path, got '${code:-000}'"
    elif ! printf '%s\n' "$headers" | grep -iq '^cache-control: public, max-age=31536000, immutable$'; then
      fail "web self-hosted font" "missing immutable Cache-Control for $font_path"
    else
      ok "web self-hosted font"
    fi
  fi
fi

if docker run --rm --entrypoint sh axon-web:smoke -c 'test ! -f /usr/share/nginx/html/config.json'; then
  ok "web image strips development config.json"
else
  fail "web image strips development config.json" "/usr/share/nginx/html/config.json is baked into the image"
fi

if dc stop axon-api axon-worker >/dev/null 2>&1; then
  for svc in axon-api axon-worker; do
    cid=$(dc ps -a -q "$svc" | head -1 | tr -d '\r')
    exit_code=$(docker inspect --format '{{.State.ExitCode}}' "$cid" 2>/dev/null | tr -d '\r' || printf 'unknown')
    if [ "$exit_code" = "0" ]; then
      ok "stop $svc"
    else
      fail "stop $svc" "expected exit code 0, got $exit_code"
    fi
  done
else
  fail "stop services" "docker compose stop axon-api axon-worker failed"
fi

if [ "$FAILED" -ne 0 ]; then
  exit 1
fi
