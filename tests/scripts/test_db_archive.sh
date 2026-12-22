#!/usr/bin/env bash
# Tests for db.{sh,ps1}: backup streams, permissions, collision and restore guards.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

PG_SCRIPT='db="$1"; tool="$2"; shift 2; if [ "$tool" = psql ]; then exec psql -X -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$db" "$@"; fi; export PGUSER="$POSTGRES_USER" PGDATABASE="$db"; exec "$tool" "$@"'

half_log() {
  if [ "$HALF" = sh ]; then
    printf '%s' "$SH_LOG"
  else
    printf '%s' "$PS_LOG"
  fi
}

inspect_log() {
  printf 'docker\tinspect\t--type\tcontainer\t--format\t{{.State.Running}}|{{index .Config.Labels "axon.env"}}\taxon-postgres'
}

ps_services_log() {
  printf 'docker\tps\t--filter\tlabel=com.docker.compose.project=axon\t--format\t{{.Label "com.docker.compose.service"}}'
}

local_container_log() {
  local db=$1 tool=$2
  shift 2
  printf 'docker\texec\t-i\taxon-postgres\tsh\t-c\t%s\tsh\t%s\t%s' "$PG_SCRIPT" "$db" "$tool"
  local a
  for a in "$@"; do
    printf '\t%s' "$a"
  done
}

admin_run_log() {
  local tool=$1
  shift
  printf 'docker\trun\t--rm\t-i\t--env\tPGPASSWORD\tpostgres:18\t%s' "$tool"
  local a
  for a in "$@"; do
    printf '\t%s' "$a"
  done
}

backup_warning_ok() {
  local err=$1
  t_match 'unencrypted' "$err" "$HALF backup warns about unencrypted data"
  t_match 'delete' "$err" "$HALF backup tells the operator to delete it"
}

ensure_backup_dir() {
  local dir=$1
  if [ ! -d "$dir" ]; then
    mkdir -p "$dir"
  fi
}

current_user_and_sid() {
  local who=/c/Windows/System32/whoami.exe line
  if [ ! -x "$who" ]; then
    who=$(command -v whoami)
  fi
  line=$(MSYS_NO_PATHCONV=1 "$who" /user /fo csv /nh | tr -d '\r')
  CURRENT_USER=$(printf '%s' "$line" | sed 's/^"//; s/","[^,]*$//')
  CURRENT_SID=$(printf '%s' "$line" | sed 's/.*,"//; s/"$//')
}

check_owner_only() {
  local file=$1
  case "$(uname -s 2>/dev/null || printf '')" in
    MINGW*|MSYS*|CYGWIN*)
      local native acl acl_lower user_lower
      native=$(cygpath -w "$file")
      acl=$(MSYS_NO_PATHCONV=1 icacls "$native" 2>/dev/null | tr -d '\r')
      current_user_and_sid
      acl_lower=$(printf '%s' "$acl" | tr '[:upper:]' '[:lower:]')
      user_lower=$(printf '%s' "$CURRENT_USER" | tr '[:upper:]' '[:lower:]')
      case "$acl_lower" in
        *"$user_lower"*|*"$CURRENT_SID"*) ;;
        *) t_fail "$HALF dump ACL names the current user's SID or name, actual '$acl'" ;;
      esac
      t_match ':\(F\)' "$acl" "$HALF dump ACL grants full control"
      t_not_contains 'BUILTIN\Users' "$acl" "$HALF dump ACL drops Users"
      t_not_contains 'Everyone' "$acl" "$HALF dump ACL drops Everyone"
      t_not_contains '(I)' "$acl" "$HALF dump ACL has no inherited entries"
      ;;
    *)
      local mode
      mode=$(stat -c '%a' "$file" 2>/dev/null || stat -f '%Lp' "$file")
      t_eq 600 "$mode" "$HALF dump mode is owner-only"
      ;;
  esac
}

utc_stamp_offset() {
  local seconds=$(( $(date -u +%s) + $1 ))
  if date -u -d "@$seconds" +%Y >/dev/null 2>&1; then
    date -u -d "@$seconds" +%Y%m%dT%H%M%SZ
  else
    date -u -r "$seconds" +%Y%m%dT%H%M%SZ
  fi
}

