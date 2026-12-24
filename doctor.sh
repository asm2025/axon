#!/usr/bin/env bash
set -uo pipefail

DOCTOR_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
. "$DOCTOR_ROOT/scripts/lib/common.sh"

DOCTOR_ENV="development"
DOCTOR_SELECT=" "
DOCTOR_FAILED=0
DOCTOR_OFFLINE=0
DOCTOR_OS=""
DOCTOR_OPENSSL=""
DOCTOR_POSTGRES_CHECKED=0
DOCTOR_POSTGRES_OK=0
DOCTOR_TOOL_DOCKER=""

doctor_show_help() {
  cat <<'EOF'
doctor: check whether this machine and an environment's configuration are ready.

USAGE
  ./doctor.sh <command> [env]

COMMANDS
  check [env]             Run the readiness checks (default environment: development).
  help                    Show this help.

OPTIONS
  env                     development (default), qa or production.
  AXON_DOCTOR_ONLY        Comma-separated check names: tools, docker, cargo, sqlx, 7z, openssl,
                          pnpm, flutter, vault, certificate, certificate-trusted, hosts, postgres,
                          migration, identity, zitadel-bootstrap, web-packages for development;
                          vault or deployment for qa and production.
  AXON_DOCTOR_OFFLINE     1 skips the postgres, migration and identity probes; 0 or empty runs them.

EXAMPLES
  ./doctor.sh check
  ./doctor.sh check development
  AXON_DOCTOR_ONLY=tools,vault ./doctor.sh check development
  AXON_DOCTOR_OFFLINE=1 ./doctor.sh check development

EXIT CODES
  0  no FAIL row (WARN and SKIP rows included)
  1  at least one FAIL row, refused guard or failure
  2  usage error

MORE
  docs/scripts.md
EOF
}

doctor_usage_error() {
  axon_usage_error './doctor.sh' "$1" || true
  exit 2
}

doctor_row() {
  local name=$1 status=$2 detail=$3
  printf '%s %s %s\n' "$status" "$name" "$detail"
  if [ "$status" = "FAIL" ]; then
    DOCTOR_FAILED=1
  fi
}

doctor_selected() {
  case "$DOCTOR_SELECT" in
    *" $1 "*)
      return 0
      ;;
  esac
  return 1
}

doctor_list_contains() {
  local list=$1 item=$2 entry
  for entry in $list; do
    if [ "$entry" = "$item" ]; then
      return 0
    fi
  done
  return 1
}

doctor_build_selection() {
  local env=$1 raw item requested=" " row rows allowed
  local tool_rows="docker cargo sqlx 7z openssl pnpm flutter"
  if [ "$env" = "development" ]; then
    rows="docker cargo sqlx 7z openssl pnpm flutter vault certificate certificate-trusted hosts postgres migration identity zitadel-bootstrap web-packages"
    allowed="tools $rows"
  else
    rows="vault deployment"
    allowed="vault deployment"
  fi
  if [ "${AXON_DOCTOR_ONLY+x}" != x ]; then
    DOCTOR_SELECT=" $rows "
    return 0
  fi
  raw=${AXON_DOCTOR_ONLY}
  case "$raw" in
    ''|,*|*,|*,,*)
      doctor_usage_error "AXON_DOCTOR_ONLY has an empty check name"
      ;;
  esac
  local old_ifs=$IFS
  IFS=','
  for item in $raw; do
    IFS=$old_ifs
    if ! doctor_list_contains "$allowed" "$item"; then
      doctor_usage_error "unknown or inapplicable check '$item' for $env"
    fi
    if [ "$item" = "tools" ]; then
      local tool
      for tool in $tool_rows; do
        requested="$requested$tool "
      done
    else
      requested="$requested$item "
    fi
    IFS=','
  done
  IFS=$old_ifs
  for row in $rows; do
    case "$requested" in
      *" $row "*)
        DOCTOR_SELECT="$DOCTOR_SELECT$row "
        ;;
    esac
  done
  return 0
}

doctor_detect_os() {
  if [ -n "${AXON_OS:-}" ]; then
    DOCTOR_OS=$AXON_OS
    return 0
  fi
  case "$(uname -s 2>/dev/null || printf '')" in
    MINGW*|MSYS*|CYGWIN*)
      DOCTOR_OS=windows
      ;;
    Darwin)
      DOCTOR_OS=macos
      ;;
    *)
      DOCTOR_OS=linux
      ;;
  esac
}

doctor_install_hint() {
  local tool=$1
  case "$tool" in
    docker)
      case "$DOCTOR_OS" in
        windows) printf 'winget install Docker.DockerDesktop' ;;
        macos) printf 'brew install --cask docker' ;;
        *) printf 'sudo apt install docker.io docker-compose-v2' ;;
      esac
      ;;
    cargo)
      case "$DOCTOR_OS" in
        windows) printf 'winget install Rustlang.Rustup then rustup default stable' ;;
        macos) printf 'brew install rustup-init then rustup default stable' ;;
        *) printf "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" ;;
      esac
      ;;
    sqlx)
      local expected=${DOCTOR_SQLX_EXPECTED:-0.9.1}
      printf 'cargo install sqlx-cli --version %s --locked' "$expected"
      ;;
    7z)
      case "$DOCTOR_OS" in
        windows) printf 'winget install 7zip.7zip' ;;
        macos) printf 'brew install sevenzip' ;;
        *) printf 'sudo apt install 7zip' ;;
      esac
      ;;
    openssl)
      case "$DOCTOR_OS" in
        windows) printf 'winget install Git.Git (includes OpenSSL)' ;;
        macos) printf 'brew install openssl' ;;
        *) printf 'sudo apt install openssl' ;;
      esac
      ;;
    pnpm)
      case "$DOCTOR_OS" in
        windows) printf 'winget install pnpm.pnpm' ;;
        macos) printf 'brew install pnpm' ;;
        *) printf 'corepack enable pnpm' ;;
      esac
      ;;
    flutter)
      printf 'install Flutter from https://docs.flutter.dev/get-started/install'
      ;;
    *)
      printf 'install %s' "$tool"
      ;;
  esac
}

