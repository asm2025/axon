#!/usr/bin/env bash
# Tests for db.{sh,ps1}: routing, guarded local psql and ADMIN_DATABASE_URL.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

PG_SCRIPT='db="$1"; tool="$2"; shift 2; if [ "$tool" = psql ]; then exec psql -X -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$db" "$@"; fi; export PGUSER="$POSTGRES_USER" PGDATABASE="$db"; exec "$tool" "$@"'

half_log() {
  if [ "$HALF" = sh ]; then
    printf '%s' "$SH_LOG"
  else
    printf '%s' "$PS_LOG"
  fi
}

local_inspect_log() {
  printf 'docker\tinspect\t--type\tcontainer\t--format\t{{.State.Running}}|{{index .Config.Labels "axon.env"}}\taxon-postgres'
}

local_exec_log() {
  printf 'docker\texec\t-i\taxon-postgres\tsh\t-c\t%s\tsh\taxon\tpsql' "$PG_SCRIPT"
}

admin_run_log() {
  printf 'docker\trun\t--rm\t-i'
  if [ -n "${E_SSL-}" ]; then
    printf '\t--env\tPGPASSWORD\t--env\tPGSSLMODE'
  else
    printf '\t--env\tPGPASSWORD'
  fi
  printf '\tpostgres:18\tpsql\t-X\t-v\tON_ERROR_STOP=1\t--host=%s' "$E_HOST"
  if [ -n "${E_PORT-}" ]; then
    printf '\t--port=%s' "$E_PORT"
  fi
  printf '\t--username=%s\t--dbname=%s' "$E_USER" "$E_DB"
}

check_help_sections() {
  local out num prev sec
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF help (${a:-no command}): exit"
  prev=0
  for sec in USAGE COMMANDS OPTIONS EXAMPLES 'EXIT CODES' MORE; do
    num=$(printf '%s\n' "$out" | grep -n -x -F -- "$sec" | head -1 | cut -d: -f1)
    if [ -z "$num" ]; then
      t_fail "$HALF help (${a:-no command}): missing section $sec"
    elif [ "$num" -le "$prev" ]; then
      t_fail "$HALF help (${a:-no command}): section $sec out of order"
    else
      prev=$num
    fi
  done
}

