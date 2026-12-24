#!/usr/bin/env bash
# Tests for db.{sh,ps1} drop: guard matrix, one reset statement and service recovery.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

PG_SCRIPT='db="$1"; tool="$2"; shift 2; if [ "$tool" = psql ]; then exec psql -X -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$db" "$@"; fi; export PGUSER="$POSTGRES_USER" PGDATABASE="$db"; exec "$tool" "$@"'
SQL_FILE="$REPO/scripts/lib/db-reset.sql"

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

ps_log() {
  printf 'docker\tps\t--filter\tlabel=com.docker.compose.project=axon\t--format\t{{.Label "com.docker.compose.service"}}'
}

sql_log() {
  printf 'docker\texec\t-i\taxon-postgres\tsh\t-c\t%s\tsh\taxon\tpsql' "$PG_SCRIPT"
}

compose_log() {
  local action=$1
  shift
  printf 'docker\tcompose\t-p\taxon\t-f\tdocker/docker-compose.yml\t-f\tdocker/docker-compose.development.yml\t--profile\tapp\t%s' "$action"
  local service
  for service in "$@"; do
    printf '\t%s' "$service"
  done
}

dev_log_guard() {
  printf '%s\n%s' "$(inspect_log)" "$(ps_log)"
}

dev_log_full() {
  printf '%s\n%s\n%s\n%s\n%s\n%s' "$(inspect_log)" "$(ps_log)" \
    "$(compose_log stop axon-server axon-web axon-nginx-app)" \
    "$(inspect_log)" "$(sql_log)" "$(compose_log start axon-server axon-web axon-nginx-app)"
}

local_log_full() {
  printf '%s\n%s\n%s\n%s' "$(inspect_log)" "$(ps_log)" "$(inspect_log)" "$(sql_log)"
}

check_case() {
  local err log
  err=$(tr -d '\r' < "$ERR")
  log=$(cat "$(half_log)")
  t_eq "$CASE_RC" "$RC" "$HALF $CASE_LABEL exit"
  t_eq "$CASE_LOG" "$log" "$HALF $CASE_LABEL docker log"
  case "$CASE_PROMPT" in
    yes)
      t_match "Type 'axon' to confirm" "$err" "$HALF $CASE_LABEL prompt"
      ;;
    no)
      t_not_contains "Type 'axon' to confirm" "$err" "$HALF $CASE_LABEL no prompt"
      ;;
  esac
  case "$CASE_CAPTURE" in
    yes)
      t_file "$T_TMP/fake-state-$HALF/stdin"
      t_true "$HALF $CASE_LABEL SQL input" cmp "$SQL_FILE" "$T_TMP/fake-state-$HALF/stdin"
      ;;
    no)
      t_no_file "$T_TMP/fake-state-$HALF/stdin"
      ;;
  esac
  if [ -n "$CASE_ERR" ]; then
    t_match "$CASE_ERR" "$err" "$HALF $CASE_LABEL error"
  fi
  if [ -n "${CASE_FORBID-}" ]; then
    t_not_contains "$CASE_FORBID" "$err" "$HALF $CASE_LABEL hides forbidden text"
    t_not_contains "$CASE_FORBID" "$log" "$HALF $CASE_LABEL hides forbidden text in log"
  fi
  if [ -n "${CASE_PATH_HINT-}" ]; then
    t_match "Run './db.$([ "$HALF" = sh ] && printf sh || printf ps1)' help for usage" "$err" "$HALF $CASE_LABEL usage hint"
  fi
}

seed_drop_compose() {
  mkdir -p "$SEED/docker"
  : > "$SEED/docker/docker-compose.yml"
  : > "$SEED/docker/docker-compose.development.yml"
  : > "$SEED/docker/docker-compose.qa.yml"
  : > "$SEED/docker/docker-compose.production.yml"
}