doctor_path_for_openssl() {
  local path=$1
  case "$(uname -s 2>/dev/null || printf '')" in
    MINGW*|MSYS*|CYGWIN*)
      if command -v cygpath >/dev/null 2>&1; then
        cygpath -m "$path"
        return 0
      fi
      ;;
  esac
  printf '%s' "$path"
}

doctor_openssl_run() {
  MSYS_NO_PATHCONV=1 "$DOCTOR_OPENSSL" "$@"
}

doctor_capture() {
  local out rc=0
  out=$("$@" </dev/null 2>&1) || rc=$?
  DOCTOR_OUT=$out
  DOCTOR_RC=$rc
}

doctor_capture_stdout() {
  local out rc=0
  out=$("$@" </dev/null 2>/dev/null) || rc=$?
  DOCTOR_OUT=$out
  DOCTOR_RC=$rc
}

doctor_open_tool() {
  command -v "$1" 2>/dev/null || true
}

doctor_check_docker() {
  local docker
  docker=$(axon_docker 2>/dev/null) || docker=""
  if [ -z "$docker" ]; then
    doctor_row docker FAIL "docker not found; fix: $(doctor_install_hint docker)"
    return 0
  fi
  doctor_capture "$docker" --version
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row docker FAIL "docker --version failed; fix: $(doctor_install_hint docker)"
    return 0
  fi
  doctor_capture "$docker" compose version
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row docker FAIL "docker compose v2 not found; fix: $(doctor_install_hint docker)"
    return 0
  fi
  doctor_row docker PASS "docker and docker compose are available"
}

doctor_check_cargo() {
  local cargo
  cargo=$(doctor_open_tool cargo)
  if [ -z "$cargo" ]; then
    doctor_row cargo FAIL "cargo not found; fix: $(doctor_install_hint cargo)"
    return 0
  fi
  doctor_capture "$cargo" --version
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row cargo FAIL "cargo --version failed; fix: $(doctor_install_hint cargo)"
    return 0
  fi
  doctor_row cargo PASS "cargo is available"
}

