#!/usr/bin/env bash
# Tests for db.{sh,ps1} test and prepare: Cargo forwarding, scratch databases and secrets.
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

port_log() {
  printf 'docker\tport\taxon-postgres\t5432/tcp'
}

local_psql_log() {
  local db=$1
  shift
  printf 'docker\texec\t-i\taxon-postgres\tsh\t-c\t%s\tsh\t%s\tpsql' "$PG_SCRIPT" "$db"
  local a
  for a in "$@"; do
    printf '\t%s' "$a"
  done
}

sqlx_migrate_log() {
  printf 'sqlx\tmigrate\trun\t--source\tcrates/data/migrations'
}

cargo_prepare_log() {
  printf 'cargo\tsqlx\tprepare\t--workspace'
}

seed_config_url() {
  local url=$1
  mkdir -p "$SEED/backend/config"
  printf '[decoy]\nurl = "postgres://localhost:5999/decoy"\n\n[database]\nurl = "%s"\n' "$url" \
    > "$SEED/backend/config/development.toml"
}

seed_config_crlf() {
  local url=$1
  mkdir -p "$SEED/backend/config"
  printf '[decoy]\r\nurl = "postgres://localhost:5999/decoy"\r\n\r\n[database]\r\nurl = "%s"\r\n' "$url" \
    > "$SEED/backend/config/development.toml"
}

seed_vault() {
  local user=$1 pass=$2
  mkdir -p "$SEED/!ref/vault/development"
  printf 'POSTGRES_USER=%s\nPOSTGRES_PASSWORD=%s\n' "$user" "$pass" \
    > "$SEED/!ref/vault/development/postgres.env"
}

write_env_spy() {
  local spy=$1
  cat > "$spy" <<'EOF'
#!/usr/bin/env bash
rc=0
if [ -n "${EXPECT_DATABASE_URL+x}" ]; then
  if [ "${DATABASE_URL-}" = "$EXPECT_DATABASE_URL" ]; then
    printf 'URL=ok\n'
  else
    printf 'URL=fail\n'
    rc=1
  fi
fi
if [ -n "${EXPECT_SQLX_OFFLINE+x}" ]; then
  check=1
  if [ -n "${EXPECT_SQLX_WHEN_ARG-}" ] && [ "${1-}" != "$EXPECT_SQLX_WHEN_ARG" ]; then
    check=0
  fi
  if [ "$check" = 1 ]; then
    if [ "${SQLX_OFFLINE-}" = "$EXPECT_SQLX_OFFLINE" ]; then
      printf 'SQLX=ok\n'
    else
      printf 'SQLX=fail\n'
      rc=1
    fi
  fi
fi
if [ -n "${EXPECT_BACKEND_CWD-}" ]; then
  if [ -d "$TWIN_SANDBOX_ROOT/backend" ] &&
    [ "$(pwd -P)" = "$(cd "$TWIN_SANDBOX_ROOT/backend" && pwd -P)" ]; then
    printf 'CWD=ok\n'
  else
    printf 'CWD=fail\n'
    rc=1
  fi
fi
if [ -n "${SPY_EXIT-}" ]; then
  rc=$SPY_EXIT
fi
exit "$rc"
EOF
  chmod +x "$spy"
}

