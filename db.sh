#!/usr/bin/env bash
set -euo pipefail

DB_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
. "$DB_ROOT/scripts/lib/common.sh"

DB_ADMIN_USER=""
DB_ADMIN_PASSWORD=""
DB_ADMIN_HOST=""
DB_ADMIN_PORT=""
DB_ADMIN_DATABASE=""
DB_ADMIN_SSLMODE=""

db_show_help() {
  cat <<'EOF'
db: manage the axon database.

USAGE
  ./db.sh <command> [env] [options]

COMMANDS
  psql <env>              Open psql against the database (local container or ADMIN_DATABASE_URL).
  backup <env>            Write a custom-format dump to !ref/backups/axon-<env>-<UTC>.dump.
  restore <env> <file>    Restore a dump in one transaction; app services must be stopped.
  drop <env> [--no-stop] [--force]
                          Empty schemas in place; development restarts its app services.
  prepare                 Refresh backend/.sqlx from a scratch database.
  test [arguments...]     Run cargo test in backend/ against the development database.
  help                    Show this help.

OPTIONS
  env                     development, qa or production.
  --force                 drop: skip the typed confirmation in development and qa; refused in production.
  --no-stop               drop: qa and production require this assertion; unsupported in development.

EXAMPLES
  ./db.sh psql development
  ./db.sh backup development
  ./db.sh restore development ./axon-development-20260101T000000Z.dump
  ./db.sh drop development
  ./db.sh prepare
  ./db.sh test -p axon-data

EXIT CODES
  0  success
  1  refused guard, unconfirmed prompt or failure
  2  usage error

MORE
  docs/scripts.md
EOF
}

db_usage_error() {
  local message=$1
  axon_usage_error './db.sh' "$message" || true
  exit 2
}

db_ipv4_class() {
  local h=$1
  local rest=$h octet val count=0 first=0 allzero=1
  case "$h" in
    ''|.*|*.|*..*|*[!0-9.]*)
      printf 'invalid\n'
      return 0
      ;;
  esac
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
        printf 'invalid\n'
        return 0
        ;;
    esac
    if [ "${#octet}" -gt 3 ]; then
      printf 'invalid\n'
      return 0
    fi
    val=$((10#$octet))
    if [ "$val" -gt 255 ]; then
      printf 'invalid\n'
      return 0
    fi
    count=$((count + 1))
    if [ "$count" -eq 1 ]; then
      first=$val
    fi
    if [ "$val" -ne 0 ]; then
      allzero=0
    fi
    if [ -z "$rest" ]; then
      break
    fi
    if [ "$count" -ge 4 ]; then
      printf 'invalid\n'
      return 0
    fi
  done
  if [ "$count" -ne 4 ]; then
    printf 'invalid\n'
    return 0
  fi
  if [ "$first" -eq 127 ]; then
    printf 'loopback\n'
  elif [ "$allzero" -eq 1 ]; then
    printf 'unspecified\n'
  else
    printf 'other\n'
  fi
}

db_ipv6_class() {
  local h=$1
  h=$(printf '%s' "$h" | tr 'A-F' 'a-f')
  case "$h" in
    *.*)
      case "$h" in
        ::ffff:*)
          local mapped=${h#::ffff:}
          local cls
          cls=$(db_ipv4_class "$mapped")
          printf '%s\n' "$cls"
          return 0
          ;;
        *)
          printf 'invalid\n'
          return 0
          ;;
      esac
      ;;
  esac
  local left="" right="" has_dd=0
  case "$h" in
    *::*::*)
      printf 'invalid\n'
      return 0
      ;;
    *::*)
      left=${h%%::*}
      right=${h#*::}
      has_dd=1
      ;;
    *)
      left=$h
      ;;
  esac
  local lvals="" rvals="" g val lc=0 rc=0
  local old_ifs=$IFS
  IFS=':'
  for g in $left; do
    case "$g" in
      ''|*[!0-9a-f]*)
        IFS=$old_ifs
        printf 'invalid\n'
        return 0
        ;;
    esac
    if [ "${#g}" -gt 4 ]; then
      IFS=$old_ifs
      printf 'invalid\n'
      return 0
    fi
    val=$((16#$g))
    lvals="$lvals $val"
    lc=$((lc + 1))
  done
  for g in $right; do
    case "$g" in
      ''|*[!0-9a-f]*)
        IFS=$old_ifs
        printf 'invalid\n'
        return 0
        ;;
    esac
    if [ "${#g}" -gt 4 ]; then
      IFS=$old_ifs
      printf 'invalid\n'
      return 0
    fi
    val=$((16#$g))
    rvals="$rvals $val"
    rc=$((rc + 1))
  done
  IFS=$old_ifs
  local total=$((lc + rc)) zeros=0
  if [ "$has_dd" = 1 ]; then
    if [ "$total" -ge 8 ]; then
      printf 'invalid\n'
      return 0
    fi
    zeros=$((8 - total))
  else
    if [ "$total" -ne 8 ]; then
      printf 'invalid\n'
      return 0
    fi
  fi
  local allv="" z=0 idx=0 count=0 nonzero=""
  for val in $lvals; do
    allv="$allv $val"
  done
  while [ "$z" -lt "$zeros" ]; do
    allv="$allv 0"
    z=$((z + 1))
  done
  for val in $rvals; do
    allv="$allv $val"
  done
  for val in $allv; do
    idx=$((idx + 1))
    if [ "$val" -ne 0 ]; then
      nonzero="$nonzero $idx:$val"
    fi
    count=$((count + 1))
  done
  if [ "$count" -ne 8 ]; then
    printf 'invalid\n'
  elif [ -z "$nonzero" ]; then
    printf 'unspecified\n'
  elif [ "$nonzero" = " 8:1" ]; then
    printf 'loopback\n'
  else
    printf 'other\n'
  fi
}

db_host_class() {
  local host=$1 lower cls=""
  lower=$(printf '%s' "$host" | LC_ALL=C tr '[:upper:]' '[:lower:]')
  case "$lower" in
    localhost|localhost.)
      printf 'loopback\n'
      return 0
      ;;
  esac
  case "$host" in
    *:*)
      cls=$(db_ipv6_class "$host")
      ;;
    *)
      cls=$(db_ipv4_class "$host")
      if [ "$cls" = invalid ]; then
        cls=other
      fi
      ;;
  esac
  printf '%s\n' "$cls"
}