doctor_sqlx_lock_version() {
  local lock="$AXON_ROOT/backend/Cargo.lock"
  if [ ! -f "$lock" ]; then
    return 1
  fi
  local line version="" in_sqlx=0
  while IFS= read -r line || [ -n "$line" ]; do
    line=${line%$'\r'}
    case "$line" in
      '[[package]]')
        if [ "$in_sqlx" = 1 ] && [ -n "$version" ]; then
          printf '%s\n' "$version"
          return 0
        fi
        in_sqlx=0
        version=""
        ;;
      'name = "sqlx"')
        in_sqlx=1
        ;;
      'version = "'*)
        if [ "$in_sqlx" = 1 ]; then
          local value=${line#version = \"}
          version=${value%\"}
        fi
        ;;
    esac
  done < "$lock"
  if [ "$in_sqlx" = 1 ] && [ -n "$version" ]; then
    printf '%s\n' "$version"
    return 0
  fi
  return 1
}

doctor_check_sqlx() {
  local expected sqlx actual
  expected=$(doctor_sqlx_lock_version) || expected=""
  DOCTOR_SQLX_EXPECTED=${expected:-0.9.1}
  sqlx=$(doctor_open_tool sqlx)
  if [ -z "$sqlx" ]; then
    doctor_row sqlx FAIL "sqlx-cli not found; fix: $(doctor_install_hint sqlx)"
    return 0
  fi
  if [ -z "$expected" ]; then
    doctor_row sqlx FAIL "could not read the sqlx version from backend/Cargo.lock; fix: restore backend/Cargo.lock"
    return 0
  fi
  doctor_capture "$sqlx" --version
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row sqlx FAIL "sqlx --version failed; fix: $(doctor_install_hint sqlx)"
    return 0
  fi
  actual=$(printf '%s\n' "$DOCTOR_OUT" | grep -Eo '[0-9]+\.[0-9]+\.[0-9]+[0-9A-Za-z.+-]*' | head -1 || true)
  if [ "$actual" != "$expected" ]; then
    doctor_row sqlx FAIL "sqlx-cli ${actual:-unknown} does not match workspace sqlx $expected; fix: $(doctor_install_hint sqlx)"
    return 0
  fi
  doctor_row sqlx PASS "sqlx-cli matches workspace sqlx $expected"
}

doctor_check_7z() {
  local seven
  seven=$(axon_find_7z 2>/dev/null) || seven=""
  if [ -z "$seven" ]; then
    doctor_row 7z FAIL "7z not found; fix: $(doctor_install_hint 7z)"
    return 0
  fi
  doctor_capture "$seven" i
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row 7z FAIL "7z i failed; fix: $(doctor_install_hint 7z)"
    return 0
  fi
  doctor_row 7z PASS "7-Zip is available"
}

doctor_check_openssl() {
  DOCTOR_OPENSSL=$(axon_find_openssl 2>/dev/null) || DOCTOR_OPENSSL=""
  if [ -z "$DOCTOR_OPENSSL" ]; then
    doctor_row openssl FAIL "openssl not found; fix: $(doctor_install_hint openssl)"
    return 0
  fi
  doctor_capture "$DOCTOR_OPENSSL" version
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row openssl FAIL "openssl version failed; fix: $(doctor_install_hint openssl)"
    return 0
  fi
  doctor_row openssl PASS "openssl is available"
}

doctor_check_pnpm() {
  local pnpm
  pnpm=$(doctor_open_tool pnpm)
  if [ -z "$pnpm" ]; then
    doctor_row pnpm WARN "pnpm not found (optional); fix: $(doctor_install_hint pnpm)"
    return 0
  fi
  doctor_capture "$pnpm" --version
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row pnpm WARN "pnpm --version failed (optional); fix: $(doctor_install_hint pnpm)"
    return 0
  fi
  doctor_row pnpm PASS "pnpm is available"
}

doctor_flutter_pin() {
  local file="$AXON_ROOT/app/pubspec.yaml"
  if [ ! -f "$file" ]; then
    return 2
  fi
  local line trimmed in_env=0
  while IFS= read -r line || [ -n "$line" ]; do
    line=${line%$'\r'}
    local indented=0
    case "$line" in
      [[:space:]]*)
        indented=1
        ;;
    esac
    trimmed=$line
    trimmed=${trimmed#"${trimmed%%[![:space:]]*}"}
    if [ "$indented" -eq 0 ]; then
      if [ "$trimmed" = "environment:" ] || [ "$trimmed" = "environment: #"* ]; then
        in_env=1
      else
        in_env=0
      fi
      continue
    fi
    if [ "$in_env" -eq 1 ]; then
      case "$trimmed" in
        flutter:*)
          local value=${trimmed#flutter:}
          value=${value#"${value%%[![:space:]]*}"}
          value=${value%%#*}
          value=${value%"${value##*[![:space:]]}"}
          case "$value" in
            \"*\") value=${value#\"}; value=${value%\"} ;;
            \'*\') value=${value#\'}; value=${value%\'} ;;
          esac
          if [ -n "$value" ]; then
            printf '%s\n' "$value"
            return 0
          fi
          ;;
      esac
    fi
  done < "$file"
  return 1
}

doctor_check_flutter() {
  local flutter actual pin rc=0
  flutter=$(doctor_open_tool flutter)
  if [ -z "$flutter" ]; then
    doctor_row flutter WARN "flutter not found (optional); fix: $(doctor_install_hint flutter)"
    return 0
  fi
  doctor_capture "$flutter" --version --suppress-analytics
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row flutter WARN "flutter --version failed (optional); fix: $(doctor_install_hint flutter)"
    return 0
  fi
  actual=$(printf '%s\n' "$DOCTOR_OUT" | sed -n 's/.*Flutter[[:space:]]\{1,\}\([0-9][0-9A-Za-z.+-]*\).*/\1/p' | head -1)
  pin=$(doctor_flutter_pin) || rc=$?
  if [ "$rc" -eq 2 ]; then
    doctor_row flutter PASS "flutter is available"
    return 0
  fi
  if [ "$rc" -ne 0 ] || [ -z "$pin" ]; then
    doctor_row flutter PASS "flutter is available"
    return 0
  fi
  if [ "${actual:-}" != "$pin" ]; then
    doctor_row flutter WARN "flutter ${actual:-unknown} does not match app/pubspec.yaml pin $pin; fix: install Flutter $pin"
    return 0
  fi
  doctor_row flutter PASS "flutter matches app/pubspec.yaml pin $pin"
}

doctor_vault_issue() {
  DOCTOR_VAULT_ISSUES="${DOCTOR_VAULT_ISSUES}$1; "
}

doctor_check_vault_file() {
  local env=$1 file=$2
  shift 2
  local path="$AXON_VAULT_DIR/$env/$file" key value
  if [ ! -f "$path" ]; then
    doctor_vault_issue "!ref/vault/$env/$file is missing"
    return 0
  fi
  for key in "$@"; do
    value=$(axon_vault_get "$path" "$key" 2>/dev/null || true)
    if [ -z "$value" ]; then
      doctor_vault_issue "!ref/vault/$env/$file $key is missing or empty"
    fi
  done
  return 0
}

doctor_check_vault() {
  local env=$DOCTOR_ENV file pu pp au ap zu zp
  DOCTOR_VAULT_ISSUES=""
  doctor_check_vault_file "$env" postgres.env POSTGRES_USER POSTGRES_PASSWORD
  doctor_check_vault_file "$env" axon.env AXON__DATABASE__USERNAME AXON__DATABASE__PASSWORD AXON__CRYPTO__KEYS AXON__AUTH__API_KEY
  if [ "$env" = "development" ]; then
    doctor_check_vault_file "$env" zitadel.env ZITADEL_MASTERKEY \
      ZITADEL_DATABASE_POSTGRES_USER_USERNAME ZITADEL_DATABASE_POSTGRES_USER_PASSWORD \
      ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD
  fi
  pu=$(axon_vault_get "$AXON_VAULT_DIR/$env/postgres.env" POSTGRES_USER 2>/dev/null || true)
  pp=$(axon_vault_get "$AXON_VAULT_DIR/$env/postgres.env" POSTGRES_PASSWORD 2>/dev/null || true)
  au=$(axon_vault_get "$AXON_VAULT_DIR/$env/axon.env" AXON__DATABASE__USERNAME 2>/dev/null || true)
  ap=$(axon_vault_get "$AXON_VAULT_DIR/$env/axon.env" AXON__DATABASE__PASSWORD 2>/dev/null || true)
  if [ -n "$pu" ] && [ -n "$au" ] && [ "$pu" != "$au" ]; then
    doctor_vault_issue "axon.env AXON__DATABASE__USERNAME does not match postgres.env POSTGRES_USER; make the copied login equal"
  fi
  if [ -n "$pp" ] && [ -n "$ap" ] && [ "$pp" != "$ap" ]; then
    doctor_vault_issue "axon.env AXON__DATABASE__PASSWORD does not match postgres.env POSTGRES_PASSWORD; make the copied password equal"
  fi
  if [ "$env" = "development" ]; then
    zu=$(axon_vault_get "$AXON_VAULT_DIR/$env/zitadel.env" ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME 2>/dev/null || true)
    zp=$(axon_vault_get "$AXON_VAULT_DIR/$env/zitadel.env" ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD 2>/dev/null || true)
    if [ -n "$pu" ] && [ -n "$zu" ] && [ "$pu" != "$zu" ]; then
      doctor_vault_issue "zitadel.env ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME does not match postgres.env POSTGRES_USER; make the copied login equal"
    fi
    if [ -n "$pp" ] && [ -n "$zp" ] && [ "$pp" != "$zp" ]; then
      doctor_vault_issue "zitadel.env ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD does not match postgres.env POSTGRES_PASSWORD; make the copied password equal"
    fi
  fi
  if [ -n "$DOCTOR_VAULT_ISSUES" ]; then
    local detail=${DOCTOR_VAULT_ISSUES%; }
    doctor_row vault FAIL "$detail; fix: run ./vault.sh init $env and align copied logins"
  else
    doctor_row vault PASS "all vault files and keys are present and copied logins match"
  fi
}

# The value Compose would use: the process environment, then docker/.env read by Compose's own
# rules (the last duplicate wins, and an unquoted value ends at " #").
doctor_effective_value() {
  local key=$1 file="$AXON_ROOT/docker/.env" line value="" found=1
  if printenv "$key" >/dev/null 2>&1; then
    printf '%s' "$(printenv "$key")"
    return 0
  fi
  if [ ! -f "$file" ]; then
    return 1
  fi
  while IFS= read -r line || [ -n "$line" ]; do
    line=${line%$'\r'}
    line=${line#"${line%%[![:space:]]*}"}
    case "$line" in
      'export '*)
        line=${line#export }
        line=${line#"${line%%[![:space:]]*}"}
        ;;
    esac
    case "$line" in
      "$key"*) line=${line#"$key"} ;;
      *) continue ;;
    esac
    line=${line#"${line%%[![:space:]]*}"}
    case "$line" in
      '='*) line=${line#=} ;;
      *) continue ;;
    esac
    line=${line#"${line%%[![:space:]]*}"}
    case "$line" in
      \"*\"*) value=${line#\"}; value=${value%%\"*} ;;
      \'*\'*) value=${line#\'}; value=${value%%\'*} ;;
      *)
        value=${line%%" #"*}
        value=${value%"${value##*[![:space:]]}"}
        ;;
    esac
    found=0
  done < "$file"
  printf '%s' "$value"
  return "$found"
}

doctor_deployment_value_nonempty() {
  local key=$1 value
  if value=$(doctor_effective_value "$key"); then
    if [ -n "$value" ]; then
      return 0
    fi
  fi
  return 1
}

doctor_check_deployment() {
  local env=$DOCTOR_ENV missing="" key value issues="" client_any=0 email subject mode
  local required="AXON__SERVER__PUBLIC_URL AXON__SERVER__WEB_URL AXON__SERVER__TRUSTED_PROXIES AXON_WEB_API_BASE_URL"
  if [ "$env" = "production" ]; then
    required="$required AXON_SERVER_IMAGE AXON_WEB_IMAGE"
  fi
  mode=$(doctor_effective_value AXON__AUTH__MODE 2>/dev/null || true)
  if [ -z "$mode" ]; then
    mode=oidc
  fi
  case "$mode" in
    oidc)
      required="$required AXON__AUTH__OIDC__ISSUER AXON__AUTH__OIDC__AUDIENCES"
      ;;
    api_key)
      ;;
    *)
      issues="AXON__AUTH__MODE must be oidc or api_key; fix: set AXON__AUTH__MODE to oidc or api_key in docker/.env or the environment"
      ;;
  esac
  for key in $required; do
    if ! doctor_deployment_value_nonempty "$key"; then
      if [ -n "$missing" ]; then
        missing="$missing, $key"
      else
        missing=$key
      fi
    fi
  done
  if [ -n "$missing" ]; then
    if [ -n "$issues" ]; then issues="$issues; "; fi
    issues="${issues}missing required settings: $missing; fix: copy docker/.env.example to docker/.env and set them"
  fi
  if [ "$mode" = oidc ]; then
    for key in AXON__AUTH__OIDC__WEB_CLIENT_ID AXON__AUTH__OIDC__APP_CLIENT_ID AXON__AUTH__OIDC__CLI_CLIENT_ID; do
      if doctor_deployment_value_nonempty "$key"; then
        client_any=1
      fi
    done
    if [ "$client_any" -ne 1 ]; then
      if [ -n "$issues" ]; then issues="$issues; "; fi
      issues="${issues}at least one of AXON__AUTH__OIDC__WEB_CLIENT_ID, AXON__AUTH__OIDC__APP_CLIENT_ID or AXON__AUTH__OIDC__CLI_CLIENT_ID is required; fix: set one in docker/.env or the environment"
    fi
  fi
  email=$(doctor_effective_value AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL 2>/dev/null || true)
  subject=$(doctor_effective_value AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT 2>/dev/null || true)
  if [ -n "$email" ] && [ -n "$subject" ]; then
    if [ -n "$issues" ]; then issues="$issues; "; fi
    issues="${issues}AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL and AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT are both set; fix: keep only one by editing docker/.env or the environment"
  fi
  if [ -n "$issues" ]; then
    doctor_row deployment FAIL "$issues"
  else
    doctor_row deployment PASS "all required deployment settings are set"
  fi
}

doctor_check_certificate() {
  local dir missing="" file
  dir=$(axon_cert_dir)
  for file in axon-dev-ca.crt axon-dev-ca.key axon.local.crt axon.local.key axon.local.pfx; do
    if [ ! -s "$dir/$file" ]; then
      missing="$missing $file"
    fi
  done
  if [ -n "$missing" ]; then
    doctor_row certificate FAIL "certificate files missing or empty:$missing; fix: ./cert.sh gen"
    return 0
  fi
  if [ -z "$DOCTOR_OPENSSL" ]; then
    DOCTOR_OPENSSL=$(axon_find_openssl 2>/dev/null) || DOCTOR_OPENSSL=""
  fi
  if [ -z "$DOCTOR_OPENSSL" ]; then
    doctor_row certificate FAIL "openssl not found; fix: $(doctor_install_hint openssl)"
    return 0
  fi
  local ca leaf
  ca=$(doctor_path_for_openssl "$dir/axon-dev-ca.crt")
  leaf=$(doctor_path_for_openssl "$dir/axon.local.crt")
  doctor_capture doctor_openssl_run verify -CAfile "$ca" -purpose sslserver -verify_hostname axon.local "$leaf"
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row certificate FAIL "certificate failed chain, purpose or hostname verification; fix: ./cert.sh gen"
    return 0
  fi
  doctor_capture doctor_openssl_run x509 -checkend 0 -noout -in "$leaf"
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row certificate FAIL "server certificate is expired; fix: ./cert.sh gen"
    return 0
  fi
  doctor_capture doctor_openssl_run x509 -checkend 2592000 -noout -in "$leaf"
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row certificate WARN "server certificate expires within 30 days; fix: ./cert.sh gen"
    return 0
  fi
  doctor_row certificate PASS "certificate chain, purpose, hostname and expiry are valid"
}

doctor_check_certificate_trusted() {
  local dir ca leaf fingerprint normalized
  dir=$(axon_cert_dir)
  ca="$dir/axon-dev-ca.crt"
  leaf="$dir/axon.local.crt"
  if [ ! -s "$ca" ]; then
    doctor_row certificate-trusted FAIL "missing $ca; fix: ./cert.sh gen"
    return 0
  fi
  case "$DOCTOR_OS" in
    windows)
      if [ -z "$DOCTOR_OPENSSL" ]; then
        DOCTOR_OPENSSL=$(axon_find_openssl 2>/dev/null) || DOCTOR_OPENSSL=""
      fi
      if [ -z "$DOCTOR_OPENSSL" ]; then
        doctor_row certificate-trusted FAIL "openssl not found; fix: $(doctor_install_hint openssl)"
        return 0
      fi
      doctor_capture doctor_openssl_run x509 -noout -fingerprint -sha1 -in "$(doctor_path_for_openssl "$ca")"
      if [ "$DOCTOR_RC" -ne 0 ]; then
        doctor_row certificate-trusted FAIL "could not compute the CA fingerprint; fix: ./cert.sh gen"
        return 0
      fi
      fingerprint=$(printf '%s' "$DOCTOR_OUT" | tr -cd '0-9A-Fa-f' | tr 'A-F' 'a-f' | tail -c 40)
      if [ "${#fingerprint}" -ne 40 ]; then
        doctor_row certificate-trusted FAIL "could not parse the CA fingerprint; fix: ./cert.sh gen"
        return 0
      fi
      if ! command -v certutil >/dev/null 2>&1; then
        doctor_row certificate-trusted FAIL "certutil not found; fix: run ./cert.sh trust on Windows"
        return 0
      fi
      doctor_capture certutil -store Root "Axon Development CA"
      if [ "$DOCTOR_RC" -ne 0 ]; then
        doctor_row certificate-trusted FAIL "the dev CA is not trusted in the Root store; fix: ./cert.sh trust"
        return 0
      fi
      normalized=$(printf '%s' "$DOCTOR_OUT" | tr -cd '0-9A-Fa-f' | tr 'A-F' 'a-f')
      case "$normalized" in
        *"$fingerprint"*)
          doctor_row certificate-trusted PASS "the dev CA is trusted in the Windows Root store"
          ;;
        *)
          doctor_row certificate-trusted FAIL "the dev CA is not trusted in the Root store; fix: ./cert.sh trust"
          ;;
      esac
      ;;
    macos)
      if [ ! -s "$leaf" ]; then
        doctor_row certificate-trusted FAIL "missing $leaf; fix: ./cert.sh gen"
        return 0
      fi
      if ! command -v security >/dev/null 2>&1; then
        doctor_row certificate-trusted FAIL "security not found; fix: run ./cert.sh trust"
        return 0
      fi
      doctor_capture security verify-cert -L -c "$(doctor_path_for_openssl "$leaf")"
      if [ "$DOCTOR_RC" -ne 0 ]; then
        doctor_row certificate-trusted FAIL "the dev certificate is not trusted; fix: ./cert.sh trust"
        return 0
      fi
      doctor_row certificate-trusted PASS "the dev certificate is trusted"
      ;;
    *)
      if [ ! -s "$leaf" ]; then
        doctor_row certificate-trusted FAIL "missing $leaf; fix: ./cert.sh gen"
        return 0
      fi
      if [ -z "$DOCTOR_OPENSSL" ]; then
        DOCTOR_OPENSSL=$(axon_find_openssl 2>/dev/null) || DOCTOR_OPENSSL=""
      fi
      if [ -z "$DOCTOR_OPENSSL" ]; then
        doctor_row certificate-trusted FAIL "openssl not found; fix: $(doctor_install_hint openssl)"
        return 0
      fi
      doctor_capture doctor_openssl_run verify "$(doctor_path_for_openssl "$leaf")"
      if [ "$DOCTOR_RC" -ne 0 ]; then
        doctor_row certificate-trusted FAIL "the dev certificate is not trusted by the system store; fix: ./cert.sh trust"
        return 0
      fi
      doctor_row certificate-trusted PASS "the dev certificate is trusted by the system store"
      ;;
  esac
}