backup_bytes_and_permissions() {
  local d dump out
  d="$T_TMP/archive-backup-dir"
  mkdir -p "$d"
  printf 'PGDMP\000\377\r\n' > "$T_TMP/archive"
  cp "$T_TMP/archive" "$d/docker.exec.stdout"
  printf 'true|development\n' > "$d/docker.inspect.stdout"
  printf 'dump-note\n' > "$d/docker.exec.stderr"
  t_sandbox
  AXON_FAKE_DIR="$d" twin db backup development
  each_half check_backup_success

  # Admin backup uses an ephemeral container and the same archive stream.
  cp "$T_TMP/archive" "$d/docker.run.stdout"
  AXON_FAKE_DIR="$d" TWIN_ENV_ADMIN_DATABASE_URL='postgres://u:pw-marker@db.example.com:5433/axon' \
    twin_continue db backup development
  each_half check_admin_backup_success
}

check_backup_success() {
  local dir files name err
  err=$(tr -d '\r' < "$ERR")
  t_eq 0 "$RC" "$HALF backup exit"
  t_eq "$(printf '%s\n%s' "$(inspect_log)" "$(local_container_log axon pg_dump --format=custom)")" \
       "$(cat "$(half_log)")" "$HALF backup docker log"
  dir="$SB/!ref/backups"
  files=$(find "$dir" -maxdepth 1 -type f -print 2>/dev/null | wc -l | tr -d '[:space:]')
  t_eq 1 "$files" "$HALF backup leaves one file"
  name=$(basename "$(find "$dir" -maxdepth 1 -type f -print 2>/dev/null | head -1)")
  t_match '^axon-development-[0-9]{8}T[0-9]{6}Z\.dump$' "$name" "$HALF backup file name"
  dump="$dir/$name"
  t_true "$HALF backup bytes round trip" cmp "$T_TMP/archive" "$dump"
  check_owner_only "$dump"
  backup_warning_ok "$err"
  t_match 'dump-note' "$err" "$HALF backup stderr passes through"
  t_match "$name" "$(tr -d '\r' < "$OUT")" "$HALF backup prints the dump path"
}

check_admin_backup_success() {
  local dir files name err log
  err=$(tr -d '\r' < "$ERR")
  log=$(cat "$(half_log)")
  t_eq 0 "$RC" "$HALF admin backup exit"
  t_eq "$(admin_run_log pg_dump --format=custom --host=db.example.com --port=5433 --username=u --dbname=axon)" \
       "$log" "$HALF admin backup docker log"
  t_not_contains $'docker\tinspect' "$log" "$HALF admin backup never inspects local postgres"
  dir="$SB/!ref/backups"
  files=$(find "$dir" -maxdepth 1 -type f -print 2>/dev/null | wc -l | tr -d '[:space:]')
  t_eq 2 "$files" "$HALF admin backup adds one file"
  name=$(find "$dir" -maxdepth 1 -type f -name '*.*' -print 2>/dev/null | sort | tail -1)
  t_true "$HALF admin backup bytes round trip" cmp "$T_TMP/archive" "$name"
  t_not_contains 'pw-marker' "$(cat "$ERR")" "$HALF admin backup hides password"
  t_not_contains 'pw-marker' "$log" "$HALF admin backup log hides password"
}

backup_failure_and_collision() {
  local d
  d="$T_TMP/archive-backup-fail"
  mkdir -p "$d"
  printf 'PGDMP\000\377\r\n' > "$T_TMP/archive"
  printf 'true|development\n' > "$d/docker.inspect.stdout"
  printf 'partial\n' > "$d/docker.exec.stdout"
  printf 'dump-boom\n' > "$d/docker.exec.stderr"
  printf '3' > "$d/docker.exec.exit"
  t_sandbox
  AXON_FAKE_DIR="$d" twin db backup development
  each_half check_backup_failed

  rm -f "$d/docker.exec.exit" "$d/docker.exec.stderr"
  : > "$d/docker.exec.stdout"
  AXON_FAKE_DIR="$d" twin_continue db backup development
  each_half check_backup_empty

  local offset base_seconds seconds stamp
  t_sandbox
  ensure_backup_dir "$SEED/!ref/backups"
  base_seconds=$(date -u +%s)
  : > "$T_TMP/collision-expected"
  # The scripts read the real clock, so cover every second a slow machine may reach.
  COLLISION_FILES=183
  for ((offset = -2; offset <= 180; offset++)); do
    printf '@%s\n' "$((base_seconds + offset))"
  done > "$T_TMP/collision-seconds"
  if ! date -u -f "$T_TMP/collision-seconds" +%Y%m%dT%H%M%SZ > "$T_TMP/collision-stamps" 2>/dev/null; then
    while IFS= read -r seconds; do
      date -u -r "${seconds#@}" +%Y%m%dT%H%M%SZ
    done < "$T_TMP/collision-seconds" > "$T_TMP/collision-stamps"
  fi
  while IFS= read -r stamp; do
    printf 'keep-%s\n' "$stamp" > "$SEED/!ref/backups/axon-development-$stamp.dump"
    printf 'axon-development-%s.dump|keep-%s\n' "$stamp" "$stamp" >> "$T_TMP/collision-expected"
  done < "$T_TMP/collision-stamps"
  cp "$T_TMP/archive" "$d/docker.exec.stdout"
  AXON_FAKE_DIR="$d" twin db backup development
  each_half check_backup_collision
}

