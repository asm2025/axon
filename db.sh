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
    *)
      db_usage_error "unknown command '$command'"
      ;;
  esac
}

db_main "$@"