doctor_check_hosts() {
  local file line stripped token address found_v4=0 found_v6=0 rest
  if [ -n "${AXON_HOSTS_FILE:-}" ]; then
    file=$AXON_HOSTS_FILE
  else
    case "$DOCTOR_OS" in
      windows)
        local root=${SYSTEMROOT:-/c/Windows}
        if command -v cygpath >/dev/null 2>&1; then
          root=$(cygpath -u "$root" 2>/dev/null || printf '%s' "$root")
        fi
        file="$root/System32/drivers/etc/hosts"
        ;;
      *)
        file=/etc/hosts
        ;;
    esac
  fi
  if [ ! -r "$file" ]; then
    doctor_row hosts FAIL "hosts file is not readable: $file; add '127.0.0.1 axon.local' and '::1 axon.local'"
    return 0
  fi
  while IFS= read -r line || [ -n "$line" ]; do
    line=${line%$'\r'}
    stripped=${line%%#*}
    stripped=${stripped#"${stripped%%[![:space:]]*}"}
    stripped=${stripped%"${stripped##*[![:space:]]}"}
    if [ -z "$stripped" ]; then
      continue
    fi
    address=${stripped%%[[:space:]]*}
    rest=${stripped#"$address"}
    for token in $rest; do
      if [ "$token" = "axon.local" ]; then
        if [ "$address" = "127.0.0.1" ]; then
          found_v4=1
        elif [ "$address" = "::1" ]; then
          found_v6=1
        fi
      fi
    done
  done < "$file"
  if [ "$found_v4" -ne 1 ] || [ "$found_v6" -ne 1 ]; then
    doctor_row hosts FAIL "hosts is missing an axon.local entry; add both '127.0.0.1 axon.local' and '::1 axon.local' to $file"
  else
    doctor_row hosts PASS "hosts maps axon.local to 127.0.0.1 and ::1"
  fi
}

doctor_check_postgres() {
  local config_ok=1 port query_out
  if [ "$DOCTOR_OFFLINE" -eq 1 ]; then
    doctor_row postgres SKIP "offline"
    return 0
  fi
  DOCTOR_POSTGRES_CHECKED=1
  DOCTOR_POSTGRES_OK=0
  if ! axon_read_dev_db 2>/dev/null; then
    doctor_row postgres FAIL "development database URL could not be read; fix: repair backend/config/development.toml"
    return 0
  fi
  if ! axon_check_postgres_env development required 2>/dev/null; then
    doctor_row postgres FAIL "axon-postgres is not the running development container; fix: ./compose.sh up development"
    return 0
  fi
  port=$AXON_DEV_DB_PORT
  if ! axon_check_dev_port "$port" 2>/dev/null; then
    doctor_row postgres FAIL "development port $port is not published from axon-postgres 5432/tcp; fix: recreate the development stack with ./compose.sh up development"
    return 0
  fi
  doctor_capture_stdout axon_pg_local axon psql -c 'SELECT 1'
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row postgres FAIL "Postgres did not answer SELECT 1 in axon; fix: check ./compose.sh logs development axon-postgres"
    return 0
  fi
  DOCTOR_POSTGRES_OK=1
  doctor_row postgres PASS "development Postgres is running, published on port $port and answers SELECT 1"
}

doctor_check_migration() {
  if [ "$DOCTOR_OFFLINE" -eq 1 ]; then
    doctor_row migration SKIP "offline"
    return 0
  fi
  if [ "$DOCTOR_POSTGRES_CHECKED" -eq 1 ] && [ "$DOCTOR_POSTGRES_OK" -ne 1 ]; then
    doctor_row migration SKIP "postgres is unavailable"
    return 0
  fi
  if [ "$DOCTOR_POSTGRES_CHECKED" -ne 1 ]; then
    if ! axon_check_postgres_env development required 2>/dev/null; then
      doctor_row migration FAIL "development Postgres is unavailable; fix: ./compose.sh up development"
      return 0
    fi
  fi
  doctor_capture_stdout axon_pg_local axon psql -t -A -c "SELECT to_regclass('public._sqlx_migrations')"
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row migration FAIL "could not inspect public._sqlx_migrations; fix: check Postgres connectivity and permissions"
    return 0
  fi
  local table_out
  table_out=$(printf '%s' "$DOCTOR_OUT" | tr -d '\r\n ')
  if [ -z "$table_out" ]; then
    doctor_row migration SKIP "database has no migration table; run cargo serve"
    return 0
  fi
  doctor_capture_stdout axon_pg_local axon psql -t -A -F '|' -c "SELECT version, success, encode(checksum, 'hex') FROM public._sqlx_migrations WHERE version = 1"
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row migration FAIL "could not read migration 1; fix: check Postgres connectivity and permissions"
    return 0
  fi
  local row
  row=$(printf '%s\n' "$DOCTOR_OUT" | tr -d '\r' | sed '/^[[:space:]]*$/d' | head -1)
  if [ -z "$row" ]; then
    doctor_row migration SKIP "database has no applied migration 1; run cargo serve"
    return 0
  fi
  local version success hex
  version=${row%%|*}
  local rest=${row#*|}
  success=${rest%%|*}
  hex=${rest#*|}
  if [ "$success" != "t" ] && [ "$success" != "true" ]; then
    doctor_row migration FAIL "migration 1 failed or is marked unsuccessful; fix: ./db.sh drop development (this deletes all data in the axon database)"
    return 0
  fi
  if [ -z "$DOCTOR_OPENSSL" ]; then
    DOCTOR_OPENSSL=$(axon_find_openssl 2>/dev/null) || DOCTOR_OPENSSL=""
  fi
  if [ -z "$DOCTOR_OPENSSL" ]; then
    doctor_row migration FAIL "openssl not found; fix: $(doctor_install_hint openssl)"
    return 0
  fi
  local migration_file="$AXON_ROOT/backend/crates/data/migrations/0001_InitialSchema.sql"
  doctor_capture doctor_openssl_run dgst -sha384 "$(doctor_path_for_openssl "$migration_file")"
  if [ "$DOCTOR_RC" -ne 0 ]; then
    doctor_row migration FAIL "could not hash 0001_InitialSchema.sql; fix: verify openssl and backend/crates/data/migrations/0001_InitialSchema.sql"
    return 0
  fi
  local expected
  expected=$(printf '%s\n' "$DOCTOR_OUT" | grep -Eo '[0-9a-fA-F]{96}' | tail -1 | tr 'A-F' 'a-f')
  hex=$(printf '%s' "$hex" | tr 'A-F' 'a-f')
  if [ -z "$expected" ] || [ "$hex" != "$expected" ]; then
    doctor_row migration FAIL "migration 1 checksum differs from 0001_InitialSchema.sql; fix: ./db.sh drop development (this deletes all data in the axon database)"
    return 0
  fi
  doctor_row migration PASS "applied migration 1 matches 0001_InitialSchema.sql"
}

doctor_local_issuer() {
  local file issuer="https://axon.local:44400"
  for file in development.toml local.toml; do
    if [ -f "$AXON_ROOT/backend/config/$file" ]; then
      doctor_read_auth_toml "$AXON_ROOT/backend/config/$file"
      if [ -n "$DOCTOR_TOML_ISSUER" ]; then
        issuer=$DOCTOR_TOML_ISSUER
      fi
    fi
  done
  printf '%s\n' "$issuer"
}

doctor_fetch_identity() {
  local curl expected_issuer out rc=0 url="https://axon.local:44400/.well-known/openid-configuration"
  curl=$(doctor_open_tool curl)
  if [ -z "$curl" ]; then
    doctor_row identity FAIL "curl not found; fix: install curl"
    return 0
  fi
  local args=(--disable --fail --silent --show-error --connect-timeout 5 --max-time 15)
  if [ "$DOCTOR_OS" = "windows" ]; then
    args+=(--ssl-revoke-best-effort)
  fi
  args+=("$url")
  out=$("$curl" "${args[@]}" </dev/null 2>/dev/null) || rc=$?
  if [ "$rc" -ne 0 ]; then
    doctor_row identity FAIL "Zitadel discovery failed over trusted TLS; fix: ./compose.sh up development, check hosts and ./cert.sh trust"
    return 0
  fi
  expected_issuer=$(doctor_local_issuer)
  local actual
  actual=$(printf '%s\n' "$out" | tr -d '\r' | sed -n 's/.*"issuer"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -1)
  if [ -z "$actual" ] || [ "$actual" != "$expected_issuer" ]; then
    doctor_row identity FAIL "Zitadel discovery issuer does not match $expected_issuer; fix: ./compose.sh up development, check hosts and ./cert.sh trust"
    return 0
  fi
  doctor_row identity PASS "Zitadel discovery answers over trusted TLS"
}

doctor_strip_toml_comment() {
  local input=$1 out="" i=0 len c quote="" next
  len=${#input}
  while [ "$i" -lt "$len" ]; do
    c=${input:$i:1}
    if [ -n "$quote" ]; then
      if [ "$c" = "\\" ] && [ "$quote" = '"' ] && [ $((i + 1)) -lt "$len" ]; then
        next=${input:$((i + 1)):1}
        out="$out$c$next"
        i=$((i + 2))
        continue
      fi
      out="$out$c"
      if [ "$c" = "$quote" ]; then
        quote=""
      fi
      i=$((i + 1))
      continue
    fi
    if [ "$c" = '"' ] || [ "$c" = "'" ]; then
      quote=$c
      out="$out$c"
      i=$((i + 1))
      continue
    fi
    if [ "$c" = "#" ]; then
      break
    fi
    out="$out$c"
    i=$((i + 1))
  done
  printf '%s' "$out"
}

doctor_trim() {
  local value=$1
  value=${value#"${value%%[![:space:]]*}"}
  value=${value%"${value##*[![:space:]]}"}
  printf '%s' "$value"
}

doctor_quoted_value() {
  local value=$1
  value=$(doctor_trim "$value")
  case "$value" in
    \"*\")
      value=${value#\"}
      value=${value%\"}
      ;;
    \'*\')
      value=${value#\'}
      value=${value%\'}
      ;;
  esac
  printf '%s' "$value"
}

doctor_array_closed() {
  local value=$1 i=0 len c quote=""
  len=${#value}
  while [ "$i" -lt "$len" ]; do
    c=${value:$i:1}
    if [ -n "$quote" ]; then
      if [ "$c" = "\\" ] && [ "$quote" = '"' ]; then
        i=$((i + 2))
        continue
      fi
      if [ "$c" = "$quote" ]; then
        quote=""
      fi
    else
      case "$c" in
        '"'|"'") quote=$c ;;
        ']') return 0 ;;
      esac
    fi
    i=$((i + 1))
  done
  return 1
}

doctor_parse_array_items() {
  local raw=$1 item="" i=0 len c quote="" items=""
  len=${#raw}
  while [ "$i" -lt "$len" ]; do
    c=${raw:$i:1}
    if [ -n "$quote" ]; then
      if [ "$c" = "\\" ] && [ "$quote" = '"' ] && [ $((i + 1)) -lt "$len" ]; then
        local next=${raw:$((i + 1)):1}
        item="$item$next"
        i=$((i + 2))
        continue
      fi
      if [ "$c" = "$quote" ]; then
        quote=""
      else
        item="$item$c"
      fi
      i=$((i + 1))
      continue
    fi
    case "$c" in
      '"'|"'")
        quote=$c
        i=$((i + 1))
        ;;
      ',')
        items="$items$(doctor_trim "$item")
"
        item=""
        i=$((i + 1))
        ;;
      *)
        item="$item$c"
        i=$((i + 1))
        ;;
    esac
  done
  items="$items$(doctor_trim "$item")"
  printf '%s' "$items"
}

# Records one key of the auth tables. An inline table recurses with its own path.
doctor_toml_assign() {
  local path=$1 value
  path=${path//[[:space:]\"\']/}
  value=$(doctor_trim "$2")
  case "$value" in
    '{'*)
      doctor_toml_inline_table "$path" "$value"
      return 0
      ;;
  esac
  case "$path" in
    auth.oidc.issuer) DOCTOR_TOML_ISSUER=$(doctor_quoted_value "$value") ;;
    auth.oidc.web_client_id) DOCTOR_TOML_WEB=$(doctor_quoted_value "$value") ;;
    auth.oidc.app_client_id) DOCTOR_TOML_APP=$(doctor_quoted_value "$value") ;;
    auth.oidc.cli_client_id) DOCTOR_TOML_CLI=$(doctor_quoted_value "$value") ;;
    auth.oidc.audiences)
      value=${value#\[}
      value=${value%\]}
      # One item per line, so any other character means a nonempty audience.
      DOCTOR_TOML_AUDIENCES=$(doctor_parse_array_items "$value" | tr -d '\n')
      ;;
    auth.bootstrap.admin_email) DOCTOR_TOML_EMAIL=$(doctor_quoted_value "$value") ;;
    auth.bootstrap.admin_subject) DOCTOR_TOML_SUBJECT=$(doctor_quoted_value "$value") ;;
  esac
}

doctor_toml_inline_table() {
  local path=$1 body=$2 pair="" i=0 len c quote="" depth=0
  body=${body#\{}
  body=${body%\}},
  len=${#body}
  while [ "$i" -lt "$len" ]; do
    c=${body:$i:1}
    i=$((i + 1))
    if [ -n "$quote" ]; then
      if [ "$c" = "\\" ] && [ "$quote" = '"' ]; then
        c=$c${body:$i:1}
        i=$((i + 1))
      elif [ "$c" = "$quote" ]; then
        quote=""
      fi
      pair=$pair$c
      continue
    fi
    case "$c" in
      '"'|"'") quote=$c ;;
      '['|'{') depth=$((depth + 1)) ;;
      ']'|'}') depth=$((depth - 1)) ;;
      ',')
        if [ "$depth" -eq 0 ]; then
          case "$pair" in
            *=*) doctor_toml_assign "$path.${pair%%=*}" "${pair#*=}" ;;
          esac
          pair=""
          continue
        fi
        ;;
    esac
    pair=$pair$c
  done
}

