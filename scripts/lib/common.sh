#!/usr/bin/env bash
# Shared helpers for the operator scripts. Sourced by vault.sh and its twins;
# every path is derived from this file's location, never from the environment.

AXON_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
AXON_VAULT_DIR="$AXON_ROOT/!ref/vault"
AXON_VAULT_ARCHIVE="$AXON_ROOT/!ref/vault.7z"
AXON_TMP_DIR="$AXON_ROOT/!tmp"
AXON_DOCKER_DIR="$AXON_ROOT/docker"
AXON_ENVIRONMENTS="development qa production"

axon_err() {
  printf 'error: %s\n' "$1" >&2
}

axon_usage_error() {
  local script=$1
  local message=$2
  axon_err "$message"
  printf "Run '%s help' for usage.\n" "$script" >&2
  return 2
}

axon_parse_env() {
  local value=${1-}
  local script=${2-}
  case "$value" in
    development|qa|production)
      printf '%s\n' "$value"
      return 0
      ;;
  esac
  if [ -z "$script" ]; then
    script="./$(basename "${0:-vault}")"
  fi
  axon_usage_error "$script" "unknown environment '$value'; expected development, qa or production"
  return 2
}

axon_vault_get() {
  local file=$1
  local key=$2
  if [ ! -f "$file" ]; then
    return 1
  fi
  local line bom first=1
  bom=$(printf '\357\273\277')
  while IFS= read -r line || [ -n "$line" ]; do
    if [ "$first" = 1 ]; then
      case "$line" in
        "$bom"*) line=${line#"$bom"} ;;
      esac
      first=0
    fi
    case "$line" in
      *$'\r') line=${line%$'\r'} ;;
    esac
    case "$line" in
      "$key"=*)
        printf '%s\n' "${line#*=}"
        return 0
        ;;
    esac
  done < "$file"
  return 1
}

axon_random_base62() {
  local length=$1
  local alphabet='0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz'
  local out="" bytes b idx count=0
  while [ "$count" -lt "$length" ]; do
    bytes=$(od -An -N64 -tu1 /dev/urandom)
    for b in $bytes; do
      if [ "$b" -lt 248 ]; then
        idx=$((b % 62))
        out="$out${alphabet:$idx:1}"
        count=$((count + 1))
        if [ "$count" -ge "$length" ]; then
          break
        fi
      fi
    done
  done
  printf '%s\n' "$out"
}

axon_random_base64() {
  local bytes=$1
  head -c "$bytes" /dev/urandom | base64 | tr -d '\n'
  printf '\n'
}

axon_sha256() {
  local file=$1
  local sum
  if [ ! -f "$file" ]; then
    axon_err "file not found: $file"
    return 1
  fi
  if command -v sha256sum >/dev/null 2>&1; then
    if ! sum=$(sha256sum < "$file"); then
      return 1
    fi
  elif command -v shasum >/dev/null 2>&1; then
    if ! sum=$(shasum -a 256 < "$file"); then
      return 1
    fi
  else
    axon_err "sha256sum or shasum not found"
    return 1
  fi
  printf '%s\n' "${sum%% *}"
}

axon_find_7z() {
  if [ -n "${AXON_7Z:-}" ]; then
    printf '%s\n' "$AXON_7Z"
    return 0
  fi
  local found
  if found=$(command -v 7z 2>/dev/null) && [ -n "$found" ]; then
    printf '%s\n' "$found"
    return 0
  fi
  if found=$(command -v 7zz 2>/dev/null) && [ -n "$found" ]; then
    printf '%s\n' "$found"
    return 0
  fi
  if [ -n "${PROGRAMFILES:-}" ] && command -v cygpath >/dev/null 2>&1; then
    local candidate
    candidate="$PROGRAMFILES/7-Zip/7z.exe"
    if [ -f "$candidate" ]; then
      cygpath -u "$candidate"
      return 0
    fi
  fi
  axon_err "7-Zip not found: install it (winget install 7zip.7zip, brew install sevenzip, apt install 7zip) or set AXON_7Z"
  return 1
}