reset_drop_fake() {
  local d=$1 inspect=$2 services=$3
  mkdir -p "$d"
  rm -f "$d"/*
  printf '%s\n' "$inspect" > "$d/docker.inspect.stdout"
  printf '%s' "$services" > "$d/docker.ps.stdout"
}

run_drop_case() {
  local label=$1 stdin=$2 rc=$3 log=$4 prompt=$5 capture=$6 err=$7
  CASE_LABEL=$label
  CASE_RC=$rc
  CASE_LOG=$log
  CASE_PROMPT=$prompt
  CASE_CAPTURE=$capture
  CASE_ERR=$err
  CASE_FORBID=""
  CASE_PATH_HINT=""
  TWIN_STDIN="$stdin" AXON_FAKE_DIR="$DROP_FAKE" AXON_FAKE_CAPTURE_STDIN=1 \
    twin db drop "${DROP_ARGS[@]}"
  each_half check_case
}

drop_guard_matrix() {
  local d url
  DROP_FAKE="$T_TMP/drop-matrix"
  d=$DROP_FAKE
  mkdir -p "$d"
  t_sandbox
  seed_drop_compose
  reset_drop_fake "$d" 'true|development' $'axon-web\naxon-postgres\naxon-nginx-app\naxon-server\n'

  DROP_ARGS=()
  run_drop_case "drop missing env" '' 2 '' no no 'requires an environment'
  DROP_ARGS=(staging)
  run_drop_case "drop bad env" '' 2 '' no no 'unknown environment'
  DROP_ARGS=(development extra)
  run_drop_case "drop extra argument" '' 2 '' no no 'unexpected argument'
  DROP_ARGS=(development --force --force)
  run_drop_case "drop duplicate force" '' 2 '' no no 'duplicate'
  DROP_ARGS=(development --bogus)
  run_drop_case "drop unknown option" '' 2 '' no no 'unknown option'
  DROP_ARGS=(--force development)
  run_drop_case "drop misplaced flag" '' 2 '' no no 'follow the environment'
  DROP_ARGS=(development --no-stop)
  run_drop_case "drop dev no-stop unsupported" '' 2 '' no no 'not supported in development'

  # ADMIN_DATABASE_URL refuses every non-usage combination before any tool call or prompt.
  DROP_ARGS=(development --force)
  for url in 'postgres://u:pw-marker@remote.example.com:5432/axon' 'not-a-url' ''; do
    CASE_LABEL="admin url dev force [$url]"
    CASE_RC=1; CASE_LOG=''; CASE_PROMPT=no; CASE_CAPTURE=no; CASE_ERR='ADMIN_DATABASE_URL'; CASE_FORBID='pw-marker'; CASE_PATH_HINT=''
    TWIN_STDIN='' AXON_FAKE_DIR="$d" AXON_FAKE_CAPTURE_STDIN=1 \
      TWIN_ENV_ADMIN_DATABASE_URL="$url" twin db drop development --force
    each_half check_case
    if [ -n "$url" ] && [ "$url" != 'pw-marker' ]; then
      t_not_contains "$url" "$(tr -d '\r' < "$SH_ERR")" "sh admin refusal hides target"
    fi
  done
  for url in 'postgres://u:pw-marker@remote.example.com/axon' 'not-a-url' ''; do
    CASE_LABEL="admin url qa no-stop force [$url]"
    CASE_RC=1; CASE_LOG=''; CASE_PROMPT=no; CASE_CAPTURE=no; CASE_ERR='ADMIN_DATABASE_URL'; CASE_FORBID='pw-marker'; CASE_PATH_HINT=''
    TWIN_STDIN='' AXON_FAKE_DIR="$d" AXON_FAKE_CAPTURE_STDIN=1 \
      TWIN_ENV_ADMIN_DATABASE_URL="$url" twin db drop qa --no-stop --force
    each_half check_case
  done
  for url in 'postgres://u:pw-marker@remote.example.com/axon' 'not-a-url' ''; do
    CASE_LABEL="admin url production no-stop [$url]"
    CASE_RC=1; CASE_LOG=''; CASE_PROMPT=no; CASE_CAPTURE=no; CASE_ERR='ADMIN_DATABASE_URL'; CASE_FORBID='pw-marker'; CASE_PATH_HINT=''
    TWIN_STDIN=$'axon\n' AXON_FAKE_DIR="$d" AXON_FAKE_CAPTURE_STDIN=1 \
      TWIN_ENV_ADMIN_DATABASE_URL="$url" twin db drop production --no-stop
    each_half check_case
  done

  # Development: refusals, exact name and --force.
  reset_drop_fake "$d" 'true|development' $'axon-web\naxon-postgres\naxon-nginx-app\naxon-server\n'
  DROP_ARGS=(development)
  run_drop_case "dev EOF" '' 1 "$(dev_log_guard)" yes no 'confirmation did not match'
  run_drop_case "dev blank" $'\n' 1 "$(dev_log_guard)" yes no 'confirmation did not match'
  run_drop_case "dev env name" $'development\n' 1 "$(dev_log_guard)" yes no 'confirmation did not match'
  run_drop_case "dev wrong case" $'Axon\n' 1 "$(dev_log_guard)" yes no 'confirmation did not match'
  run_drop_case "dev exact name" $'axon\n' 0 "$(dev_log_full)" yes yes ''
  DROP_ARGS=(development --force)
  run_drop_case "dev force" '' 0 "$(dev_log_full)" no yes ''
  t_match 'native' "$(tr -d '\r' < "$SH_ERR")" "sh dev prints native-server reminder"

  # Local environment mismatch and stopped containers stop before prompts and SQL.
  reset_drop_fake "$d" 'true|qa' ''
  DROP_ARGS=(development --force)
  run_drop_case "dev running foreign stack" '' 1 "$(inspect_log)" no no "belongs to 'qa', not 'development'"
  reset_drop_fake "$d" 'false|qa' ''
  run_drop_case "dev stopped foreign stack" '' 1 "$(inspect_log)" no no 'not running'
  reset_drop_fake "$d" 'true|development' $'axon-nginx-app\naxon-server\n'
  DROP_ARGS=(development --force)
  run_drop_case "dev active subset canonical" '' 0 \
    "$(printf '%s\n%s\n%s\n%s\n%s\n%s' "$(inspect_log)" "$(ps_log)" \
      "$(compose_log stop axon-server axon-nginx-app)" "$(inspect_log)" "$(sql_log)" \
      "$(compose_log start axon-server axon-nginx-app)")" no yes ''

  # QA rules.
  reset_drop_fake "$d" 'true|qa' ''
  DROP_ARGS=(qa)
  run_drop_case "qa missing no-stop" '' 1 '' no no 'stop'
  DROP_ARGS=(qa --force)
  run_drop_case "qa missing no-stop with force" '' 1 '' no no 'stop'
  DROP_ARGS=(qa --no-stop)
  run_drop_case "qa no-stop exact name" $'axon\n' 0 "$(local_log_full)" yes yes ''
  DROP_ARGS=(qa --no-stop --force)
  run_drop_case "qa no-stop force" '' 0 "$(local_log_full)" no yes ''
  reset_drop_fake "$d" 'true|qa' $'axon-web\naxon-api\n'
  DROP_ARGS=(qa --no-stop --force)
  run_drop_case "qa restarting writers" '' 1 "$(inspect_log)
$(ps_log)" no no 'axon-api axon-web'
  reset_drop_fake "$d" 'false|qa' ''
  DROP_ARGS=(qa --no-stop --force)
  run_drop_case "qa stopped stack" '' 1 "$(inspect_log)" no no 'not running'

  # Production rules.
  reset_drop_fake "$d" 'true|production' ''
  DROP_ARGS=(production --force)
  run_drop_case "production force" $'axon\n' 1 '' no no 'refusing'
  DROP_ARGS=(production --force --no-stop)
  run_drop_case "production force then no-stop" $'axon\n' 1 '' no no 'refusing'
  DROP_ARGS=(production --no-stop --force)
  run_drop_case "production no-stop then force" $'axon\n' 1 '' no no 'refusing'
  reset_drop_fake "$d" 'true|production' ''
  DROP_ARGS=(production --no-stop)
  run_drop_case "production EOF" '' 1 "$(printf '%s\n%s' "$(inspect_log)" "$(ps_log)")" yes no 'confirmation did not match'
  run_drop_case "production wrong name" $'Axon\n' 1 "$(printf '%s\n%s' "$(inspect_log)" "$(ps_log)")" yes no 'confirmation did not match'
  run_drop_case "production exact name" $'axon\n' 0 "$(local_log_full)" yes yes ''
  reset_drop_fake "$d" 'true|production' $'axon-worker\naxon-api\n'
  DROP_ARGS=(production --no-stop)
  run_drop_case "production restarting writers" $'axon\n' 1 "$(printf '%s\n%s' "$(inspect_log)" "$(ps_log)")" no no 'axon-api axon-worker'
}

check_sql_file() {
  local sql
  sql=$(cat "$SQL_FILE" 2>/dev/null)
  if [ -z "$sql" ]; then
    t_fail "db-reset.sql is missing or empty"
    return
  fi
  t_match 'DO \$axon_reset\$' "$sql" "reset uses one DO block"
  t_true "reset has one DO block" test "$(grep -c '^DO ' "$SQL_FILE")" = 1
  t_match "current_database\(\)" "$sql" "reset asserts current_database"
  t_match "'axon'" "$sql" "reset asserts the axon database"
  t_match 'pg_catalog\.pg_namespace' "$sql" "reset enumerates pg_namespace"
  t_match 'information_schema' "$sql" "reset excludes information_schema"
  t_match "left\(nspname, 3\) <> 'pg_'" "$sql" "reset excludes literal pg_ prefix"
  t_not_contains "LIKE 'pg_%'" "$sql" "reset never uses unescaped LIKE 'pg_%'"
  t_match "format\('DROP SCHEMA IF EXISTS %I CASCADE'" "$sql" "reset quotes schema names"
  t_match 'CREATE SCHEMA public AUTHORIZATION pg_database_owner' "$sql" "reset recreates public with owner"
  t_match 'GRANT USAGE ON SCHEMA public TO PUBLIC' "$sql" "reset grants public usage"
  t_match 'REVOKE CREATE ON SCHEMA public FROM PUBLIC' "$sql" "reset revokes public create"
  if printf '%s\n' "$sql" | grep -Eiq 'DROP[[:space:]]+DATABASE|CREATE[[:space:]]+DATABASE'; then
    t_fail "reset must never issue database-level DROP or CREATE"
  fi
}

drop_one_statement() {
  local d
  d="$T_TMP/drop-one"
  reset_drop_fake "$d" 'true|development' ''
  t_sandbox
  seed_drop_compose
  check_sql_file
  CASE_LABEL="one statement sent on stdin"
  CASE_RC=0
  CASE_LOG=$(local_log_full)
  CASE_PROMPT=yes
  CASE_CAPTURE=yes
  CASE_ERR=''
  CASE_FORBID=''
  CASE_PATH_HINT=''
  TWIN_STDIN=$'axon\n' AXON_FAKE_DIR="$d" AXON_FAKE_CAPTURE_STDIN=1 twin db drop development
  each_half check_case
  each_half check_sql_file
}

drop_recovery() {
  local d expected
  d="$T_TMP/drop-recovery"
  mkdir -p "$d"
  t_sandbox
  seed_drop_compose

  # Failed stop: no SQL, but start the saved subset.
  reset_drop_fake "$d" 'true|development' $'axon-nginx-app\naxon-server\n'
  printf '1' > "$d/docker.compose.3.exit"
  printf 'stop-failed\n' > "$d/docker.compose.stderr"
  # Compose output must not become part of the exit code.
  printf 'compose-output\n' > "$d/docker.compose.stdout"
  CASE_LABEL="failed stop"
  CASE_RC=1
  CASE_LOG=$(printf '%s\n%s\n%s\n%s' "$(inspect_log)" "$(ps_log)" \
    "$(compose_log stop axon-server axon-nginx-app)" "$(compose_log start axon-server axon-nginx-app)")
  CASE_PROMPT=no
  CASE_CAPTURE=no
  CASE_ERR='failed to stop'
  CASE_FORBID=''
  CASE_PATH_HINT=''
  TWIN_STDIN='' AXON_FAKE_DIR="$d" AXON_FAKE_CAPTURE_STDIN=1 twin db drop development --force
  each_half check_case
  t_not_contains 'axon-web' "$(cat "$(half_log)")" "$HALF failed stop never starts stopped web"

  # Failed reset SQL: recovery restarts the saved subset.
  reset_drop_fake "$d" 'true|development' $'axon-nginx-app\naxon-server\n'
  printf '1' > "$d/docker.exec.exit"
  printf 'reset-boom\n' > "$d/docker.exec.stderr"
  printf 'compose-output\n' > "$d/docker.compose.stdout"
  CASE_LABEL="failed SQL"
  CASE_RC=1
  CASE_LOG=$(printf '%s\n%s\n%s\n%s\n%s\n%s' "$(inspect_log)" "$(ps_log)" \
    "$(compose_log stop axon-server axon-nginx-app)" "$(inspect_log)" "$(sql_log)" \
    "$(compose_log start axon-server axon-nginx-app)")
  CASE_PROMPT=no
  CASE_CAPTURE=yes
  CASE_ERR='reset-boom'
  CASE_FORBID=''
  CASE_PATH_HINT=''
  TWIN_STDIN='' AXON_FAKE_DIR="$d" AXON_FAKE_CAPTURE_STDIN=1 twin db drop development --force
  each_half check_case

  # Failed restart: SQL succeeded, exit is still nonzero and affected services are named.
  reset_drop_fake "$d" 'true|development' $'axon-server\naxon-nginx-app\n'
  rm -f "$d/docker.exec.exit" "$d/docker.exec.stderr"
  printf '1' > "$d/docker.compose.6.exit"
  printf 'start-failed\n' > "$d/docker.compose.stderr"
  CASE_LABEL="failed start"
  CASE_RC=1
  CASE_LOG=$(printf '%s\n%s\n%s\n%s\n%s\n%s' "$(inspect_log)" "$(ps_log)" \
    "$(compose_log stop axon-server axon-nginx-app)" "$(inspect_log)" "$(sql_log)" \
    "$(compose_log start axon-server axon-nginx-app)")
  CASE_PROMPT=no
  CASE_CAPTURE=yes
  CASE_ERR='failed to restart app services.*axon-server.*axon-nginx-app'
  CASE_FORBID=''
  CASE_PATH_HINT=''
  TWIN_STDIN='' AXON_FAKE_DIR="$d" AXON_FAKE_CAPTURE_STDIN=1 twin db drop development --force
  each_half check_case
}

t_case drop_guard_matrix drop_guard_matrix
t_case drop_one_statement drop_one_statement
t_case drop_recovery drop_recovery
t_done