# Reads the auth keys doctor checks into DOCTOR_TOML_*, from the table, dotted and inline forms.
doctor_read_auth_toml() {
  local file=$1 line trimmed section="" key value first=1
  DOCTOR_TOML_ISSUER=""
  DOCTOR_TOML_WEB=""
  DOCTOR_TOML_APP=""
  DOCTOR_TOML_CLI=""
  DOCTOR_TOML_AUDIENCES=""
  DOCTOR_TOML_EMAIL=""
  DOCTOR_TOML_SUBJECT=""
  while IFS= read -r line || [ -n "$line" ]; do
    if [ "$first" = 1 ]; then
      line=${line#$'\xEF\xBB\xBF'}
      first=0
    fi
    trimmed=$(doctor_trim "$(doctor_strip_toml_comment "${line%$'\r'}")")
    case "$trimmed" in
      '['*']'*)
        section=${trimmed#\[}
        section=${section%%\]*}
        continue
        ;;
      *=*)
        ;;
      *)
        continue
        ;;
    esac
    key=${trimmed%%=*}
    value=$(doctor_trim "${trimmed#*=}")
    if [ "${value:0:1}" = "[" ]; then
      while ! doctor_array_closed "$value" && { IFS= read -r line || [ -n "$line" ]; }; do
        value="$value