axon_cert_dir() {
  if [ -n "${AXON_CERT_DIR:-}" ]; then
    printf '%s\n' "$AXON_CERT_DIR"
    return 0
  fi
  printf '%s\n' "$AXON_DOCKER_DIR/shared/nginx/certs"
}

axon_find_openssl() {
  if [ -n "${AXON_OPENSSL:-}" ]; then
    printf '%s\n' "$AXON_OPENSSL"
    return 0
  fi
  local found candidate
  if found=$(command -v openssl 2>/dev/null) && [ -n "$found" ]; then
    printf '%s\n' "$found"
    return 0
  fi
  if [ -n "${PROGRAMFILES:-}" ] && command -v cygpath >/dev/null 2>&1; then
    for candidate in "$PROGRAMFILES/Git/usr/bin/openssl.exe" "$PROGRAMFILES/Git/mingw64/bin/openssl.exe"; do
      if [ -f "$candidate" ]; then
        cygpath -u "$candidate"
        return 0
      fi
    done
  fi
  axon_err "openssl not found: install OpenSSL (or Git for Windows) or set AXON_OPENSSL"
  return 1
}

axon_read_password() {
  local prompt=$1
  local password=""
  printf '%s: ' "$prompt" >&2
  if [ -t 0 ]; then
    if IFS= read -r -s password; then :; fi
    printf '\n' >&2
  else
    if IFS= read -r password; then :; fi
  fi
  case "$password" in
    *$'\r') password=${password%$'\r'} ;;
  esac
  if [ -z "$password" ]; then
    axon_err "no password given"
    return 1
  fi
  local LC_ALL=C
  case "$password" in
    *[!\ -~]*)
      axon_err "the password must be printable ASCII"
      return 1
      ;;
  esac
  printf '%s\n' "$password"
}

axon_docker() {
  if [ -n "${AXON_DOCKER:-}" ]; then
    printf '%s\n' "$AXON_DOCKER"
    return 0
  fi
  local found
  if found=$(command -v docker 2>/dev/null) && [ -n "$found" ]; then
    printf '%s\n' "$found"
    return 0
  fi
  axon_err "docker not found: install Docker or set AXON_DOCKER"
  return 1
}

axon_compose_files() {
  local env=$1
  local base="$AXON_DOCKER_DIR/docker-compose.yml"
  local overlay="$AXON_DOCKER_DIR/docker-compose.$env.yml"
  if [ ! -f "$base" ]; then
    axon_err "compose file not found: docker/docker-compose.yml"
    return 1
  fi
  if [ ! -f "$overlay" ]; then
    axon_err "compose file not found: docker/docker-compose.$env.yml"
    return 1
  fi
  printf '%s\n' '-f' 'docker/docker-compose.yml' '-f' "docker/docker-compose.$env.yml"
}

axon_compose() {
  local env=$1
  shift
  local docker
  if ! axon_compose_files "$env" >/dev/null; then
    return 1
  fi
  if ! docker=$(axon_docker); then
    return 1
  fi
  # -p, because an exported COMPOSE_PROJECT_NAME outranks the file's `name:` and `down` would
  # then act on that project.
  ( cd "$AXON_ROOT" && AXON_ENV="$env" "$docker" compose -p axon -f docker/docker-compose.yml -f "docker/docker-compose.$env.yml" ${@+"$@"} )
}

axon_docker_exec() {
  local docker
  if ! docker=$(axon_docker); then
    return 1
  fi
  MSYS_NO_PATHCONV=1 "$docker" exec ${@+"$@"}
}

axon_confirm() {
  local prompt=$1
  local expected=$2
  local answer=""
  printf '%s: ' "$prompt" >&2
  if IFS= read -r answer; then :; fi
  case "$answer" in
    *$'\r') answer=${answer%$'\r'} ;;
  esac
  if [ "$answer" = "$expected" ]; then
    return 0
  fi
  axon_err "confirmation did not match; aborted"
  return 1
}