check_backup_failed() {
  local dir files
  t_eq 1 "$RC" "$HALF failing backup exit"
  t_match 'dump-boom' "$(tr -d '\r' < "$ERR")" "$HALF failing backup stderr"
  t_not_contains 'unencrypted' "$(tr -d '\r' < "$ERR")" "$HALF failing backup does not claim success"
  dir="$SB/!ref/backups"
  if [ -d "$dir" ]; then
    files=$(find "$dir" -maxdepth 1 -type f -print 2>/dev/null | wc -l | tr -d '[:space:]')
    t_eq 0 "$files" "$HALF failing backup removes the partial dump"
  fi
}

check_backup_empty() {
  local dir files
  t_eq 1 "$RC" "$HALF empty backup exit"
  t_match 'empty' "$(tr -d '\r' < "$ERR")" "$HALF empty backup message"
  dir="$SB/!ref/backups"
  if [ -d "$dir" ]; then
    files=$(find "$dir" -maxdepth 1 -type f -print 2>/dev/null | wc -l | tr -d '[:space:]')
    t_eq 0 "$files" "$HALF empty backup leaves no file"
  fi
}

check_backup_collision() {
  local dir files fname expected actual entry
  t_eq 1 "$RC" "$HALF colliding backup exit"
  t_match 'exists' "$(tr -d '\r' < "$ERR")" "$HALF collision message"
  dir="$SB/!ref/backups"
  files=$(find "$dir" -maxdepth 1 -type f -print 2>/dev/null | wc -l | tr -d '[:space:]')
  t_eq "$COLLISION_FILES" "$files" "$HALF collision adds no file"
  while IFS='|' read -r fname expected; do
    actual=""
    IFS= read -r actual < "$dir/$fname"
    t_eq "$expected" "$actual" "$HALF collision preserves existing $fname"
  done < "$T_TMP/collision-expected"
  t_eq "" "$(find "$dir" -maxdepth 1 -name '.*' -type f -print 2>/dev/null)" \
       "$HALF collision cleans up its temporary file"
}

restore_transaction() {
  local d
  d="$T_TMP/archive-restore-ok"
  mkdir -p "$d"
  printf 'PGDMP\000\377\r\n' > "$T_TMP/archive"
  printf 'true|development\n' > "$d/docker.inspect.stdout"
  mkdir -p "$T_TMP/cwd/sub dir"
  cp "$T_TMP/archive" "$T_TMP/cwd/sub dir/backup copy.dump"
  t_sandbox
  AXON_FAKE_CAPTURE_STDIN=1 AXON_FAKE_DIR="$d" \
    twin db restore development 'sub dir/backup copy.dump'
  each_half check_restore_success

  printf '7' > "$d/docker.exec.exit"
  printf 'restore-failed\n' > "$d/docker.exec.stderr"
  AXON_FAKE_CAPTURE_STDIN=1 AXON_FAKE_DIR="$d" \
    twin_continue db restore development 'sub dir/backup copy.dump'
  each_half check_restore_child_failure

  # The child fails without reading an archive larger than the pipe buffer.
  dd if=/dev/zero of="$T_TMP/cwd/sub dir/backup copy.dump" bs=1024 count=2048 2>/dev/null
  AXON_FAKE_DIR="$d" twin_continue db restore development 'sub dir/backup copy.dump'
  each_half check_restore_unread_input
}

check_restore_unread_input() {
  t_eq 1 "$RC" "$HALF restore unread archive exit"
  t_eq 'restore-failed' "$(tr -d '\r' < "$ERR" | grep -v '^restore: ')" "$HALF restore unread archive shows only the native error"
}