$(doctor_strip_toml_comment "${line%$'\r'}")"
      done
    fi
    doctor_toml_assign "${section:+$section.}$key" "$value"
  done < "$file"
}

doctor_check_zitadel_bootstrap() {
  local file="$AXON_ROOT/backend/config/local.toml"
  if [ ! -f "$file" ]; then
    doctor_row zitadel-bootstrap FAIL "backend/config/local.toml is missing; fix: cargo xtask zitadel-bootstrap"
    return 0
  fi
  doctor_read_auth_toml "$file"
  local issues=""
  if [ -z "$DOCTOR_TOML_WEB" ] || [ -z "$DOCTOR_TOML_APP" ] || [ -z "$DOCTOR_TOML_CLI" ]; then
    issues="local.toml is missing one or more OIDC client ids; fix: cargo xtask zitadel-bootstrap"
  fi
  if [ -z "$DOCTOR_TOML_AUDIENCES" ]; then
    if [ -n "$issues" ]; then issues="$issues; "; fi
    issues="${issues}local.toml needs a nonempty auth.oidc.audiences list; fix: cargo xtask zitadel-bootstrap"
  fi
  if [ -n "$DOCTOR_TOML_EMAIL" ] && [ -n "$DOCTOR_TOML_SUBJECT" ]; then
    if [ -n "$issues" ]; then issues="$issues; "; fi
    issues="${issues}local.toml sets both admin_email and admin_subject; keep exactly one by editing the file manually"
  elif [ -z "$DOCTOR_TOML_EMAIL" ] && [ -z "$DOCTOR_TOML_SUBJECT" ]; then
    if [ -n "$issues" ]; then issues="$issues; "; fi
    issues="${issues}local.toml needs exactly one nonempty admin_email or admin_subject; fix: cargo xtask zitadel-bootstrap"
  fi
  if [ -n "$issues" ]; then
    doctor_row zitadel-bootstrap FAIL "$issues"
  else
    doctor_row zitadel-bootstrap PASS "local.toml has the client ids, audience and bootstrap rule"
  fi
}