check_help_alignment() {
  local columns
  columns=$(tr -d '\r' < "$OUT" | awk '
    /^[A-Z]/ { section = $0; next }
    section != "COMMANDS" && section != "OPTIONS" { next }
    match($0, /[^ ]  +[^ ]/) { print RSTART + RLENGTH - 1; next }
    match($0, /^ +[^ ]/) && RLENGTH > 3 { print RLENGTH }
  ' | sort -u)
  t_eq 27 "$columns" "$HALF help (${a:-no command}): descriptions share one column"
}

help_and_usage() {
  local a ps_norm sh_norm
  t_sandbox
  for a in help -h --help ''; do
    if [ -n "$a" ]; then
      twin db "$a"
    else
      twin db
    fi
    each_half check_help_sections
    each_half check_help_alignment
    if [ "$HAVE_PWSH" = 1 ]; then
      ps_norm=$(sed -e 's#\./db\.ps1#./db.sh#g' \
                    -e 's#-NoStop#--no-stop#g' \
                    -e 's#-Force#--force#g' "$PS_OUT" | tr -s ' ' | tr -d '\r')
      sh_norm=$(tr -s ' ' < "$SH_OUT" | tr -d '\r')
      t_eq "$sh_norm" "$ps_norm" "PowerShell help matches bash (${a:-no command})"
    fi
  done

  twin db psql
  each_half check_missing_env
  twin db psql staging
  each_half check_bad_env
  twin db psql development extra
  each_half check_usage 'unexpected argument'
  twin db psql development --force
  each_half check_usage 'unknown option'
  twin db bogus
  each_half check_usage 'unknown command'
  TWIN_ENV_ADMIN_DATABASE_URL='postgres://u:pw@db.example.com/axon' twin db psql
  each_half check_missing_env
}

check_missing_env() {
  t_eq 2 "$RC" "$HALF missing env exit"
  t_match "psql requires an environment" "$(tr -d '\r' < "$ERR")" "$HALF missing env message"
  t_eq "" "$(cat "$(half_log)")" "$HALF missing env no docker calls"
}

check_bad_env() {
  t_eq 2 "$RC" "$HALF bad env exit"
  t_match "unknown environment" "$(tr -d '\r' < "$ERR")" "$HALF bad env message"
  t_eq "" "$(cat "$(half_log)")" "$HALF bad env no docker calls"
}

check_usage() {
  t_eq 2 "$RC" "$HALF $label exit"
  t_match "$1" "$(tr -d '\r' < "$ERR")" "$HALF $label message"
  t_eq "" "$(cat "$(half_log)")" "$HALF $label no docker calls"
}

local_psql_paths() {
  local d e
  d="$T_TMP/db-local-ok"
  mkdir -p "$d"
  printf 'psql-out\n' > "$d/docker.exec.stdout"
  t_sandbox
  for e in development qa production; do
    printf '%s|%s\n' true "$e" > "$d/docker.inspect.stdout"
    AXON_FAKE_DIR="$d" twin db psql "$e"
    expected_env=$e
    each_half check_local_psql_ok
  done
}

check_local_psql_ok() {
  t_eq 0 "$RC" "$HALF local psql $expected_env exit"
  t_eq "psql-out" "$(tr -d '\r' < "$OUT")" "$HALF local psql $expected_env stdout"
  t_eq "$(printf '%s\n%s' "$(local_inspect_log)" "$(local_exec_log)")" \
       "$(cat "$(half_log)")" "$HALF local psql $expected_env docker log"
}

local_psql_refusals() {
  local d sysbin
  d="$T_TMP/db-local-bad"
  sysbin="$T_TMP/db-local-sysbin"
  mkdir -p "$d"
  twin_sysbin "$sysbin" dirname
  t_sandbox

  printf '1' > "$d/docker.inspect.exit"
  AXON_FAKE_DIR="$d" twin db psql development
  each_half check_local_refused 'container not found'
  rm -f "$d/docker.inspect.exit"

  printf 'false|development\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin db psql development
  each_half check_local_refused 'not running'

  printf 'true|<no value>\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin db psql development
  each_half check_local_refused 'no axon.env label'

  printf 'true|\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin db psql development
  each_half check_local_refused 'no axon.env label'

  printf 'true|qa\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin db psql development
  each_half check_local_refused "belongs to 'qa', not 'development'"

  TWIN_PATH="$sysbin" twin db psql development
  each_half check_missing_docker
}

check_local_refused() {
  t_eq 1 "$RC" "$HALF local refused ($1) exit"
  t_match "$1" "$(tr -d '\r' < "$ERR")" "$HALF local refused ($1) message"
  t_eq "$(local_inspect_log)" "$(cat "$(half_log)")" "$HALF local refused ($1) no exec"
}

check_missing_docker() {
  t_eq 1 "$RC" "$HALF missing docker exit"
  t_match "docker not found" "$(tr -d '\r' < "$ERR")" "$HALF missing docker message"
  t_eq "" "$(cat "$(half_log)")" "$HALF missing docker no tool calls"
}

local_psql_stdin_preserved() {
  local spy
  spy="$T_TMP/psql-stdin-spy"
  cat > "$spy" <<'EOF'
#!/usr/bin/env bash
if [ "${1-}" = inspect ]; then
  cat >/dev/null
  printf 'true|development\n'
else
  cat
fi
EOF
  chmod +x "$spy"
  t_sandbox
  TWIN_STDIN=$'select 1;\n' AXON_FAKE_REAL_DOCKER="$spy" twin db psql development
  each_half check_local_stdin
}

check_local_stdin() {
  t_eq 0 "$RC" "$HALF stdin psql exit"
  t_eq "select 1;" "$(tr -d '\r' < "$OUT")" "$HALF inspect did not consume stdin"
  t_eq "$(printf '%s\n%s' "$(local_inspect_log)" "$(local_exec_log)")" \
       "$(tr -d '\r' < "$(half_log)")" "$HALF stdin psql inspect then exec logged"
}

local_psql_child_failures() {
  local d code
  d="$T_TMP/db-local-exit"
  mkdir -p "$d"
  printf 'true|development\n' > "$d/docker.inspect.stdout"
  printf 'psql-out\n' > "$d/docker.exec.stdout"
  printf 'psql-boom\n' > "$d/docker.exec.stderr"
  t_sandbox
  for code in 2 3 7; do
    printf '%s' "$code" > "$d/docker.exec.exit"
    AXON_FAKE_DIR="$d" twin db psql development
    expected_code=$code
    each_half check_local_child_failure
  done
}

check_local_child_failure() {
  t_eq 1 "$RC" "$HALF psql exit $expected_code maps to 1"
  t_eq "psql-out" "$(tr -d '\r' < "$OUT")" "$HALF psql stdout on child $expected_code"
  t_match "psql-boom" "$(tr -d '\r' < "$ERR")" "$HALF psql stderr on child $expected_code"
  t_eq "$(printf '%s\n%s' "$(local_inspect_log)" "$(local_exec_log)")" \
       "$(cat "$(half_log)")" "$HALF psql child $expected_code docker log"
}

write_admin_spy() {
  local spy=$1
  cat > "$spy" <<'EOF'
#!/usr/bin/env bash
if [ "${PGPASSWORD-}" = "${EXPECT_PW-__NO__}" ]; then
  printf 'PW=match\n'
else
  printf 'PW=mismatch\n'
fi
if [ -z "${EXPECT_SSL-}" ]; then
  if [ "${PGSSLMODE+x}" = x ]; then
    printf 'SSL=unset-expected-but-set\n'
  else
    printf 'SSL=unset\n'
  fi
elif [ "${PGSSLMODE-}" = "${EXPECT_SSL-}" ]; then
  printf 'SSL=match\n'
else
  printf 'SSL=mismatch\n'
fi
printf 'ARGC=%s\n' "$#"
EOF
  chmod +x "$spy"
}

expect_admin_success() {
  local label=$1 url=$2 host=$3 user=$4 db=$5 port=$6 ssl=$7 password=$8 secret=$9
  E_LABEL=$label
  E_HOST=$host
  E_USER=$user
  E_DB=$db
  E_PORT=$port
  E_SSL=$ssl
  E_SECRET=$secret
  E_PASSWORD=$password
  EXPECT_PW="$password" EXPECT_SSL="$ssl" AXON_FAKE_REAL_DOCKER="$T_TMP/admin-spy" \
    TWIN_ENV_ADMIN_DATABASE_URL="$url" twin db psql development
  each_half check_admin_success
}

check_admin_success() {
  local out log
  out=$(tr -d '\r' < "$OUT")
  log=$(tr -d '\r' < "$(half_log)")
  t_eq 0 "$RC" "$HALF admin $E_LABEL exit"
  t_eq "$(admin_run_log)" "$log" "$HALF admin $E_LABEL docker log"
  t_not_contains $'docker\tinspect' "$log" "$HALF admin $E_LABEL never inspects local postgres"
  t_match '^PW=match$' "$out" "$HALF admin $E_LABEL password passed by environment"
  if [ -n "$E_SSL" ]; then
    t_match '^SSL=match$' "$out" "$HALF admin $E_LABEL sslmode passed by environment"
  else
    t_match '^SSL=unset$' "$out" "$HALF admin $E_LABEL no inherited PGSSLMODE"
  fi
  t_not_contains "$E_SECRET" "$out" "$HALF admin $E_LABEL stdout has no password"
  t_not_contains "$E_SECRET" "$(cat "$ERR")" "$HALF admin $E_LABEL stderr has no password"
  t_not_contains "$E_SECRET" "$log" "$HALF admin $E_LABEL log has no password"
}

admin_psql_valid_targets() {
  local d v url
  d="$T_TMP/admin-ok-dir"
  mkdir -p "$d"
  write_admin_spy "$T_TMP/admin-spy"
  t_sandbox

  expect_admin_success basic \
    'postgres://u:pw-marker@db.example.com/axon' \
    'db.example.com' 'u' 'axon' '' '' 'pw-marker' 'pw-marker'

  expect_admin_success percent \
    'postgresql://user%40name:p%3Ass%40word@db.example.com:5433/axon' \
    'db.example.com' 'user@name' 'axon' '5433' '' 'p:ss@word' 'p:ss@word'

  expect_admin_success encoded-db \
    'postgres://u:pw-marker@db.example.com:5433/ax%6fn' \
    'db.example.com' 'u' 'axon' '5433' '' 'pw-marker' 'pw-marker'

  expect_admin_success leading-hyphen-user \
    'postgres://-svc:pw-marker@db.example.com/axon' \
    'db.example.com' '-svc' 'axon' '' '' 'pw-marker' 'pw-marker'

  expect_admin_success bracketed-ipv6 \
    'postgres://u:pw-marker@[2001:db8::1]:5433/axon' \
    '2001:db8::1' 'u' 'axon' '5433' '' 'pw-marker' 'pw-marker'

  for v in disable allow prefer require verify-ca verify-full; do
    url="postgres://u:pw-marker@db.example.com/axon?sslmode=$v"
    expect_admin_success "sslmode-$v" "$url" \
      'db.example.com' 'u' 'axon' '' "$v" 'pw-marker' 'pw-marker'
  done

  printf 'admin-out\n' > "$d/docker.run.stdout"
  AXON_FAKE_DIR="$d" TWIN_ENV_ADMIN_DATABASE_URL='postgres://u:pw-marker@db.example.com/axon' \
    twin db psql development
  E_HOST='db.example.com'; E_USER='u'; E_DB='axon'; E_PORT=''; E_SSL=''
  each_half check_admin_fake_output
}

check_admin_fake_output() {
  t_eq 0 "$RC" "$HALF admin fake run exit"
  t_eq "admin-out" "$(tr -d '\r' < "$OUT")" "$HALF admin fake run stdout"
  t_eq "$(admin_run_log)" "$(cat "$(half_log)")" "$HALF admin fake run log"
}

expect_admin_reject() {
  local label=$1 pattern=$2 url=$3
  REJECT_LABEL=$label
  REJECT_PATTERN=$pattern
  TWIN_ENV_ADMIN_DATABASE_URL="$url" twin db psql development
  each_half check_admin_rejected
}

check_admin_rejected() {
  local out err log
  out=$(tr -d '\r' < "$OUT")
  err=$(tr -d '\r' < "$ERR")
  log=$(cat "$(half_log)")
  t_eq 1 "$RC" "$HALF admin reject $REJECT_LABEL exit"
  t_eq "" "$out" "$HALF admin reject $REJECT_LABEL stdout empty"
  t_match "$REJECT_PATTERN" "$err" "$HALF admin reject $REJECT_LABEL message"
  t_eq "" "$log" "$HALF admin reject $REJECT_LABEL no tool calls"
  t_not_contains "$REJECT_SECRET" "$err" "$HALF admin reject $REJECT_LABEL stderr hides input"
  t_not_contains "$REJECT_SECRET" "$out" "$HALF admin reject $REJECT_LABEL stdout hides input"
}

admin_url_rejections() {
  local long
  long=$(printf 'a%.0s' $(seq 1 64))
  REJECT_SECRET='S3CRET-MARKER'
  t_sandbox

  expect_admin_reject empty 'empty' ""
  expect_admin_reject malformed 'postgres:// or postgresql://' 'not-a-url'
  expect_admin_reject http-scheme 'postgres:// or postgresql://' 'http://u:S3CRET-MARKER@db.example.com/axon'
  expect_admin_reject no-password 'no password' 'postgres://user@db.example.com/axon'
  expect_admin_reject empty-password 'empty password' 'postgres://user:@db.example.com/axon'
  expect_admin_reject empty-username 'empty username' 'postgres://:S3CRET-MARKER@db.example.com/axon'
  expect_admin_reject no-database 'no database name' 'postgres://u:S3CRET-MARKER@db.example.com/'
  expect_admin_reject no-path 'malformed' 'postgres://u:S3CRET-MARKER@db.example.com'
  expect_admin_reject extra-path 'one database path segment' 'postgres://u:S3CRET-MARKER@db.example.com/axon/extra'
  expect_admin_reject missing-userinfo 'missing user credentials' 'postgres://db.example.com/axon'
  expect_admin_reject empty-host 'no host' 'postgres://u:S3CRET-MARKER@/axon'
  expect_admin_reject trailing-colon-port 'invalid port' 'postgres://u:S3CRET-MARKER@db.example.com:/axon'
  expect_admin_reject port-zero 'invalid port' 'postgres://u:S3CRET-MARKER@db.example.com:0/axon'
  expect_admin_reject port-too-large 'invalid port' 'postgres://u:S3CRET-MARKER@db.example.com:65536/axon'
  expect_admin_reject port-bad 'invalid port' 'postgres://u:S3CRET-MARKER@db.example.com:abc/axon'
  expect_admin_reject encoded-nul 'percent-encoded control' 'postgres://u:S3CRET%00-MARKER@db.example.com/axon'
  expect_admin_reject encoded-c0 'percent-encoded control' 'postgres://u:S3CRET%1f-MARKER@db.example.com/axon'
  expect_admin_reject encoded-del 'percent-encoded control' 'postgres://u:S3CRET%7F-MARKER@db.example.com/axon'
  expect_admin_reject encoded-newline 'percent-encoded control' 'postgres://u:S3CRET%0A-MARKER@db.example.com/axon'
  expect_admin_reject malformed-escape 'malformed percent escape' 'postgres://u:S3CRET-MARKER%2@db.example.com/axon'
  expect_admin_reject malformed-escape-hex 'malformed percent escape' 'postgres://u:S3CRET-MARKER%GG@db.example.com/axon'
  expect_admin_reject trailing-percent 'malformed percent escape' 'postgres://u:S3CRET-MARKER%@db.example.com/axon'
  expect_admin_reject host-equals 'invalid host' 'postgres://u:S3CRET-MARKER@host=evil/axon'
  expect_admin_reject host-underscore-sign 'invalid host' 'postgres://u:S3CRET-MARKER@db.example.com=evil/axon'
  expect_admin_reject db-equals 'invalid database name' 'postgres://u:S3CRET-MARKER@db.example.com/ax=on'
  expect_admin_reject db-leading-hyphen 'invalid database name' 'postgres://u:S3CRET-MARKER@db.example.com/-axon'
  expect_admin_reject db-space 'invalid database name' 'postgres://u:S3CRET-MARKER@db.example.com/ax%20on'
  expect_admin_reject db-too-long 'invalid database name' "postgres://u:S3CRET-MARKER@db.example.com/$long"
  expect_admin_reject db-reserved-postgres 'reserved database' 'postgres://u:S3CRET-MARKER@db.example.com/postgres'
  expect_admin_reject db-reserved-mixed 'reserved database' 'postgres://u:S3CRET-MARKER@db.example.com/Postgres'
  expect_admin_reject db-reserved-encoded 'reserved database' 'postgres://u:S3CRET-MARKER@db.example.com/%70ostgres'
  expect_admin_reject db-reserved-zitadel 'reserved database' 'postgres://u:S3CRET-MARKER@db.example.com/ZITADEL'
  expect_admin_reject db-reserved-template 'reserved database' 'postgres://u:S3CRET-MARKER@db.example.com/Template1'
  expect_admin_reject query-unsupported 'unsupported' 'postgres://u:S3CRET-MARKER@db.example.com/axon?connect_timeout=5'
  expect_admin_reject query-bad-sslmode 'sslmode' 'postgres://u:S3CRET-MARKER@db.example.com/axon?sslmode=bogus'
  expect_admin_reject query-empty-sslmode 'sslmode' 'postgres://u:S3CRET-MARKER@db.example.com/axon?sslmode='
  expect_admin_reject query-empty 'unsupported' 'postgres://u:S3CRET-MARKER@db.example.com/axon?'
  expect_admin_reject query-duplicate 'unsupported' 'postgres://u:S3CRET-MARKER@db.example.com/axon?sslmode=require&sslmode=disable'
  expect_admin_reject query-multiple-q 'malformed' 'postgres://u:S3CRET-MARKER@db.example.com/axon?sslmode=require?x'
  expect_admin_reject fragment 'malformed' 'postgres://u:S3CRET-MARKER@db.example.com/axon#frag'
  expect_admin_reject ambiguous-at 'ambiguous' 'postgres://u:S3CRET-MARKER@host@evil/axon'
  expect_admin_reject whitespace 'whitespace or control' 'postgres://u:S3CRET-MARKER@db.example.com/ axios'
  expect_admin_reject two-targets 'whitespace or control' 'postgres://u:S3CRET-MARKER@a/axon postgres://u:p@b/axon'
  expect_admin_reject control-char 'whitespace or control' $'postgres://u:S3CRET-MARKER@db.example.com/axon\n'
}

expect_admin_host_reject() {
  local label=$1 url=$2
  REJECT_LABEL=$label
  TWIN_ENV_ADMIN_DATABASE_URL="$url" twin db psql development
  each_half check_admin_host_rejected
}

check_admin_host_rejected() {
  local err log
  err=$(tr -d '\r' < "$ERR")
  log=$(cat "$(half_log)")
  t_eq 1 "$RC" "$HALF admin host reject $REJECT_LABEL exit"
  t_match 'host.docker.internal' "$err" "$HALF admin host reject $REJECT_LABEL Docker Desktop hint"
  t_match 'container can reach' "$err" "$HALF admin host reject $REJECT_LABEL reachable hint"
  t_eq "" "$log" "$HALF admin host reject $REJECT_LABEL no tool calls"
  t_not_contains 'S3CRET-MARKER' "$err" "$HALF admin host reject $REJECT_LABEL hides input"
}

admin_host_rejections() {
  REJECT_SECRET='S3CRET-MARKER'
  t_sandbox
  expect_admin_host_reject localhost 'postgres://u:S3CRET-MARKER@localhost/axon'
  expect_admin_host_reject localhost-upper 'postgres://u:S3CRET-MARKER@LOCALHOST/axon'
  expect_admin_host_reject localhost-dot 'postgres://u:S3CRET-MARKER@localhost./axon'
  expect_admin_host_reject v4-loopback 'postgres://u:S3CRET-MARKER@127.0.0.1/axon'
  expect_admin_host_reject v4-loopback-other 'postgres://u:S3CRET-MARKER@127.9.8.7:5433/axon'
  expect_admin_host_reject v4-loopback-zero 'postgres://u:S3CRET-MARKER@127.0.0.0/axon'
  expect_admin_host_reject v6-loopback 'postgres://u:S3CRET-MARKER@[::1]/axon'
  expect_admin_host_reject v6-loopback-expanded 'postgres://u:S3CRET-MARKER@[0:0:0:0:0:0:0:1]/axon'
  expect_admin_host_reject v6-mapped-loopback 'postgres://u:S3CRET-MARKER@[::ffff:127.0.0.1]/axon'
  expect_admin_host_reject v6-mapped-loopback-upper 'postgres://u:S3CRET-MARKER@[::FFFF:127.0.0.1]/axon'
  expect_admin_host_reject v4-unspecified 'postgres://u:S3CRET-MARKER@0.0.0.0/axon'
  expect_admin_host_reject v6-unspecified 'postgres://u:S3CRET-MARKER@[::]/axon'
  expect_admin_host_reject v6-unspecified-expanded 'postgres://u:S3CRET-MARKER@[0:0:0:0:0:0:0:0]/axon'
}

admin_psql_child_failures() {
  local d code
  d="$T_TMP/admin-fail"
  mkdir -p "$d"
  printf 'partial\n' > "$d/docker.run.stdout"
  printf 'admin-boom\n' > "$d/docker.run.stderr"
  E_HOST='db.example.com'; E_USER='u'; E_DB='axon'; E_PORT=''; E_SSL=''
  t_sandbox
  for code in 2 3; do
    printf '%s' "$code" > "$d/docker.run.exit"
    AXON_FAKE_DIR="$d" TWIN_ENV_ADMIN_DATABASE_URL='postgres://u:pw@db.example.com/axon' \
      twin db psql development
    expected_code=$code
    each_half check_admin_child_failure
  done
}

check_admin_child_failure() {
  t_eq 1 "$RC" "$HALF admin child $expected_code maps to 1"
  t_eq "partial" "$(tr -d '\r' < "$OUT")" "$HALF admin child $expected_code stdout"
  t_match "admin-boom" "$(tr -d '\r' < "$ERR")" "$HALF admin child $expected_code stderr"
  t_eq "$(admin_run_log)" "$(cat "$(half_log)")" "$HALF admin child $expected_code docker log"
}

t_case help_and_usage help_and_usage
t_case local_psql_paths local_psql_paths
t_case local_psql_refusals local_psql_refusals
t_case local_psql_stdin_preserved local_psql_stdin_preserved
t_case local_psql_child_failures local_psql_child_failures
t_case admin_psql_valid_targets admin_psql_valid_targets
t_case admin_url_rejections admin_url_rejections
t_case admin_host_rejections admin_host_rejections
t_case admin_psql_child_failures admin_psql_child_failures
t_done