check_restore_success() {
  local expected err captured
  expected=$(printf '%s\n%s\n%s' "$(inspect_log)" "$(ps_services_log)" \
    "$(local_container_log axon pg_restore --single-transaction --exit-on-error --clean --if-exists --no-owner --dbname=axon)")
  err=$(tr -d '\r' < "$ERR")
  t_eq 0 "$RC" "$HALF restore exit"
  t_eq "$expected" "$(cat "$(half_log)")" "$HALF restore docker log"
  captured="$T_TMP/fake-state-$HALF/stdin"
  t_file "$captured"
  t_true "$HALF restore streams archive bytes" cmp "$T_TMP/archive" "$captured"
  t_match 'replaces archived objects' "$err" "$HALF restore explains replacement"
  t_match 'trusted dumps' "$err" "$HALF restore warns about trust"
  t_match 'stopped writers' "$err" "$HALF restore requires stopped writers"
  t_match 'unrelated objects' "$err" "$HALF restore explains unrelated objects stay"
}

check_restore_child_failure() {
  local expected captured
  expected=$(printf '%s\n%s\n%s' "$(inspect_log)" "$(ps_services_log)" \
    "$(local_container_log axon pg_restore --single-transaction --exit-on-error --clean --if-exists --no-owner --dbname=axon)")
  t_eq 1 "$RC" "$HALF restore native failure maps to 1"
  t_match 'restore-failed' "$(tr -d '\r' < "$ERR")" "$HALF restore native stderr"
  t_eq "$expected" "$(cat "$(half_log)")" "$HALF restore failed docker log"
  captured="$T_TMP/fake-state-$HALF/stdin"
  t_true "$HALF failed restore still received archive" cmp "$T_TMP/archive" "$captured"
}

restore_refuses_writers() {
  local d
  d="$T_TMP/archive-restore-refuse"
  mkdir -p "$d"
  printf 'PGDMP\000\377\r\n' > "$T_TMP/archive"
  cp "$T_TMP/archive" "$T_TMP/cwd/archive.dump"
  printf 'true|development\n' > "$d/docker.inspect.stdout"
  printf 'axon-web\naxon-postgres\naxon-server\n' > "$d/docker.ps.stdout"
  t_sandbox

  AXON_FAKE_DIR="$d" twin db restore development missing.dump
  each_half check_restore_missing_input

  AXON_FAKE_DIR="$d" twin_continue db restore development archive.dump
  each_half check_restore_refused_writers 'axon-server axon-web' 0

  printf '5' > "$d/docker.ps.exit"
  AXON_FAKE_DIR="$d" twin_continue db restore development archive.dump
  each_half check_restore_query_failed
  rm -f "$d/docker.ps.exit"

  printf 'true|qa\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin_continue db restore development archive.dump
  each_half check_restore_wrong_env

  printf 'true|qa\n' > "$d/docker.inspect.stdout"
  printf 'axon-web\naxon-worker\naxon-api\n' > "$d/docker.ps.stdout"
  AXON_FAKE_DIR="$d" twin_continue db restore qa archive.dump
  each_half check_restore_refused_writers 'axon-api axon-worker axon-web' 0

  # Admin target: local service checks cannot see remote writers; typed host/database.
  printf 'true|development\n' > "$d/docker.inspect.stdout"
  : > "$d/docker.ps.stdout"
  printf '0' > "$d/docker.run.exit"
  rm -f "$d/docker.run.stderr" "$d/docker.run.stdout"
  local answer
  for answer in '' $'\n' $'axon\n' $'other.example.com/axon\n'; do
    RESTORE_ANSWER=$answer
    TWIN_STDIN="$answer" AXON_FAKE_DIR="$d" \
      TWIN_ENV_ADMIN_DATABASE_URL='postgres://u:pw-marker@db.example.com/axon' \
      twin_continue db restore development archive.dump
    each_half check_admin_restore_rejected
  done
  TWIN_STDIN=$'db.example.com/axon\n' AXON_FAKE_CAPTURE_STDIN=1 AXON_FAKE_DIR="$d" \
    TWIN_ENV_ADMIN_DATABASE_URL='postgres://u:pw-marker@db.example.com/axon' \
    twin_continue db restore development archive.dump
  each_half check_admin_restore_success

  printf '9' > "$d/docker.run.exit"
  printf 'admin-restore-failed\n' > "$d/docker.run.stderr"
  TWIN_STDIN=$'db.example.com/axon\n' AXON_FAKE_CAPTURE_STDIN=1 AXON_FAKE_DIR="$d" \
    TWIN_ENV_ADMIN_DATABASE_URL='postgres://u:pw-marker@db.example.com/axon' \
    twin_continue db restore development archive.dump
  each_half check_admin_restore_failure
}