doctor_check_web_packages() {
  local root="$AXON_ROOT/web"
  if [ ! -f "$root/package.json" ]; then
    doctor_row web-packages SKIP "web/package.json is not present before contract 04"
    return 0
  fi
  if [ -s "$root/node_modules/.modules.yaml" ]; then
    doctor_row web-packages PASS "web packages are installed"
    return 0
  fi
  if [ -d "$root/node_modules" ] && [ -n "$(ls -A "$root/node_modules" 2>/dev/null)" ]; then
    doctor_row web-packages PASS "web packages are installed"
    return 0
  fi
  doctor_row web-packages WARN "web packages are not installed; fix: pnpm --dir web install"
}

doctor_main() {
  local command=${1-}
  if [ $# -eq 0 ] || [ -z "$command" ]; then
    doctor_show_help
    return 0
  fi
  case "$command" in
    help|-h|--help)
      doctor_show_help
      return 0
      ;;
    check)
      shift
      ;;
    *)
      doctor_usage_error "unknown command '$command'"
      ;;
  esac
  if [ $# -gt 1 ]; then
    doctor_usage_error "unexpected argument '$2'"
  fi
  if [ $# -eq 1 ]; then
    case "$1" in
      -*)
        doctor_usage_error "unknown option '$1'"
        ;;
    esac
    if ! DOCTOR_ENV=$(axon_parse_env "$1" './doctor.sh'); then
      exit 2
    fi
  else
    DOCTOR_ENV=development
  fi
  if [ "${AXON_DOCTOR_OFFLINE+x}" = x ]; then
    case "${AXON_DOCTOR_OFFLINE}" in
      ''|0)
        DOCTOR_OFFLINE=0
        ;;
      1)
        DOCTOR_OFFLINE=1
        ;;
      *)
        doctor_usage_error "AXON_DOCTOR_OFFLINE must be 0, 1 or empty"
        ;;
    esac
  fi
  doctor_detect_os
  doctor_build_selection "$DOCTOR_ENV"
  if [ "$DOCTOR_ENV" = "development" ]; then
    doctor_selected docker && doctor_check_docker
    doctor_selected cargo && doctor_check_cargo
    doctor_selected sqlx && doctor_check_sqlx
    doctor_selected 7z && doctor_check_7z
    doctor_selected openssl && doctor_check_openssl
    doctor_selected pnpm && doctor_check_pnpm
    doctor_selected flutter && doctor_check_flutter
    doctor_selected vault && doctor_check_vault
    doctor_selected certificate && doctor_check_certificate
    doctor_selected certificate-trusted && doctor_check_certificate_trusted
    doctor_selected hosts && doctor_check_hosts
    doctor_selected postgres && doctor_check_postgres
    doctor_selected migration && doctor_check_migration
    if doctor_selected identity; then
      if [ "$DOCTOR_OFFLINE" -eq 1 ]; then
        doctor_row identity SKIP "offline"
      else
        doctor_fetch_identity
      fi
    fi
    doctor_selected zitadel-bootstrap && doctor_check_zitadel_bootstrap
    doctor_selected web-packages && doctor_check_web_packages
  else
    doctor_selected vault && doctor_check_vault
    doctor_selected deployment && doctor_check_deployment
  fi
  if [ "$DOCTOR_FAILED" -ne 0 ]; then
    exit 1
  fi
  exit 0
}

doctor_main "$@"