make_prepare_fake() {
  local d=$1 inspect=${2:-true|development} port=${3:-127.0.0.1:5433}
  mkdir -p "$d"
  rm -f "$d"/*
  printf '%s\n' "$inspect" > "$d/docker.inspect.stdout"
  printf '%s\n' "$port" > "$d/docker.port.stdout"
}

check_forward_case() {
  local out log err
  out=$(tr -d '\r' < "$OUT")
  log=$(cat "$(half_log)")
  err=$(tr -d '\r' < "$ERR")
  t_eq 0 "$RC" "$HALF $FORWARD_LABEL exit"
  t_eq "$FORWARD_LOG" "$log" "$HALF $FORWARD_LABEL cargo log"
  t_not_contains 'postgres://' "$log" "$HALF $FORWARD_LABEL never passes the URL"
  t_match '^URL=ok$' "$out" "$HALF $FORWARD_LABEL synthetic URL matches"
  t_match '^CWD=ok$' "$out" "$HALF $FORWARD_LABEL cargo runs in backend"
  t_match '^SQLX=ok$' "$out" "$HALF $FORWARD_LABEL SQLX_OFFLINE is true"
  t_not_contains 'fail' "$out" "$HALF $FORWARD_LABEL spy passed"
  t_eq "" "$err" "$HALF $FORWARD_LABEL stderr"
  t_not_contains 'synthetic-pass' "$out" "$HALF $FORWARD_LABEL stdout hides password"
  t_not_contains 'synthetic-pass' "$err" "$HALF $FORWARD_LABEL stderr hides password"
  t_not_contains 'synthetic-pass' "$log" "$HALF $FORWARD_LABEL log hides password"
}

run_forward_case() {
  local label=$1 expected_log=$2
  shift 2
  FORWARD_LABEL=$label
  FORWARD_LOG=$expected_log
  AXON_FAKE_REAL_CARGO="$T_TMP/env-spy" \
    EXPECT_DATABASE_URL='postgres://postgres:synthetic-pass@127.0.0.1:5433/axon' \
    EXPECT_SQLX_OFFLINE=true EXPECT_SQLX_WHEN_ARG=test EXPECT_BACKEND_CWD=1 \
    TWIN_ENV_DATABASE_URL='postgres://caller:leak@db.example.com/leak' \
    TWIN_ENV_SQLX_OFFLINE=false \
    twin db test "$@"
  each_half check_forward_case
}

test_forwards_verbatim() {
  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  seed_vault 'postgres' 'synthetic-pass'
  write_env_spy "$T_TMP/env-spy"

  run_forward_case "single package" "$(printf 'cargo\ttest\t-p\taxon-data')" -p axon-data
  run_forward_case "flags and spaces" "$(printf 'cargo\ttest\t--no-fail-fast\t-v')" --no-fail-fast -v
  run_forward_case "separator and spaces" \
    "$(printf 'cargo\ttest\t--workspace\t--\ttwo words\t--nocapture')" \
    --workspace -- 'two words' --nocapture
  run_forward_case "cargo help" "$(printf 'cargo\ttest\t--help')" --help

  # CRLF and a credential-free loopback URL with a different port.
  t_sandbox
  seed_config_crlf 'postgres://localhost:5444/axon'
  seed_vault 'postgres' 'synthetic-pass'
  write_env_spy "$T_TMP/env-spy-crlf"
  FORWARD_LABEL='crlf config'
  FORWARD_LOG=$(printf 'cargo\ttest\t-p\taxon-data')
  FORWARD_URL='postgres://postgres:synthetic-pass@127.0.0.1:5444/axon'
  AXON_FAKE_REAL_CARGO="$T_TMP/env-spy-crlf" \
    EXPECT_DATABASE_URL="$FORWARD_URL" EXPECT_SQLX_OFFLINE=true \
    EXPECT_SQLX_WHEN_ARG=test EXPECT_BACKEND_CWD=1 \
    twin db test -p axon-data
  check_forward_crlf
}

check_forward_crlf() {
  local out log
  out=$(tr -d '\r' < "$OUT")
  log=$(cat "$(half_log)")
  t_eq 0 "$RC" "$HALF config CRLF exit"
  t_eq "$(printf 'cargo\ttest\t-p\taxon-data')" "$log" "$HALF config CRLF cargo log"
  t_match '^URL=ok$' "$out" "$HALF config CRLF URL uses the configured port"
  t_match '^CWD=ok$' "$out" "$HALF config CRLF cwd"
  t_match '^SQLX=ok$' "$out" "$HALF config CRLF offline"
}

run_ps_session() {
  local expression=$1
  local native_sb
  native_sb=$(twin_native_path "$SB_PS")
  rm -rf "$T_TMP/fake-state-ps-session"
  mkdir -p "$T_TMP/fake-state-ps-session"
  : > "$PS_OUT"
  : > "$PS_ERR"
  : > "$PS_LOG"
  (
    cd "$T_TMP/cwd" || exit 90
    unset DATABASE_URL SQLX_OFFLINE
    unset AXON_7Z AXON_DOCKER AXON_ENV AXON_OPENSSL AXON_CERT_DIR AXON_OS AXON_SUDO
    export PATH="$REPO/tests/scripts/fakes:$PATH"
    export AXON_TEST_BASH="$AXON_TEST_BASH"
    export AXON_FAKE_LOG="$PS_LOG"
    export AXON_FAKE_STATE="$T_TMP/fake-state-ps-session"
    export TWIN_SANDBOX_ROOT="$SB_PS"
    export AXON_FAKE_REAL_CARGO="$T_TMP/env-spy"
    export EXPECT_DATABASE_URL='postgres://postgres:synthetic-pass@127.0.0.1:5433/axon'
    export EXPECT_SQLX_OFFLINE=true
    export EXPECT_SQLX_WHEN_ARG=test
    export EXPECT_BACKEND_CWD=1
    MSYS2_ARG_CONV_EXCL='*' MSYS2_ENV_CONV_EXCL='*' \
      "$TWIN_PWSH_BIN" -NoProfile -NonInteractive -Command \
      "Set-Location -LiteralPath '$native_sb'; & './db.ps1' $expression; exit \$LASTEXITCODE"
  ) < /dev/null > "$PS_OUT" 2> "$PS_ERR"
  PS_RC=$?
}

test_forwards_in_session() {
  local out log err
  if [ "$HAVE_PWSH" = 0 ]; then
    return 0
  fi
  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  seed_vault 'postgres' 'synthetic-pass'
  write_env_spy "$T_TMP/env-spy"
  twin db help

  run_ps_session 'test -p axon-data'
  check_ps_session 'single package' 'cargo	test	-p	axon-data'

  run_ps_session 'test --no-fail-fast -v'
  check_ps_session 'flags and spaces' 'cargo	test	--no-fail-fast	-v'

  run_ps_session "test --workspace '--' 'two words' --nocapture"
  check_ps_session 'separator and spaces' 'cargo	test	--workspace	--	two words	--nocapture'
}

check_ps_session() {
  local label=$1 expected=$2 out err
  out=$(tr -d '\r' < "$PS_OUT")
  err=$(tr -d '\r' < "$PS_ERR")
  t_eq 0 "$PS_RC" "ps session $label exit"
  t_eq "$expected" "$(cat "$PS_LOG")" "ps session $label cargo log"
  t_match '^URL=ok$' "$out" "ps session $label URL"
  t_match '^CWD=ok$' "$out" "ps session $label cwd"
  t_match '^SQLX=ok$' "$out" "ps session $label offline"
  t_not_contains 'fail' "$out" "ps session $label spy passed"
  t_eq "" "$err" "ps session $label stderr"
}

check_prepare_scratch() {
  local log out err expected
  log=$(cat "$(half_log)")
  out=$(tr -d '\r' < "$OUT")
  err=$(tr -d '\r' < "$ERR")
  expected=$(printf '%s\n%s\n%s\n%s\n%s\n%s' \
    "$(inspect_log)" "$(port_log)" \
    "$(local_psql_log postgres -c 'CREATE DATABASE axon_prepare')" \
    "$(sqlx_migrate_log)" "$(cargo_prepare_log)" \
    "$(local_psql_log postgres -c 'DROP DATABASE IF EXISTS axon_prepare WITH (FORCE);')")
  t_eq 0 "$RC" "$HALF prepare success exit"
  t_eq "$expected" "$log" "$HALF prepare success tool log"
  t_match '^URL=ok$' "$out" "$HALF prepare scratch URL"
  t_match '^CWD=ok$' "$out" "$HALF prepare backend cwd"
  t_match '^SQLX=ok$' "$out" "$HALF prepare SQLX_OFFLINE=false"
  t_not_contains 'fail' "$out" "$HALF prepare spy passed"
  t_eq "" "$err" "$HALF prepare success stderr"
  t_not_contains 'postgres://' "$log" "$HALF prepare never passes URL on a command line"
  t_not_contains 'user%20name' "$out" "$HALF prepare stdout hides username"
  t_not_contains 'p%3Aa' "$log" "$HALF prepare log hides password"
}

prepare_uses_scratch() {
  local d u p url
  d="$T_TMP/prepare-ok"
  t_sandbox
  seed_config_url 'postgres://localhost:5444/axon'
  seed_vault 'user name@x:y/z' 'p:a@s/s?w#d%1&2+3=4'
  write_env_spy "$T_TMP/prepare-spy"
  make_prepare_fake "$d" 'true|development' '127.0.0.1:5444'
  u='user%20name%40x%3Ay%2Fz'
  p='p%3Aa%40s%2Fs%3Fw%23d%251%262%2B3%3D4'
  url="postgres://$u:$p@127.0.0.1:5444/axon_prepare"
  AXON_FAKE_DIR="$d" AXON_FAKE_REAL_SQLX="$T_TMP/prepare-spy" \
    AXON_FAKE_REAL_CARGO="$T_TMP/prepare-spy" \
    EXPECT_DATABASE_URL="$url" EXPECT_SQLX_OFFLINE=false \
    EXPECT_SQLX_WHEN_ARG=sqlx EXPECT_BACKEND_CWD=1 \
    twin db prepare
  each_half check_prepare_scratch
}

check_prepare_failure() {
  local log err
  log=$(cat "$(half_log)")
  err=$(tr -d '\r' < "$ERR")
  t_eq 1 "$RC" "$HALF $PREP_LABEL exit"
  t_eq "$PREP_LOG" "$log" "$HALF $PREP_LABEL tool log"
  t_match "$PREP_ERR" "$err" "$HALF $PREP_LABEL stderr"
}

prepare_cleans_up() {
  local d
  d="$T_TMP/prepare-clean"

  # Existing scratch database: collision is not reused or dropped.
  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  seed_vault 'postgres' 'synthetic-pass'
  make_prepare_fake "$d"
  printf '1' > "$d/docker.exec.3.exit"
  printf 'ERROR: database "axon_prepare" already exists\n' > "$d/docker.exec.3.stderr"
  PREP_LABEL='collision'
  PREP_LOG=$(printf '%s\n%s\n%s' "$(inspect_log)" "$(port_log)" \
    "$(local_psql_log postgres -c 'CREATE DATABASE axon_prepare')")
  PREP_ERR='another prepare may be running.*killed'
  AXON_FAKE_DIR="$d" twin db prepare
  each_half check_prepare_failure
  each_half check_collision_hint

  # Scratch creation fails for another reason.
  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  seed_vault 'postgres' 'synthetic-pass'
  make_prepare_fake "$d"
  printf '1' > "$d/docker.exec.3.exit"
  printf 'permission denied for database\n' > "$d/docker.exec.3.stderr"
  PREP_LABEL='creation failure'
  PREP_LOG=$(printf '%s\n%s\n%s' "$(inspect_log)" "$(port_log)" \
    "$(local_psql_log postgres -c 'CREATE DATABASE axon_prepare')")
  PREP_ERR='permission denied'
  AXON_FAKE_DIR="$d" twin db prepare
  each_half check_prepare_failure

  # Changed development port does not match the container's published port.
  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  seed_vault 'postgres' 'synthetic-pass'
  make_prepare_fake "$d" 'true|development' '127.0.0.1:54330'
  PREP_LABEL='port mismatch'
  PREP_LOG=$(printf '%s\n%s' "$(inspect_log)" "$(port_log)")
  PREP_ERR='5433'
  AXON_FAKE_DIR="$d" twin db prepare
  each_half check_prepare_failure

  # Failed migration cleans up the scratch database and skips cargo.
  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  seed_vault 'postgres' 'synthetic-pass'
  make_prepare_fake "$d"
  printf '1' > "$d/sqlx.migrate.exit"
  printf 'migrate-boom\n' > "$d/sqlx.migrate.stderr"
  PREP_LABEL='migration failure'
  PREP_LOG=$(printf '%s\n%s\n%s\n%s\n%s' "$(inspect_log)" "$(port_log)" \
    "$(local_psql_log postgres -c 'CREATE DATABASE axon_prepare')" \
    "$(sqlx_migrate_log)" \
    "$(local_psql_log postgres -c 'DROP DATABASE IF EXISTS axon_prepare WITH (FORCE);')")
  PREP_ERR='migrate-boom'
  AXON_FAKE_DIR="$d" twin db prepare
  each_half check_prepare_failure
  each_half check_no_cargo_called

  # Failed cargo sqlx prepare still drops the scratch database.
  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  seed_vault 'postgres' 'synthetic-pass'
  make_prepare_fake "$d"
  printf '1' > "$d/cargo.sqlx.exit"
  printf 'prepare-boom\n' > "$d/cargo.sqlx.stderr"
  PREP_LABEL='prepare failure'
  PREP_LOG=$(printf '%s\n%s\n%s\n%s\n%s\n%s' "$(inspect_log)" "$(port_log)" \
    "$(local_psql_log postgres -c 'CREATE DATABASE axon_prepare')" \
    "$(sqlx_migrate_log)" "$(cargo_prepare_log)" \
    "$(local_psql_log postgres -c 'DROP DATABASE IF EXISTS axon_prepare WITH (FORCE);')")
  PREP_ERR='prepare-boom'
  AXON_FAKE_DIR="$d" twin db prepare
  each_half check_prepare_failure

  # Failed cleanup is reported even when the build succeeded.
  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  seed_vault 'postgres' 'synthetic-pass'
  make_prepare_fake "$d"
  printf '1' > "$d/docker.exec.4.exit"
  printf 'cleanup-boom\n' > "$d/docker.exec.4.stderr"
  PREP_LABEL='cleanup failure'
  PREP_LOG=$(printf '%s\n%s\n%s\n%s\n%s\n%s' "$(inspect_log)" "$(port_log)" \
    "$(local_psql_log postgres -c 'CREATE DATABASE axon_prepare')" \
    "$(sqlx_migrate_log)" "$(cargo_prepare_log)" \
    "$(local_psql_log postgres -c 'DROP DATABASE IF EXISTS axon_prepare WITH (FORCE);')")
  PREP_ERR='failed to drop the scratch database.*cleanup-boom'
  AXON_FAKE_DIR="$d" twin db prepare
  each_half check_prepare_failure
}

check_collision_hint() {
  local err hint
  err=$(tr -d '\r' < "$ERR")
  if [ "$HALF" = sh ]; then
    hint='./db.sh'
  else
    hint='./db.ps1'
  fi
  t_match "$hint psql development" "$err" "$HALF collision hint names psql"
  t_match 'DROP DATABASE axon_prepare;' "$err" "$HALF collision hint names drop"
  t_not_contains 'WITH (FORCE)' "$err" "$HALF collision hint has no forced drop"
}

check_no_cargo_called() {
  if grep -q '^cargo	' "$(half_log)"; then
    t_fail "$HALF migration failure must not run cargo"
  fi
}

check_missing_result() {
  local err out log
  err=$(tr -d '\r' < "$ERR")
  out=$(tr -d '\r' < "$OUT")
  log=$(cat "$(half_log)")
  t_eq 1 "$RC" "$HALF $MISSING_LABEL $MISSING_CMD exit"
  t_match "$MISSING_ERR" "$err" "$HALF $MISSING_LABEL $MISSING_CMD message"
  t_eq "" "$out" "$HALF $MISSING_LABEL $MISSING_CMD stdout"
  t_eq "" "$log" "$HALF $MISSING_LABEL $MISSING_CMD no tool calls"
  if [ -n "${MISSING_FORBID-}" ]; then
    t_not_contains "$MISSING_FORBID" "$err" "$HALF $MISSING_LABEL hides $MISSING_FORBID"
    t_not_contains "$MISSING_FORBID" "$out" "$HALF $MISSING_LABEL stdout hides $MISSING_FORBID"
  fi
}

run_missing_case() {
  local label=$1 cmd=$2 regex=$3 forbid=${4-}
  MISSING_LABEL=$label
  MISSING_CMD=$cmd
  MISSING_ERR=$regex
  MISSING_FORBID=$forbid
  AXON_FAKE_DIR="$T_TMP/missing-fake" twin db "$cmd"
  each_half check_missing_result
}

missing_config_and_secrets() {
  local d
  d="$T_TMP/missing-fake"
  mkdir -p "$d"
  printf 'true|development\n' > "$d/docker.inspect.stdout"
  printf '127.0.0.1:5433\n' > "$d/docker.port.stdout"

  # Missing config file.
  t_sandbox
  seed_vault 'postgres' 'synthetic-pass'
  run_missing_case "missing config" test 'development config not found'
  run_missing_case "missing config" prepare 'development config not found'

  # Missing secrets file.
  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  run_missing_case "missing vault file" test 'postgres.env|vault file not found'
  run_missing_case "missing vault file" prepare 'postgres.env|vault file not found'

  # Missing and empty secret keys.
  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  mkdir -p "$SEED/!ref/vault/development"
  printf 'POSTGRES_PASSWORD=secret-marker\n' > "$SEED/!ref/vault/development/postgres.env"
  run_missing_case "missing user" test 'POSTGRES_USER' 'secret-marker'
  run_missing_case "missing user" prepare 'POSTGRES_USER' 'secret-marker'

  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  mkdir -p "$SEED/!ref/vault/development"
  printf 'POSTGRES_USER=postgres\n' > "$SEED/!ref/vault/development/postgres.env"
  run_missing_case "missing password" test 'POSTGRES_PASSWORD'
  run_missing_case "missing password" prepare 'POSTGRES_PASSWORD'

  t_sandbox
  seed_config_url 'postgres://localhost:5433/axon'
  mkdir -p "$SEED/!ref/vault/development"
  printf 'POSTGRES_USER=postgres\nPOSTGRES_PASSWORD=\n' > "$SEED/!ref/vault/development/postgres.env"
  run_missing_case "empty password" test 'empty'
  run_missing_case "empty password" prepare 'empty'

  # Embedded credentials in the config URL are rejected without echoing them.
  t_sandbox
  seed_config_url 'postgres://user:pw-secret@localhost:5433/axon'
  seed_vault 'postgres' 'synthetic-pass'
  run_missing_case "embedded credentials" test 'credentials' 'pw-secret'
  run_missing_case "embedded credentials" prepare 'credentials' 'pw-secret'

  # Non-loopback endpoint is rejected.
  t_sandbox
  seed_config_url 'postgres://db.example.com:5433/axon'
  seed_vault 'postgres' 'synthetic-pass'
  run_missing_case "non-loopback" test 'loopback'
  run_missing_case "non-loopback" prepare 'loopback'

  # Missing [database] section.
  t_sandbox
  mkdir -p "$SEED/backend/config"
  printf '[decoy]\nurl = "postgres://localhost:5999/decoy"\n' > "$SEED/backend/config/development.toml"
  seed_vault 'postgres' 'synthetic-pass'
  run_missing_case "missing database section" test 'database'
  run_missing_case "missing database section" prepare 'database'
}

t_case test_forwards_verbatim test_forwards_verbatim
t_case test_forwards_in_session test_forwards_in_session
t_case prepare_uses_scratch prepare_uses_scratch
t_case prepare_cleans_up prepare_cleans_up
t_case missing_config_and_secrets missing_config_and_secrets
t_done