db_url_decode() {
  local raw=$1 out="" i=0 len=${#1} c hex
  local LC_ALL=C
  while [ "$i" -lt "$len" ]; do
    c=${raw:$i:1}
    if [ "$c" = '%' ]; then
      hex=${raw:$((i + 1)):2}
      printf -v c "\\x$hex"
      i=$((i + 3))
    else
      i=$((i + 1))
    fi
    out="$out$c"
  done
  DB_DECODED=$out
}

db_admin_load() {
  local url=${ADMIN_DATABASE_URL-}
  local i=0 len c hex
  local LC_ALL=C
  if [ -z "$url" ]; then
    axon_err "ADMIN_DATABASE_URL is empty"
    return 1
  fi
  case "$url" in
    *[[:cntrl:]]*|*' '*)
      axon_err "ADMIN_DATABASE_URL contains whitespace or control characters"
      return 1
      ;;
  esac
  len=${#url}
  while [ "$i" -lt "$len" ]; do
    c=${url:$i:1}
    if [ "$c" = '%' ]; then
      hex=${url:$((i + 1)):2}
      case "$hex" in
        [0-9A-Fa-f][0-9A-Fa-f]) ;;
        *)
          axon_err "ADMIN_DATABASE_URL has a malformed percent escape"
          return 1
          ;;
      esac
      case "$hex" in
        0[0-9A-Fa-f]|1[0-9A-Fa-f]|7[Ff])
          axon_err "ADMIN_DATABASE_URL contains percent-encoded control bytes"
          return 1
          ;;
      esac
      i=$((i + 3))
    else
      i=$((i + 1))
    fi
  done

  local rest
  case "$url" in
    postgres://*)
      rest=${url#postgres://}
      ;;
    postgresql://*)
      rest=${url#postgresql://}
      ;;
    *)
      axon_err "ADMIN_DATABASE_URL must be a postgres:// or postgresql:// URL"
      return 1
      ;;
  esac
  case "$rest" in
    *'#'*)
      axon_err "ADMIN_DATABASE_URL is malformed"
      return 1
      ;;
  esac
  local base=$rest query="" has_query=0
  case "$rest" in
    *\?*\?*)
      axon_err "ADMIN_DATABASE_URL is malformed"
      return 1
      ;;
    *\?*)
      base=${rest%%\?*}
      query=${rest#*\?}
      has_query=1
      ;;
  esac
  local sslmode=""
  if [ "$has_query" = 1 ]; then
    case "$query" in
      ''|*'&'*)
        axon_err "unsupported ADMIN_DATABASE_URL parameter"
        return 1
        ;;
      *'='*)
        ;;
      *)
        axon_err "ADMIN_DATABASE_URL has an unsupported query"
        return 1
        ;;
    esac
    local qname=${query%%=*} qvalue=${query#*=}
    if [ "$qname" != "sslmode" ]; then
      axon_err "unsupported ADMIN_DATABASE_URL parameter"
      return 1
    fi
    case "$qvalue" in
      disable|allow|prefer|require|verify-ca|verify-full)
        sslmode=$qvalue
        ;;
      *)
        axon_err "unsupported ADMIN_DATABASE_URL sslmode"
        return 1
        ;;
    esac
  fi
  case "$base" in
    */*)
      ;;
    *)
      axon_err "ADMIN_DATABASE_URL is malformed"
      return 1
      ;;
  esac
  local authority=${base%%/*} path=${base#*/}
  case "$path" in
    */*)
      axon_err "ADMIN_DATABASE_URL must have one database path segment"
      return 1
      ;;
    '')
      axon_err "ADMIN_DATABASE_URL has no database name"
      return 1
      ;;
  esac
  if [ -z "$authority" ]; then
    axon_err "ADMIN_DATABASE_URL is malformed"
    return 1
  fi
  case "$authority" in
    *@*@*)
      axon_err "ADMIN_DATABASE_URL has an ambiguous authority"
      return 1
      ;;
    *@*)
      ;;
    *)
      axon_err "ADMIN_DATABASE_URL is missing user credentials"
      return 1
      ;;
  esac
  local userinfo=${authority%@*} hostport=${authority##*@}
  case "$userinfo" in
    *:*)
      ;;
    *)
      axon_err "ADMIN_DATABASE_URL has no password"
      return 1
      ;;
  esac
  local user_raw=${userinfo%%:*} pass_raw=${userinfo#*:}
  if [ -z "$user_raw" ]; then
    axon_err "ADMIN_DATABASE_URL has an empty username"
    return 1
  fi
  if [ -z "$pass_raw" ]; then
    axon_err "ADMIN_DATABASE_URL has an empty password"
    return 1
  fi
  local host="" port=""
  case "$hostport" in
    '['*)
      case "$hostport" in
        *\]*)
          host=${hostport#\[}
          host=${host%%\]*}
          local after=${hostport#*\]}
          case "$after" in
            '')
              port=""
              ;;
            :*)
              port=${after#:}
              ;;
            *)
              axon_err "ADMIN_DATABASE_URL is malformed"
              return 1
              ;;
          esac
          ;;
        *)
          axon_err "ADMIN_DATABASE_URL is malformed"
          return 1
          ;;
      esac
      ;;
    *)
      case "$hostport" in
        *:*:*)
          axon_err "ADMIN_DATABASE_URL is malformed"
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
  if [ -z "$host" ]; then
    axon_err "ADMIN_DATABASE_URL has no host"
    return 1
  fi
  case "$hostport" in
    *:)
      axon_err "ADMIN_DATABASE_URL has an invalid port"
      return 1
      ;;
  esac
  case "$host" in
    *[!A-Za-z0-9._:-]*)
      axon_err "ADMIN_DATABASE_URL has an invalid host"
      return 1
      ;;
  esac
  if [ -n "$port" ]; then
    case "$port" in
      *[!0-9]*)
        axon_err "ADMIN_DATABASE_URL has an invalid port"
        return 1
        ;;
    esac
    if [ "${#port}" -gt 5 ] || [ "$((10#$port))" -lt 1 ] || [ "$((10#$port))" -gt 65535 ]; then
      axon_err "ADMIN_DATABASE_URL has an invalid port"
      return 1
    fi
  fi
  local cls
  cls=$(db_host_class "$host")
  case "$cls" in
    loopback|unspecified)
      axon_err "refusing loopback or unspecified host: inside the container it names the container, not your machine; use host.docker.internal (Docker Desktop) or an address the container can reach"
      return 1
      ;;
    invalid)
      axon_err "ADMIN_DATABASE_URL has an invalid host"
      return 1
      ;;
  esac
  db_url_decode "$user_raw"
  local user=$DB_DECODED
  db_url_decode "$pass_raw"
  local password=$DB_DECODED
  db_url_decode "$path"
  local database=$DB_DECODED
  case "$user" in
    *[[:cntrl:]]*)
      axon_err "ADMIN_DATABASE_URL contains control characters"
      return 1
      ;;
  esac
  case "$password" in
    *[[:cntrl:]]*)
      axon_err "ADMIN_DATABASE_URL contains control characters"
      return 1
      ;;
  esac
  case "$database" in
    *[[:cntrl:]]*)
      axon_err "ADMIN_DATABASE_URL contains control characters"
      return 1
      ;;
  esac
  case "$database" in
    ''|-*|*[!A-Za-z0-9_-]*)
      axon_err "ADMIN_DATABASE_URL has an invalid database name"
      return 1
      ;;
  esac
  if [ "${#database}" -gt 63 ]; then
    axon_err "ADMIN_DATABASE_URL has an invalid database name"
    return 1
  fi
  local lower_db
  lower_db=$(printf '%s' "$database" | LC_ALL=C tr '[:upper:]' '[:lower:]')
  case "$lower_db" in
    postgres|zitadel|template*)
      axon_err "ADMIN_DATABASE_URL names a reserved database"
      return 1
      ;;
  esac
  DB_ADMIN_USER=$user
  DB_ADMIN_PASSWORD=$password
  DB_ADMIN_HOST=$host
  DB_ADMIN_PORT=$port
  DB_ADMIN_DATABASE=$database
  DB_ADMIN_SSLMODE=$sslmode
  return 0
}

db_admin_psql() {
  local docker
  if ! docker=$(axon_docker); then
    return 1
  fi
  local tty=0
  if [ -t 0 ] && [ -t 1 ]; then
    tty=1
  fi
  local args=()
  local n=0
  args[$n]=run
  n=$((n + 1))
  args[$n]=--rm
  n=$((n + 1))
  args[$n]=-i
  n=$((n + 1))
  if [ "$tty" = 1 ]; then
    args[$n]=-t
    n=$((n + 1))
  fi
  args[$n]=--env
  n=$((n + 1))
  args[$n]=PGPASSWORD
  n=$((n + 1))
  if [ -n "$DB_ADMIN_SSLMODE" ]; then
    args[$n]=--env
    n=$((n + 1))
    args[$n]=PGSSLMODE
    n=$((n + 1))
  fi
  args[$n]=postgres:18
  n=$((n + 1))
  args[$n]=psql
  n=$((n + 1))
  args[$n]=-X
  n=$((n + 1))
  args[$n]=-v
  n=$((n + 1))
  args[$n]=ON_ERROR_STOP=1
  n=$((n + 1))
  args[$n]="--host=$DB_ADMIN_HOST"
  n=$((n + 1))
  if [ -n "$DB_ADMIN_PORT" ]; then
    args[$n]="--port=$DB_ADMIN_PORT"
    n=$((n + 1))
  fi
  args[$n]="--username=$DB_ADMIN_USER"
  n=$((n + 1))
  args[$n]="--dbname=$DB_ADMIN_DATABASE"
  n=$((n + 1))
  local rc=0
  (
    export PGPASSWORD="$DB_ADMIN_PASSWORD"
    if [ -n "$DB_ADMIN_SSLMODE" ]; then
      export PGSSLMODE="$DB_ADMIN_SSLMODE"
    else
      unset PGSSLMODE
    fi
    MSYS_NO_PATHCONV=1 "$docker" "${args[@]}"
  ) || rc=$?
  return "$rc"
}

db_psql_command() {
  if [ $# -eq 0 ]; then
    db_usage_error "psql requires an environment: development, qa or production"
  fi
  local env_arg=$1
  shift
  if [ $# -gt 0 ]; then
    case "$1" in
      -*)
        db_usage_error "unknown option '$1' for psql"
        ;;
      *)
        db_usage_error "unexpected argument '$1'"
        ;;
    esac
  fi
  local env
  if ! env=$(axon_parse_env "$env_arg" './db.sh'); then
    exit 2
  fi
  local rc=0
  if [ "${ADMIN_DATABASE_URL+x}" = x ]; then
    if ! db_admin_load; then
      exit 1
    fi
    db_admin_psql || rc=$?
  else
    if ! axon_check_postgres_env "$env" required; then
      exit 1
    fi
    axon_pg_local axon psql || rc=$?
  fi
  if [ "$rc" -ne 0 ]; then
    exit 1
  fi
  exit 0
}


db_on_windows() {
  case "$(uname -s 2>/dev/null || printf '')" in
    MINGW*|MSYS*|CYGWIN*)
      return 0
      ;;
    *)
      return 1
      ;;
  esac
}

db_restrict_file() {
  local file=$1
  if db_on_windows; then
    local who=/c/Windows/System32/whoami.exe out sid native
    if [ ! -x "$who" ]; then
      who=$(command -v whoami 2>/dev/null || true)
    fi
    if [ -z "$who" ]; then
      axon_err "whoami not found: cannot restrict backup permissions"
      return 1
    fi
    if ! out=$(MSYS_NO_PATHCONV=1 "$who" /user /fo csv /nh 2>/dev/null); then
      axon_err "could not determine the current user SID"
      return 1
    fi
    out=$(printf '%s' "$out" | tr -d '\r')
    sid=${out##*,}
    sid=$(printf '%s' "$sid" | tr -d '"\n ')
    case "$sid" in
      S-*)
        ;;
      *)
        axon_err "could not determine the current user SID"
        return 1
        ;;
    esac
    if ! command -v icacls >/dev/null 2>&1; then
      axon_err "icacls not found: cannot restrict backup permissions"
      return 1
    fi
    native=$(cygpath -w "$file" 2>/dev/null || printf '%s' "$file")
    if ! MSYS_NO_PATHCONV=1 icacls "$native" /inheritance:r /grant:r "*${sid}:(F)" >/dev/null 2>&1; then
      axon_err "failed to restrict backup permissions"
      return 1
    fi
    return 0
  fi
  if ! chmod 600 "$file"; then
    axon_err "failed to restrict backup permissions"
    return 1
  fi
  return 0
}

DB_TMP_FILE=""
db_backup_cleanup() {
  if [ -n "${DB_TMP_FILE:-}" ]; then
    rm -f "$DB_TMP_FILE"
    DB_TMP_FILE=""
  fi
}

db_backup_interrupt() {
  db_backup_cleanup
  exit 1
}

db_running_apps() {
  local env=$1 docker out rc=0 svc line found allowed
  if ! docker=$(axon_docker); then
    return 2
  fi
  out=$("$docker" ps --filter 'label=com.docker.compose.project=axon' --format '{{.Label "com.docker.compose.service"}}' </dev/null 2>/dev/null) || rc=$?
  if [ "$rc" -ne 0 ]; then
    return 2
  fi
  out=$(printf '%s' "$out" | tr -d '\r')
  case "$env" in
    development)
      allowed="axon-server axon-web axon-nginx-app"
      ;;
    qa|production)
      allowed="axon-api axon-worker axon-web"
      ;;
    *)
      return 2
      ;;
  esac
  for svc in $allowed; do
    found=0
    while IFS= read -r line; do
      if [ "$line" = "$svc" ]; then
        found=1
        break
      fi
    done <<EOF
$out
EOF
    if [ "$found" -eq 1 ]; then
      printf '%s\n' "$svc"
    fi
  done
  return 0
}

db_admin_stream() {
  local tool=$1 input=$2 output=$3
  shift 3
  local docker args=() n=0 a rc=0
  if ! docker=$(axon_docker); then
    return 1
  fi
  args[$n]=run
  n=$((n + 1))
  args[$n]=--rm
  n=$((n + 1))
  args[$n]=-i
  n=$((n + 1))
  args[$n]=--env
  n=$((n + 1))
  args[$n]=PGPASSWORD
  n=$((n + 1))
  if [ -n "$DB_ADMIN_SSLMODE" ]; then
    args[$n]=--env
    n=$((n + 1))
    args[$n]=PGSSLMODE
    n=$((n + 1))
  fi
  args[$n]=postgres:18
  n=$((n + 1))
  args[$n]=$tool
  n=$((n + 1))
  for a in "$@"; do
    args[$n]=$a
    n=$((n + 1))
  done
  args[$n]="--host=$DB_ADMIN_HOST"
  n=$((n + 1))
  if [ -n "$DB_ADMIN_PORT" ]; then
    args[$n]="--port=$DB_ADMIN_PORT"
    n=$((n + 1))
  fi
  args[$n]="--username=$DB_ADMIN_USER"
  n=$((n + 1))
  args[$n]="--dbname=$DB_ADMIN_DATABASE"
  n=$((n + 1))
  (
    export PGPASSWORD="$DB_ADMIN_PASSWORD"
    if [ -n "$DB_ADMIN_SSLMODE" ]; then
      export PGSSLMODE="$DB_ADMIN_SSLMODE"
    else
      unset PGSSLMODE
    fi
    if [ -n "$input" ]; then
      exec < "$input"
    else
      exec < /dev/null
    fi
    if [ -n "$output" ]; then
      exec > "$output"
    fi
    MSYS_NO_PATHCONV=1 "$docker" "${args[@]}"
  ) || rc=$?
  return "$rc"
}

db_backup_command() {
  if [ $# -eq 0 ]; then
    db_usage_error "backup requires an environment: development, qa or production"
  fi
  local env_arg=$1
  shift
  if [ $# -gt 0 ]; then
    case "$1" in
      -*)
        db_usage_error "unknown option '$1' for backup"
        ;;
      *)
        db_usage_error "unexpected argument '$1'"
        ;;
    esac
  fi
  local env
  if ! env=$(axon_parse_env "$env_arg" './db.sh'); then
    exit 2
  fi
  if [ "${ADMIN_DATABASE_URL+x}" = x ]; then
    if ! db_admin_load; then
      exit 1
    fi
  else
    if ! axon_check_postgres_env "$env" required; then
      exit 1
    fi
  fi
  umask 077
  local backup_dir="$AXON_ROOT/!ref/backups"
  if ! mkdir -p "$backup_dir"; then
    axon_err "cannot create backup directory: $backup_dir"
    exit 1
  fi
  local tmp
  if ! tmp=$(mktemp "$backup_dir/.axon-${env}.XXXXXX"); then
    axon_err "cannot create a temporary dump file"
    exit 1
  fi
  DB_TMP_FILE=$tmp
  trap db_backup_cleanup EXIT
  trap db_backup_interrupt INT TERM HUP
  if ! db_restrict_file "$tmp"; then
    db_backup_cleanup
    exit 1
  fi
  local rc=0
  if [ "${ADMIN_DATABASE_URL+x}" = x ]; then
    db_admin_stream pg_dump "" "$tmp" --format=custom || rc=$?
  else
    axon_pg_local_stream axon pg_dump "" "$tmp" --format=custom || rc=$?
  fi
  if [ "$rc" -ne 0 ]; then
    db_backup_cleanup
    exit 1
  fi
  if [ ! -s "$tmp" ]; then
    axon_err "pg_dump produced an empty dump"
    db_backup_cleanup
    exit 1
  fi
  local stamp dst
  stamp=$(date -u +%Y%m%dT%H%M%SZ)
  dst="$backup_dir/axon-${env}-${stamp}.dump"
  if ! ln "$tmp" "$dst" 2>/dev/null; then
    if [ -e "$dst" ]; then
      axon_err "backup file already exists: $dst"
    else
      axon_err "failed to publish backup: $dst"
    fi
    db_backup_cleanup
    exit 1
  fi
  rm -f "$tmp"
  DB_TMP_FILE=""
  printf '%s\n' "$dst"
  printf "warning: %s contains unencrypted user data; delete it when done: rm '%s'\n" "$dst" "$dst" >&2
  exit 0
}

db_restore_explanation() {
  printf 'restore: this replaces archived objects in the target database; it requires trusted dumps and stopped writers; unrelated objects are left alone\n' >&2
}

db_restore_command() {
  if [ $# -eq 0 ]; then
    db_usage_error "restore requires an environment and a dump file"
  fi
  local env_arg=$1
  shift
  if [ $# -eq 0 ]; then
    db_usage_error "restore requires a dump file"
  fi
  local file=$1
  shift
  if [ $# -gt 0 ]; then
    case "$1" in
      -*)
        db_usage_error "unknown option '$1' for restore"
        ;;
      *)
        db_usage_error "unexpected argument '$1'"
        ;;
    esac
  fi
  local env
  if ! env=$(axon_parse_env "$env_arg" './db.sh'); then
    exit 2
  fi
  if [ ! -f "$file" ]; then
    axon_err "backup file not found: $file"
    exit 1
  fi
  if [ ! -r "$file" ]; then
    axon_err "backup file is not readable: $file"
    exit 1
  fi
  local dir base dir_abs input
  dir=$(dirname -- "$file")
  base=$(basename -- "$file")
  if ! dir_abs=$(cd -- "$dir" 2>/dev/null && pwd -P); then
    axon_err "cannot resolve backup file directory: $dir"
    exit 1
  fi
  input="$dir_abs/$base"
  local rc=0
  if [ "${ADMIN_DATABASE_URL+x}" = x ]; then
    if ! db_admin_load; then
      exit 1
    fi
    db_restore_explanation
    printf 'warning: local service checks cannot see remote writers\n' >&2
    local target="${DB_ADMIN_HOST}/${DB_ADMIN_DATABASE}"
    printf 'target: %s\n' "$target" >&2
    if ! axon_confirm "Type '$target' to confirm restoring to $target" "$target"; then
      exit 1
    fi
    db_admin_stream pg_restore "$input" "" --single-transaction --exit-on-error --clean --if-exists --no-owner || rc=$?
    if [ "$rc" -ne 0 ]; then
      exit 1
    fi
    exit 0
  fi
  if ! axon_check_postgres_env "$env" required; then
    exit 1
  fi
  local apps qrc=0
  apps=$(db_running_apps "$env") || qrc=$?
  if [ "$qrc" -ne 0 ]; then
    axon_err "could not query running services; refusing to restore"
    exit 1
  fi
  if [ -n "$apps" ]; then
    local joined
    joined=$(printf '%s' "$apps" | tr '\n' ' ')
    joined=${joined% }
    axon_err "refusing to restore while app services are running: $joined; stop them before restoring"
    exit 1
  fi
  db_restore_explanation
  axon_pg_local_stream axon pg_restore "$input" "" --single-transaction --exit-on-error --clean --if-exists --no-owner --dbname=axon || rc=$?
  if [ "$rc" -ne 0 ]; then
    exit 1
  fi
  exit 0
}


DB_DROP_STOPPED=0
DB_DROP_RECOVERED=0
DB_DROP_SERVICES=""

db_drop_recover() {
  if [ "$DB_DROP_STOPPED" = 1 ] && [ "$DB_DROP_RECOVERED" = 0 ]; then
    DB_DROP_RECOVERED=1
    if [ -n "$DB_DROP_SERVICES" ]; then
      if ! axon_compose development --profile app start $DB_DROP_SERVICES; then
        axon_err "failed to restart app services: $DB_DROP_SERVICES; start them manually with ./compose.sh up development --app"
        return 1
      fi
    fi
  fi
  return 0
}

db_drop_interrupt() {
  db_drop_recover || true
  exit 1
}

db_drop_command() {
  if [ $# -eq 0 ]; then
    db_usage_error "drop requires an environment: development, qa or production"
  fi
  local env_arg=$1
  shift
  case "$env_arg" in
    -*)
      db_usage_error "options must follow the environment"
      ;;
  esac
  local env
  if ! env=$(axon_parse_env "$env_arg" './db.sh'); then
    exit 2
  fi
  local no_stop=0 force=0 seen_no_stop=0 seen_force=0 arg
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      --no-stop)
        if [ "$seen_no_stop" = 1 ]; then
          db_usage_error "duplicate option '--no-stop' for drop"
        fi
        seen_no_stop=1
        no_stop=1
        ;;
      --force)
        if [ "$seen_force" = 1 ]; then
          db_usage_error "duplicate option '--force' for drop"
        fi
        seen_force=1
        force=1
        ;;
      -*)
        db_usage_error "unknown option '$arg' for drop"
        ;;
      *)
        db_usage_error "unexpected argument '$arg'"
        ;;
    esac
  done
  if [ "$env" = development ] && [ "$no_stop" = 1 ]; then
    db_usage_error "--no-stop is not supported in development"
  fi
  if [ "${ADMIN_DATABASE_URL+x}" = x ]; then
    axon_err "refusing drop while ADMIN_DATABASE_URL is set; unset ADMIN_DATABASE_URL and retry"
    exit 1
  fi
  if [ "$env" = production ] && [ "$force" = 1 ]; then
    axon_err "refusing to drop production with --force"
    exit 1
  fi
  if [ "$env" != development ] && [ "$no_stop" = 0 ]; then
    axon_err "$env requires --no-stop: stop the app services axon-api, axon-worker and axon-web first, then retry with --no-stop"
    exit 1
  fi
  if ! axon_check_postgres_env "$env" required; then
    exit 1
  fi
  local apps qrc=0
  apps=$(db_running_apps "$env") || qrc=$?
  if [ "$qrc" -ne 0 ]; then
    axon_err "could not query running services; refusing to drop"
    exit 1
  fi
  if [ "$env" != development ] && [ -n "$apps" ]; then
    local joined
    joined=$(printf '%s' "$apps" | tr '\n' ' ')
    joined=${joined% }
    axon_err "refusing to drop while app services are running: $joined; stop them before retrying"
    exit 1
  fi
  if [ "$env" = development ]; then
    printf 'reminder: if the server runs natively, restart it after the reset\n' >&2
  else
    printf 'stop any native or remote writers before resetting; --no-stop asserts they are stopped\n' >&2
  fi
  if [ "$force" = 0 ]; then
    if ! axon_confirm "This resets the axon schemas in $env. Type 'axon' to confirm" "axon"; then
      exit 1
    fi
  fi
  DB_DROP_STOPPED=0
  DB_DROP_RECOVERED=0
  DB_DROP_SERVICES=""
  if [ "$env" = development ] && [ -n "$apps" ]; then
    DB_DROP_SERVICES=$(printf '%s' "$apps" | tr '\n' ' ')
    DB_DROP_SERVICES=${DB_DROP_SERVICES% }
    DB_DROP_STOPPED=1
    trap db_drop_interrupt INT TERM HUP
    if ! axon_compose development --profile app stop $DB_DROP_SERVICES; then
      axon_err "failed to stop app services: $DB_DROP_SERVICES"
      db_drop_recover || true
      exit 1
    fi
  fi
  if ! axon_check_postgres_env "$env" required; then
    db_drop_recover || true
    exit 1
  fi
  local rc=0
  axon_pg_local_stream axon psql "$AXON_ROOT/scripts/lib/db-reset.sql" "" || rc=$?
  if [ "$rc" -ne 0 ]; then
    db_drop_recover || true
    exit 1
  fi
  if ! db_drop_recover; then
    exit 1
  fi
  exit 0
}


db_percent_encode() {
  local value=$1 out="" i=0 len c code
  local LC_ALL=C
  export LC_ALL
  len=${#value}
  while [ "$i" -lt "$len" ]; do
    c=${value:$i:1}
    case "$c" in
      [A-Za-z0-9._~-])
        out="$out$c"
        ;;
      *)
        printf -v code '%d' "'$c"
        out="$out$(printf '%%%02X' "$code")"
        ;;
    esac
    i=$((i + 1))
  done
  DB_ENCODED=$out
}

db_load_dev_credentials() {
  local file="$AXON_VAULT_DIR/development/postgres.env"
  if [ ! -f "$file" ]; then
    axon_err "vault file not found: !ref/vault/development/postgres.env"
    return 1
  fi
  local user pass
  if ! user=$(axon_vault_get "$file" POSTGRES_USER); then
    axon_err "missing POSTGRES_USER in !ref/vault/development/postgres.env"
    return 1
  fi
  if [ -z "$user" ]; then
    axon_err "POSTGRES_USER is empty in !ref/vault/development/postgres.env"
    return 1
  fi
  if ! pass=$(axon_vault_get "$file" POSTGRES_PASSWORD); then
    axon_err "missing POSTGRES_PASSWORD in !ref/vault/development/postgres.env"
    return 1
  fi
  if [ -z "$pass" ]; then
    axon_err "POSTGRES_PASSWORD is empty in !ref/vault/development/postgres.env"
    return 1
  fi
  DB_DEV_USER=$user
  DB_DEV_PASSWORD=$pass
  return 0
}

db_dev_connection_url() {
  local database=$1 user pass host=$AXON_DEV_DB_HOST
  # Compose publishes Postgres on 127.0.0.1 only. On Windows `localhost` tries ::1 first and
  # loses about 2 s per connection, which fails the tests that bound their waits.
  case "$host" in
    [Ll][Oo][Cc][Aa][Ll][Hh][Oo][Ss][Tt]) host=127.0.0.1 ;;
  esac
  db_percent_encode "$DB_DEV_USER"
  user=$DB_ENCODED
  db_percent_encode "$DB_DEV_PASSWORD"
  pass=$DB_ENCODED
  DB_DEV_CONNECTION_URL="${AXON_DEV_DB_SCHEME}://${user}:${pass}@${host}:${AXON_DEV_DB_PORT}/${database}"
}

db_test_command() {
  if ! axon_read_dev_db; then
    exit 1
  fi
  if ! db_load_dev_credentials; then
    exit 1
  fi
  db_dev_connection_url "$AXON_DEV_DB_DATABASE"
  local conn=$DB_DEV_CONNECTION_URL
  if ! command -v cargo >/dev/null 2>&1; then
    axon_err "cargo not found: install Rust at https://rustup.rs"
    exit 1
  fi
  local rc=0
  (
    cd "$AXON_ROOT/backend" || exit 1
    export DATABASE_URL="$conn"
    export SQLX_OFFLINE=true
    cargo test ${@+"$@"}
  ) || rc=$?
  if [ "$rc" -ne 0 ]; then
    exit 1
  fi
  exit 0
}

DB_PREPARE_CREATED=0
DB_PREPARE_CLEANED=0

db_prepare_cleanup() {
  if [ "$DB_PREPARE_CREATED" = 1 ] && [ "$DB_PREPARE_CLEANED" = 0 ]; then
    DB_PREPARE_CLEANED=1
    local rc=0 err=""
    err=$(axon_pg_local postgres psql -c 'DROP DATABASE IF EXISTS axon_prepare WITH (FORCE);' 2>&1 >/dev/null) || rc=$?
    if [ "$rc" -ne 0 ]; then
      axon_err "failed to drop the scratch database axon_prepare: $err"
      return 1
    fi
  fi
  return 0
}

db_prepare_signal() {
  db_prepare_cleanup || true
  exit 1
}

db_prepare_command() {
  if [ $# -gt 0 ]; then
    case "$1" in
      -*)
        db_usage_error "unknown option '$1' for prepare"
        ;;
      *)
        db_usage_error "unexpected argument '$1'"
        ;;
    esac
  fi
  if ! axon_read_dev_db; then
    exit 1
  fi
  if ! db_load_dev_credentials; then
    exit 1
  fi
  if ! axon_check_postgres_env development required; then
    exit 1
  fi
  if ! axon_check_dev_port "$AXON_DEV_DB_PORT"; then
    axon_err "development port $AXON_DEV_DB_PORT is not published from axon-postgres 5432/tcp"
    exit 1
  fi
  db_dev_connection_url axon_prepare
  local prepare_url=$DB_DEV_CONNECTION_URL
  local rc=0 err=""
  err=$(axon_pg_local postgres psql -c 'CREATE DATABASE axon_prepare' 2>&1 >/dev/null) || rc=$?
  if [ "$rc" -ne 0 ]; then
    if printf '%s' "$err" | grep -Eiq 'already exists|42P04'; then
      axon_err "scratch database axon_prepare already exists; another prepare may be running, or an earlier one was killed. If no other prepare is running, recover with: ./db.sh psql development, then DROP DATABASE axon_prepare;"
    else
      axon_err "could not create scratch database axon_prepare: $err"
    fi
    exit 1
  fi
  DB_PREPARE_CREATED=1
  DB_PREPARE_CLEANED=0
  trap db_prepare_cleanup EXIT
  trap db_prepare_signal INT TERM HUP
  local migrate_rc=0 prepare_rc=0 failed=0 cleanup_rc=0
  (
    cd "$AXON_ROOT/backend" || exit 1
    export DATABASE_URL="$prepare_url"
    sqlx migrate run --source crates/data/migrations
  ) || migrate_rc=$?
  if [ "$migrate_rc" -ne 0 ]; then
    axon_err "sqlx migrate run failed"
    failed=1
  else
    (
      cd "$AXON_ROOT/backend" || exit 1
      export DATABASE_URL="$prepare_url"
      export SQLX_OFFLINE=false
      cargo sqlx prepare --workspace
    ) || prepare_rc=$?
    if [ "$prepare_rc" -ne 0 ]; then
      axon_err "cargo sqlx prepare failed"
      failed=1
    fi
  fi
  db_prepare_cleanup || cleanup_rc=$?
  if [ "$failed" -ne 0 ] || [ "$cleanup_rc" -ne 0 ]; then
    exit 1
  fi
  exit 0
}

db_main() {
  local command=${1-}
  if [ $# -eq 0 ] || [ -z "$command" ]; then
    db_show_help
    return 0
  fi
  shift
  case "$command" in
    help|-h|--help)
      db_show_help
      ;;
    psql)
      db_psql_command "$@"
      ;;
    backup)
      db_backup_command "$@"
      ;;
    restore)
      db_restore_command "$@"
      ;;
    drop)
      db_drop_command "$@"
      ;;
    test)
      db_test_command "$@"
      ;;
    prepare)
      db_prepare_command "$@"
      ;;
    *)
      db_usage_error "unknown command '$command'"
      ;;
  esac
}

db_main "$@"