axon_check_postgres_env() {
  local expected=$1
  local required=${2-}
  local docker actual rc=0
  if ! docker=$(axon_docker); then
    return 1
  fi
  if [ "$required" = required ]; then
    actual=$("$docker" inspect --type container --format '{{.State.Running}}|{{index .Config.Labels "axon.env"}}' axon-postgres </dev/null 2>/dev/null) || rc=$?
    if [ "$rc" -ne 0 ]; then
      axon_err "axon-postgres container not found; start the $expected stack with ./compose.sh up $expected"
      return 1
    fi
    actual=$(printf '%s' "$actual" | tr -d '\r\n')
    local running=${actual%%|*}
    local label=${actual#*|}
    if [ "$running" != "true" ]; then
      axon_err "axon-postgres is not running; start the $expected stack with ./compose.sh up $expected"
      return 1
    fi
    if [ -z "$label" ] || [ "$label" = "<no value>" ]; then
      axon_err "axon-postgres has no axon.env label; recreate the $expected stack with ./compose.sh up $expected"
      return 1
    fi
    if [ "$label" != "$expected" ]; then
      axon_err "axon-postgres belongs to '$label', not '$expected'; stop that stack first"
      return 1
    fi
    return 0
  fi
  actual=$("$docker" inspect --type container --format '{{index .Config.Labels "axon.env"}}' axon-postgres </dev/null 2>/dev/null) || rc=$?
  if [ "$rc" -ne 0 ]; then
    return 0
  fi
  actual=$(printf '%s' "$actual" | tr -d '\r\n')
  if [ -z "$actual" ] || [ "$actual" = "<no value>" ] || [ "$actual" = "$expected" ]; then
    return 0
  fi
  axon_err "axon-postgres belongs to '$actual', not '$expected'; stop that stack first"
  return 1
}

axon_pg_local() {
  local db=$1
  local tool=$2
  shift 2
  local docker script
  if ! docker=$(axon_docker); then
    return 1
  fi
  script='db="$1"; tool="$2"; shift 2; if [ "$tool" = psql ]; then exec psql -X -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$db" "$@"; fi; export PGUSER="$POSTGRES_USER" PGDATABASE="$db"; exec "$tool" "$@"'
  if [ -t 0 ] && [ -t 1 ]; then
    MSYS_NO_PATHCONV=1 "$docker" exec -i -t axon-postgres sh -c "$script" sh "$db" "$tool" ${@+"$@"}
  else
    MSYS_NO_PATHCONV=1 "$docker" exec -i axon-postgres sh -c "$script" sh "$db" "$tool" ${@+"$@"}
  fi
}


axon_pg_local_stream() {
  local db=$1
  local tool=$2
  local input=$3
  local output=$4
  shift 4
  local docker script rc=0
  if ! docker=$(axon_docker); then
    return 1
  fi
  script='db="$1"; tool="$2"; shift 2; if [ "$tool" = psql ]; then exec psql -X -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$db" "$@"; fi; export PGUSER="$POSTGRES_USER" PGDATABASE="$db"; exec "$tool" "$@"'
  (
    if [ -n "$input" ]; then
      exec < "$input"
    else
      exec < /dev/null
    fi
    if [ -n "$output" ]; then
      exec > "$output"
    fi
    MSYS_NO_PATHCONV=1 "$docker" exec -i axon-postgres sh -c "$script" sh "$db" "$tool" ${@+"$@"}
  ) || rc=$?
  return "$rc"
}

axon_dev_host_loopback() {
  local host=$1 lower
  lower=$(printf '%s' "$host" | LC_ALL=C tr '[:upper:]' '[:lower:]')
  case "$lower" in
    localhost|::1|0:0:0:0:0:0:0:1|\[::1\]|\[0:0:0:0:0:0:0:1\])
      return 0
      ;;
  esac
  case "$lower" in
    127.[0-9]*.[0-9]*.[0-9]*)
      local rest=$lower octet count=0
      while :; do
        case "$rest" in
          *.*)
            octet=${rest%%.*}
            rest=${rest#*.}
            ;;
          *)
            octet=$rest
            rest=""
            ;;
        esac
        case "$octet" in
          ''|*[!0-9]*)
            return 1
            ;;
        esac
        if [ "${#octet}" -gt 3 ] || [ "$((10#$octet))" -gt 255 ]; then
          return 1
        fi
        count=$((count + 1))
        if [ "$count" -eq 1 ] && [ "$((10#$octet))" -ne 127 ]; then
          return 1
        fi
        if [ -z "$rest" ]; then
          break
        fi
        if [ "$count" -ge 4 ]; then
          return 1
        fi
      done
      if [ "$count" -eq 4 ]; then
        return 0
      fi
      return 1
      ;;
  esac
  return 1
}