check_restore_missing_input() {
  t_eq 1 "$RC" "$HALF missing restore input exit"
  t_match 'not found' "$(tr -d '\r' < "$ERR")" "$HALF missing restore input message"
  t_eq "" "$(cat "$(half_log)")" "$HALF missing restore input no docker calls"
}

check_restore_refused_writers() {
  local expected_services err log
  expected_services=$1
  err=$(tr -d '\r' < "$ERR")
  log=$(cat "$(half_log)")
  t_eq 1 "$RC" "$HALF running writers refusal exit"
  t_match "$expected_services" "$err" "$HALF refusal lists canonical writers"
  t_eq "$(printf '%s\n%s' "$(inspect_log)" "$(ps_services_log)")" "$log" \
       "$HALF refusal stops before pg_restore"
  t_not_contains $'docker\texec' "$log" "$HALF refusal never runs pg_restore"
  t_match 'docker.ps.--filter' "$log" "$HALF ps query is filtered"
  case "$log" in
    *status=running*) t_fail "$HALF ps query must not filter status=running" ;;
  esac
}

check_restore_query_failed() {
  t_eq 1 "$RC" "$HALF failed restore query exit"
  t_match 'running services' "$(tr -d '\r' < "$ERR")" "$HALF failed restore query message"
  t_eq "$(printf '%s\n%s' "$(inspect_log)" "$(ps_services_log)")" "$(cat "$(half_log)")" \
       "$HALF failed query stops before pg_restore"
}

check_restore_wrong_env() {
  t_eq 1 "$RC" "$HALF restore wrong env exit"
  t_match "belongs to 'qa', not 'development'" "$(tr -d '\r' < "$ERR")" "$HALF restore wrong env message"
  t_eq "$(inspect_log)" "$(cat "$(half_log)")" "$HALF restore wrong env stops at guard"
}

check_admin_restore_rejected() {
  local err log
  err=$(tr -d '\r' < "$ERR")
  log=$(cat "$(half_log)")
  t_eq 1 "$RC" "$HALF admin restore rejected answer exit"
  t_match 'confirmation did not match' "$err" "$HALF admin restore rejected prompt"
  t_match 'local service checks cannot see remote writers' "$err" "$HALF admin restore warns about remote writers"
  t_match 'db.example.com/axon' "$err" "$HALF admin restore prints host and database"
  t_eq "" "$log" "$HALF admin restore rejected answer never runs pg_restore"
  t_not_contains 'pw-marker' "$err" "$HALF admin restore rejected hides password"
}

check_admin_restore_success() {
  local expected log err captured
  expected=$(admin_run_log pg_restore \
    --single-transaction --exit-on-error --clean --if-exists --no-owner \
    --host=db.example.com --username=u --dbname=axon)
  log=$(cat "$(half_log)")
  err=$(tr -d '\r' < "$ERR")
  t_eq 0 "$RC" "$HALF admin restore exit"
  t_eq "$expected" "$log" "$HALF admin restore docker log"
  t_not_contains $'docker\tinspect' "$log" "$HALF admin restore never inspects local postgres"
  t_not_contains $'docker\tps' "$log" "$HALF admin restore skips local service query"
  captured="$T_TMP/fake-state-$HALF/stdin"
  t_file "$captured"
  t_true "$HALF admin restore streams archive bytes" cmp "$T_TMP/archive" "$captured"
  t_match 'local service checks cannot see remote writers' "$err" "$HALF admin restore warns remote writers"
  t_match 'replaces archived objects' "$err" "$HALF admin restore explains replacement"
  t_match 'db.example.com/axon' "$err" "$HALF admin restore prints host and database"
  t_not_contains 'pw-marker' "$err" "$HALF admin restore stderr hides password"
  t_not_contains 'pw-marker' "$log" "$HALF admin restore log hides password"
}

check_admin_restore_failure() {
  t_eq 1 "$RC" "$HALF admin restore native failure maps to 1"
  t_match 'admin-restore-failed' "$(tr -d '\r' < "$ERR")" "$HALF admin restore native stderr"
  t_eq "$(admin_run_log pg_restore \
    --single-transaction --exit-on-error --clean --if-exists --no-owner \
    --host=db.example.com --username=u --dbname=axon)" \
    "$(cat "$(half_log)")" "$HALF admin restore failure docker log"
}

t_case backup_bytes_and_permissions backup_bytes_and_permissions
t_case backup_failure_and_collision backup_failure_and_collision
t_case restore_transaction restore_transaction
t_case restore_refuses_writers restore_refuses_writers
t_done