axon_read_dev_db() {
  local file="$AXON_ROOT/backend/config/development.toml"
  if [ ! -f "$file" ]; then
    axon_err "development config not found: backend/config/development.toml"
    return 1
  fi
  local line trimmed first=1 in_db=0 seen_db=0 url_seen=0 url=""
  local LC_ALL=C
  while IFS= read -r line || [ -n "$line" ]; do
    line=${line%$'\r'}
    if [ "$first" = 1 ]; then
      line=${line#$'\xEF\xBB\xBF'}
      first=0
    fi
    trimmed=$line
    trimmed=${trimmed#"${trimmed%%[![:space:]]*}"}
    case "$trimmed" in
      ''|'#'*)
        continue
        ;;
    esac
    case "$trimmed" in
      '['*']'*)
        local header=${trimmed#\[}
        header=${header%%\]*}
        header=${header%%[[:space:]]*}
        if [ "$header" = "database" ]; then
          if [ "$seen_db" = 1 ]; then
            axon_err "ambiguous [database] section in backend/config/development.toml"
            return 1
          fi
          seen_db=1
          in_db=1
        else
          in_db=0
        fi
        continue
        ;;
    esac
    if [ "$in_db" = 1 ]; then
      case "$trimmed" in
        url=*|url[[:space:]]*=*)
          if [ "$url_seen" = 1 ]; then
            axon_err "ambiguous [database].url in backend/config/development.toml"
            return 1
          fi
          local value=${trimmed#*=}
          value=${value#"${value%%[![:space:]]*}"}
          local rest trailing
          case "$value" in
            \"*)
              rest=${value#\"}
              case "$rest" in
                *\"*)
                  url=${rest%%\"*}
                  trailing=${rest#*\"}
                  ;;
                *)
                  axon_err "malformed [database].url in backend/config/development.toml"
                  return 1
                  ;;
              esac
              ;;
            \'*)
              rest=${value#\'}
              case "$rest" in
                *\'*)
                  url=${rest%%\'*}
                  trailing=${rest#*\'}
                  ;;
                *)
                  axon_err "malformed [database].url in backend/config/development.toml"
                  return 1
                  ;;
              esac
              ;;
            *)
              axon_err "malformed [database].url in backend/config/development.toml"
              return 1
              ;;
          esac
          case "$url" in
            *\\*)
              axon_err "malformed [database].url in backend/config/development.toml"
              return 1
              ;;
          esac
          trailing=${trailing#"${trailing%%[![:space:]]*}"}
          case "$trailing" in
            ''|'#'*)
              ;;
            *)
              axon_err "malformed [database].url in backend/config/development.toml"
              return 1
              ;;
          esac
          url_seen=1
          ;;
      esac
    fi
  done < "$file"
  if [ "$seen_db" != 1 ] || [ "$url_seen" != 1 ] || [ -z "$url" ]; then
    axon_err "missing [database].url in backend/config/development.toml"
    return 1
  fi
  local scheme rest authority path hostport host="" port="" after
  case "$url" in
    postgres://*)
      scheme=postgres
      rest=${url#postgres://}
      ;;
    postgresql://*)
      scheme=postgresql
      rest=${url#postgresql://}
      ;;
    *)
      axon_err "development database URL must use postgres:// or postgresql://"
      return 1
      ;;
  esac
  case "$url" in
    *'?'*|*'#'*)
      axon_err "development database URL is malformed"
      return 1
      ;;
  esac
  case "$rest" in
    */*)
      ;;
    *)
      axon_err "development database URL is malformed"
      return 1
      ;;
  esac
  authority=${rest%%/*}
  path=${rest#*/}
  case "$path" in
    */*|'')
      axon_err "development database URL is malformed"
      return 1
      ;;
  esac
  case "$authority" in
    *@*)
      axon_err "development database URL must not include credentials"
      return 1
      ;;
  esac
  hostport=$authority
  case "$hostport" in
    '['*)
      case "$hostport" in
        *\]*)
          host=${hostport#\[}
          host=${host%%\]*}
          after=${hostport#*\]}
          case "$after" in
            '')
              port=""
              ;;
            :*)
              port=${after#:}
              ;;
            *)
              axon_err "development database URL is malformed"
              return 1
              ;;
          esac
          host="[$host]"
          ;;
        *)
          axon_err "development database URL is malformed"
          return 1
          ;;
      esac
      ;;
    *)
      case "$hostport" in
        *:*:*)
          axon_err "development database URL is malformed"
          return 1
          ;;
        *:*)
          host=${hostport%%:*}
          port=${hostport#*:}
          ;;
        *)
          host=$hostport
          ;;
      esac
      ;;
  esac
  if [ -z "$host" ] || [ "$host" = "[]" ]; then
    axon_err "development database URL has no host"
    return 1
  fi
  case "$hostport" in
    *:)
      axon_err "development database URL has an invalid port"
      return 1
      ;;
  esac
  if [ -n "$port" ]; then
    case "$port" in
      *[!0-9]*)
        axon_err "development database URL has an invalid port"
        return 1
        ;;
    esac
    if [ "${#port}" -gt 5 ] || [ "$((10#$port))" -lt 1 ] || [ "$((10#$port))" -gt 65535 ]; then
      axon_err "development database URL has an invalid port"
      return 1
    fi
    port=$((10#$port))
  else
    port=5432
  fi
  if ! axon_dev_host_loopback "$host"; then
    axon_err "development database URL must use a loopback host"
    return 1
  fi
  local database=$path
  case "$database" in
    ''|-*|*[!A-Za-z0-9_-]*)
      axon_err "development database URL has an invalid database name"
      return 1
      ;;
  esac
  if [ "${#database}" -gt 63 ]; then
    axon_err "development database URL has an invalid database name"
    return 1
  fi
  local lower_db
  lower_db=$(printf '%s' "$database" | LC_ALL=C tr '[:upper:]' '[:lower:]')
  case "$lower_db" in
    postgres|zitadel|template*)
      axon_err "development database URL names a reserved database"
      return 1
      ;;
  esac
  AXON_DEV_DB_SCHEME=$scheme
  AXON_DEV_DB_HOST=$host
  AXON_DEV_DB_PORT=$port
  AXON_DEV_DB_DATABASE=$database
  AXON_DEV_DB_URL=$url
  return 0
}

axon_dev_db_url() {
  if ! axon_read_dev_db; then
    return 1
  fi
  printf '%s\n' "$AXON_DEV_DB_URL"
}

axon_check_dev_port() {
  local port=$1 docker out rc=0 line trimmed published host
  case "$port" in
    ''|*[!0-9]*)
      return 1
      ;;
  esac
  if ! docker=$(axon_docker); then
    return 1
  fi
  out=$("$docker" port axon-postgres 5432/tcp </dev/null 2>/dev/null) || rc=$?
  if [ "$rc" -ne 0 ]; then
    return 1
  fi
  out=$(printf '%s' "$out" | tr -d '\r')
  while IFS= read -r line; do
    trimmed=${line#"${line%%[![:space:]]*}"}
    trimmed=${trimmed%"${trimmed##*[![:space:]]}"}
    if [ -z "$trimmed" ]; then
      continue
    fi
    case "$trimmed" in
      *:*)
        ;;
      *)
        continue
        ;;
    esac
    published=${trimmed##*:}
    if [ "$published" != "$port" ]; then
      continue
    fi
    host=${trimmed%:*}
    if axon_dev_host_loopback "$host"; then
      return 0
    fi
  done <<EOF
$out
EOF
  return 1
}
