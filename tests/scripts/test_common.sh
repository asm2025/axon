#!/usr/bin/env bash
# Tests for scripts/lib/common.{sh,ps1}, run through the call-common driver.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

assert_rc() {
  t_eq "$expected_rc" "$RC" "$HALF $label: exit code"
}

assert_out() {
  t_eq "$expected_out" "$(cat "$OUT")" "$HALF $label: output"
}

assert_rc_out() {
  assert_rc
  assert_out
}

assert_err_match() {
  t_match "$expected_err" "$(cat "$ERR")" "$HALF $label: stderr"
}

assert_rc_err() {
  assert_rc
  assert_err_match
}

env_accepts_the_three() {
  local e
  t_sandbox
  for e in development qa production; do
    twin tests/scripts/fixtures/call-common env "$e"
    each_half check_env_ok
  done
}

check_env_ok() {
  t_eq 0 "$RC" "$HALF exit for '$e'"
  t_eq "$e" "$(cat "$OUT")" "$HALF value for '$e'"
}

env_rejects_others() {
  local e
  t_sandbox
  for e in dev Production staging ''; do
    twin tests/scripts/fixtures/call-common env "$e"
    each_half check_env_bad
  done
}

check_env_bad() {
  local expected_script="./call-common.sh"
  if [ "$HALF" = ps ]; then
    expected_script="./call-common.ps1"
  fi
  t_eq 2 "$RC" "$HALF exit for '$e'"
  t_match "unknown environment" "$(cat "$ERR")" "$HALF error for '$e'"
  t_match "Run '$expected_script help' for usage\." "$(cat "$ERR")" "$HALF usage script name for '$e'"
}

vault_get_reads_data() {
  t_sandbox
  printf '%s' $'# KEY=c\nOTHERKEY=x\nKEY=a=b\r\nKEY=second\nEVIL=$(touch pwned)\nLAST=end' \
    > "$T_TMP/cwd/vault-read.env"

  twin tests/scripts/fixtures/call-common vault-get vault-read.env KEY
  expected_rc=0; expected_out="a=b"; label="vault-get KEY"
  each_half assert_rc_out

  twin tests/scripts/fixtures/call-common vault-get vault-read.env EVIL
  expected_rc=0; expected_out='$(touch pwned)'; label="vault-get EVIL"
  each_half check_vg_evil

  twin tests/scripts/fixtures/call-common vault-get vault-read.env LAST
  expected_rc=0; expected_out="end"; label="vault-get LAST"
  each_half assert_rc_out

  twin tests/scripts/fixtures/call-common vault-get vault-read.env MISSING
  expected_rc=1; label="vault-get MISSING"
  each_half assert_rc

  twin tests/scripts/fixtures/call-common vault-get vault-missing.env KEY
  expected_rc=1; label="vault-get missing file"
  each_half assert_rc
}

check_vg_evil() {
  assert_rc_out
  t_no_file "$T_TMP/cwd/pwned"
  t_no_file "$SB/pwned"
}

vault_get_skips_bom() {
  t_sandbox
  printf '\357\273\277KEY=bom\n' > "$T_TMP/cwd/vault-bom.env"
  twin tests/scripts/fixtures/call-common vault-get vault-bom.env KEY
  expected_rc=0; expected_out="bom"; label="vault-get BOM"
  each_half assert_rc_out
}

base62_shape() {
  t_sandbox
  twin tests/scripts/fixtures/call-common base62 43
  each_half base62_first
  twin tests/scripts/fixtures/call-common base62 43
  each_half base62_second
  twin tests/scripts/fixtures/call-common base62 32
  each_half base62_32
}

base62_first() {
  local v
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF base62 43 exit"
  t_match '^[0-9A-Za-z]{43}$' "$v" "$HALF base62 43 shape"
  printf '%s' "$v" > "$T_TMP/first-$HALF"
}

base62_second() {
  local v prev
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF second base62 43 exit"
  t_match '^[0-9A-Za-z]{43}$' "$v" "$HALF second base62 43 shape"
  prev=$(cat "$T_TMP/first-$HALF")
  t_true "$HALF two base62 43 draws differ" test "$v" != "$prev"
}

base62_32() {
  local v
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF base62 32 exit"
  t_match '^[0-9A-Za-z]{32}$' "$v" "$HALF base62 32 shape"
}

base62_covers_alphabet() {
  t_sandbox
  twin tests/scripts/fixtures/call-common base62 4000
  each_half check_base62_alphabet
}

check_base62_alphabet() {
  local v missing ch
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF base62 4000 exit"
  t_eq 4000 "${#v}" "$HALF base62 4000 length"
  t_match '^[0-9A-Za-z]*$' "$v" "$HALF base62 4000 shape"
  missing=""
  for ch in 0 1 2 3 4 5 6 7 8 9 A B C D E F G H I J K L M N O P Q R S T U V W X Y Z \
            a b c d e f g h i j k l m n o p q r s t u v w x y z; do
    case "$v" in
      *"$ch"*) ;;
      *) missing="$missing$ch" ;;
    esac
  done
  t_eq "" "$missing" "$HALF base62 alphabet missing symbols"
}

base64_shape() {
  t_sandbox
  twin tests/scripts/fixtures/call-common base64 32
  each_half check_base64
}

check_base64() {
  local v len decoded_len
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF base64 32 exit"
  len=${#v}
  t_eq 44 "$len" "$HALF base64 32 length"
  t_match '^[A-Za-z0-9+/]{42}[AEIMQUYcgkosw048]=$' "$v" "$HALF base64 32 shape"
  decoded_len=$(printf '%s' "$v" | base64 -d | wc -c | tr -d '[:space:]')
  t_eq 32 "$decoded_len" "$HALF base64 32 decoded bytes"
}

sha256_known_vector() {
  t_sandbox
  printf 'abc' > "$T_TMP/cwd/sha-abc.txt"
  twin tests/scripts/fixtures/call-common sha256 sha-abc.txt
  expected_rc=0
  expected_out="ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
  label="sha256 abc"
  each_half assert_rc_out

  printf 'abc' > "$T_TMP/cwd/-dash.txt"
  twin tests/scripts/fixtures/call-common sha256 -dash.txt
  expected_rc=0
  expected_out="ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
  label="sha256 leading dash"
  each_half assert_rc_out
}

relative_paths_follow_cwd() {
  t_sandbox
  mkdir -p "$T_TMP/cwd/sub [1]"
  printf 'KEY=nested\n' > "$T_TMP/cwd/sub [1]/nested.env"
  printf 'abc' > "$T_TMP/cwd/sub [1]/abc.txt"

  twin tests/scripts/fixtures/call-common cwd-vault-get "sub [1]" nested.env KEY
  expected_rc=0; expected_out="nested"; label="cwd-vault-get relative path"
  each_half assert_rc_out

  twin tests/scripts/fixtures/call-common cwd-sha256 "sub [1]" abc.txt
  expected_rc=0
  expected_out="ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
  label="cwd-sha256 relative path"
  each_half assert_rc_out
}

seed_compose_files() {
  mkdir -p "$SEED/docker"
  : > "$SEED/docker/docker-compose.yml"
  : > "$SEED/docker/docker-compose.development.yml"
  : > "$SEED/docker/docker-compose.qa.yml"
  : > "$SEED/docker/docker-compose.production.yml"
}

half_log() {
  if [ "$HALF" = sh ]; then
    printf '%s' "$SH_LOG"
  else
    printf '%s' "$PS_LOG"
  fi
}

find_docker_prefers_override() {
  t_sandbox
  TWIN_AXON_DOCKER=/some/docker
  twin tests/scripts/fixtures/call-common find-docker
  unset TWIN_AXON_DOCKER
  expected_rc=0; expected_out="/some/docker"; label="find-docker override"
  each_half assert_rc_out

  twin tests/scripts/fixtures/call-common find-docker
  each_half check_fake_docker_path
}

find_docker_ignores_user_override() {
  t_sandbox
  export AXON_DOCKER=/some/docker
  twin tests/scripts/fixtures/call-common find-docker
  unset AXON_DOCKER
  each_half check_fake_docker_path
}

check_fake_docker_path() {
  local v
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF find-docker exit"
  case "$v" in
    */fakes/docker|*/fakes/docker.ps1|*\\fakes\\docker|*\\fakes\\docker.ps1) ;;
    *) t_fail "$HALF find-docker: expected a path under fakes/ ending in docker or docker.ps1, actual '$v'" ;;
  esac
}

compose_files_checks_existence() {
  t_sandbox
  twin tests/scripts/fixtures/call-common compose-files qa
  expected_rc=1; expected_err="compose file not found: docker/docker-compose.yml"; label="compose-files missing base"
  each_half assert_rc_err

  mkdir -p "$SEED/docker"
  : > "$SEED/docker/docker-compose.yml"
  twin tests/scripts/fixtures/call-common compose-files qa
  expected_rc=1; expected_err="compose file not found: docker/docker-compose.qa.yml"; label="compose-files missing overlay"
  each_half assert_rc_err

  : > "$SEED/docker/docker-compose.qa.yml"
  twin tests/scripts/fixtures/call-common compose-files qa
  each_half check_compose_files_ok
}

check_compose_files_ok() {
  t_eq 0 "$RC" "$HALF compose-files exit"
  t_eq "$(printf '%s\n' '-f' 'docker/docker-compose.yml' '-f' 'docker/docker-compose.qa.yml')" \
       "$(tr -d '\r' < "$OUT")" "$HALF compose-files output"
}

compose_runs_with_env_and_cwd() {
  local spy="$REPO/tests/scripts/fixtures/spy-docker-env.sh"
  t_sandbox
  seed_compose_files
  TWIN_AXON_ENV=production AXON_FAKE_REAL_DOCKER="$spy" \
    twin tests/scripts/fixtures/call-common compose development ps
  each_half check_compose_env_and_cwd
}

check_compose_env_and_cwd() {
  local out cwd
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF compose exit"
  t_match '^AXON_ENV=development$' "$out" "$HALF compose AXON_ENV"
  cwd=$(printf '%s\n' "$out" | sed -n 's/^CWD=//p' | head -1)
  t_eq "$(canon_path "$SB")" "$(canon_path "$cwd")" "$HALF compose CWD is repo root"
  if [ "$HALF" = sh ]; then
    t_match '^MSYS_NO_PATHCONV=$' "$out" "$HALF compose leaves MSYS_NO_PATHCONV unset"
  fi
  t_eq "$(printf 'docker\tcompose\t-p\taxon\t-f\tdocker/docker-compose.yml\t-f\tdocker/docker-compose.development.yml\tps')" \
       "$(cat "$(half_log)")" "$HALF compose tool log"
}

compose_restores_env_and_cwd() {
  local spy="$REPO/tests/scripts/fixtures/spy-docker-env.sh"
  t_sandbox
  seed_compose_files
  TWIN_AXON_ENV=production AXON_FAKE_REAL_DOCKER="$spy" \
    twin tests/scripts/fixtures/call-common compose-restore development ps
  each_half check_restore_set
  AXON_FAKE_REAL_DOCKER="$spy" \
    twin_continue tests/scripts/fixtures/call-common compose-restore development ps
  each_half check_restore_unset
}

check_restore_set() {
  check_restore_env production
}

check_restore_unset() {
  check_restore_env __UNSET__
}

check_restore_env() {
  local expected_env=$1 out cwd
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF compose-restore exit"
  t_match "^AFTER_ENV=${expected_env}$" "$out" "$HALF AFTER_ENV"
  cwd=$(printf '%s\n' "$out" | sed -n 's/^AFTER_CWD=//p' | head -1)
  t_eq "$(canon_path "$T_TMP/cwd")" "$(canon_path "$cwd")" "$HALF AFTER_CWD"
}

compose_passes_stdout_through() {
  local d
  d="$T_TMP/fake-compose-pass"
  mkdir -p "$d"
  printf 'NAME axon-postgres\nrow 2\n' > "$d/docker.compose.stdout"
  t_sandbox
  seed_compose_files
  AXON_FAKE_DIR="$d" twin tests/scripts/fixtures/call-common compose development ps
  each_half check_compose_output
  printf '17' > "$d/docker.compose.exit"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common compose development ps
  each_half check_compose_output_rc17
}

check_compose_output() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF compose stdout exit"
  t_eq "$(printf 'NAME axon-postgres\nrow 2')" "$out" "$HALF compose stdout passthrough"
}

check_compose_output_rc17() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 17 "$RC" "$HALF compose exit 17"
  t_eq "$(printf 'NAME axon-postgres\nrow 2')" "$out" "$HALF compose stdout with failing exit"
}

docker_exec_preserves_paths() {
  local spy="$REPO/tests/scripts/fixtures/spy-docker-env.sh"
  t_sandbox
  AXON_FAKE_REAL_DOCKER="$spy" \
    twin tests/scripts/fixtures/call-common docker-exec axon-postgres ls /var/lib/postgresql
  each_half check_docker_exec_path
}

check_docker_exec_path() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF docker-exec exit"
  t_eq "$(printf 'docker\texec\taxon-postgres\tls\t/var/lib/postgresql')" \
       "$(cat "$(half_log)")" "$HALF docker-exec path stays literal"
  if [ "$HALF" = sh ]; then
    t_match '^MSYS_NO_PATHCONV=1$' "$out" "$HALF docker-exec sets MSYS_NO_PATHCONV"
  fi
}

docker_exec_passes_stdout_through() {
  local d
  d="$T_TMP/fake-docker-exec"
  mkdir -p "$d"
  printf 'pg-output' > "$d/docker.exec.stdout"
  t_sandbox
  AXON_FAKE_DIR="$d" twin tests/scripts/fixtures/call-common docker-exec axon-postgres ps
  each_half check_docker_exec_output
  printf '3' > "$d/docker.exec.exit"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common docker-exec axon-postgres ps
  each_half check_docker_exec_rc3
}

check_docker_exec_output() {
  t_eq 0 "$RC" "$HALF docker-exec stdout exit"
  t_eq "pg-output" "$(tr -d '\r' < "$OUT")" "$HALF docker-exec stdout passthrough"
}

check_docker_exec_rc3() {
  t_eq 3 "$RC" "$HALF docker-exec exit 3"
  t_eq "pg-output" "$(tr -d '\r' < "$OUT")" "$HALF docker-exec stdout with failing exit"
}

confirm_matches_exact_text() {
  t_sandbox
  TWIN_STDIN=$'development\r\n' twin tests/scripts/fixtures/call-common confirm development
  each_half check_confirm_ok
  TWIN_STDIN='development' twin_continue tests/scripts/fixtures/call-common confirm development
  each_half check_confirm_ok
  TWIN_STDIN=$'Development\n' twin_continue tests/scripts/fixtures/call-common confirm development
  each_half check_confirm_bad
  TWIN_STDIN=$' development \n' twin_continue tests/scripts/fixtures/call-common confirm development
  each_half check_confirm_bad
  TWIN_STDIN=$'\n' twin_continue tests/scripts/fixtures/call-common confirm development
  each_half check_confirm_bad
  TWIN_STDIN='' twin_continue tests/scripts/fixtures/call-common confirm development
  each_half check_confirm_bad
}

check_confirm_ok() {
  t_eq 0 "$RC" "$HALF confirm match exit"
  t_eq "Type 'development' to confirm: " "$(cat "$ERR")" "$HALF confirm prompt"
}

check_confirm_bad() {
  t_eq 1 "$RC" "$HALF confirm mismatch exit"
  t_match "confirmation did not match" "$(cat "$ERR")" "$HALF confirm mismatch error"
}

check_postgres_env_guards() {
  local d
  d="$T_TMP/fake-pg-env"
  mkdir -p "$d"
  t_sandbox

  printf '1' > "$d/docker.inspect.exit"
  AXON_FAKE_DIR="$d" twin tests/scripts/fixtures/call-common check-postgres-env development
  each_half check_pg_env_ok
  rm -f "$d/docker.inspect.exit"

  printf 'development\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common check-postgres-env development
  each_half check_pg_env_ok

  printf '' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common check-postgres-env development
  each_half check_pg_env_ok

  printf '<no value>\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common check-postgres-env development
  each_half check_pg_env_ok

  printf 'qa\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common check-postgres-env development
  each_half check_pg_env_mismatch
}

check_pg_env_ok() {
  t_eq 0 "$RC" "$HALF postgres env ok exit"
  t_eq "$(printf 'docker\tinspect\t--type\tcontainer\t--format\t{{index .Config.Labels "axon.env"}}\taxon-postgres')" \
       "$(cat "$(half_log)")" "$HALF postgres inspect call"
}

check_pg_env_mismatch() {
  t_eq 1 "$RC" "$HALF postgres env mismatch exit"
  t_match "axon-postgres belongs to 'qa', not 'development'" "$(cat "$ERR")" "$HALF postgres env mismatch error"
  t_eq "$(printf 'docker\tinspect\t--type\tcontainer\t--format\t{{index .Config.Labels "axon.env"}}\taxon-postgres')" \
       "$(cat "$(half_log)")" "$HALF postgres inspect call"
}

missing_docker_requests() {
  missing_docker_request sh find-docker
  missing_docker_request sh compose development ps
  missing_docker_request sh docker-exec axon-postgres ps
  missing_docker_request sh check-postgres-env development
  missing_docker_request sh check-postgres-env development required
  missing_docker_request sh pg-local axon psql
  missing_docker_request sh dev-port 5433
  if [ "$HAVE_PWSH" = 1 ]; then
    missing_docker_request ps find-docker
    missing_docker_request ps compose development ps
    missing_docker_request ps docker-exec axon-postgres ps
    missing_docker_request ps check-postgres-env development
    missing_docker_request ps check-postgres-env development required
    missing_docker_request ps pg-local axon psql
    missing_docker_request ps dev-port 5433
  fi
}

missing_docker_request() {
  local half=$1
  shift
  local sh_bin ps_bin native rc=0 out_file err_file sysbin
  # Not /usr/bin: on Linux it holds the real docker.
  sysbin="$T_TMP/no-docker-bin"
  [ -d "$sysbin" ] || twin_sysbin "$sysbin" dirname cygpath tr sed cat grep cut head
  out_file="$T_TMP/nd-$half.out"
  err_file="$T_TMP/nd-$half.err"
  if [ "$half" = sh ]; then
    sh_bin=$(command -v bash)
    PATH="$sysbin" "$sh_bin" "$REPO/tests/scripts/fixtures/call-common.sh" "$@" \
      > "$out_file" 2> "$err_file" || rc=$?
  else
    ps_bin=$(command -v pwsh)
    native=$(twin_native_path "$REPO/tests/scripts/fixtures/call-common.ps1")
    PATH="$sysbin" "$ps_bin" -NoProfile -NonInteractive -File "$native" "$@" \
      > "$out_file" 2> "$err_file" || rc=$?
  fi
  t_eq 1 "$rc" "$half missing docker ($*): exit"
  t_eq "" "$(cat "$out_file")" "$half missing docker ($*): stdout"
  t_match "docker not found: install Docker or set AXON_DOCKER" \
    "$(tr -d '\r' < "$err_file")" "$half missing docker ($*): stderr"
}

find_7z_prefers_override() {
  t_sandbox
  TWIN_AXON_7Z=/some/7z
  twin tests/scripts/fixtures/call-common find-7z
  unset TWIN_AXON_7Z
  expected_rc=0; expected_out="/some/7z"; label="find-7z override"
  each_half assert_rc_out

  twin tests/scripts/fixtures/call-common find-7z
  each_half check_fake_7z_path
}

check_fake_7z_path() {
  local v
  v=$(cat "$OUT")
  t_eq 0 "$RC" "$HALF find-7z exit"
  case "$v" in
    */fakes/7z|*/fakes/7z.ps1|*\\fakes\\7z|*\\fakes\\7z.ps1) ;;
    *) t_fail "$HALF find-7z: expected a path under fakes/ ending in 7z or 7z.ps1, actual '$v'" ;;
  esac
}

find_7z_ignores_user_override() {
  t_sandbox
  export AXON_7Z=/some/7z
  twin tests/scripts/fixtures/call-common find-7z
  each_half check_fake_7z_path
}

password_from_pipe() {
  t_sandbox

  TWIN_STDIN=$'s3cret\r\n'
  twin tests/scripts/fixtures/call-common password
  expected_rc=0; expected_out="s3cret"; label="password CRLF"
  each_half assert_rc_out
  each_half check_password_prompt

  TWIN_STDIN=$'  two words \n'
  twin tests/scripts/fixtures/call-common password
  expected_rc=0; expected_out='  two words '; label="password spaces"
  each_half assert_rc_out

  TWIN_STDIN='s3cret'
  twin tests/scripts/fixtures/call-common password
  expected_rc=0; expected_out="s3cret"; label="password without trailing newline"
  each_half assert_rc_out

  TWIN_STDIN=''
  twin tests/scripts/fixtures/call-common password
  expected_rc=1; expected_err="no password given"; label="password empty stdin"
  each_half assert_rc_err

  TWIN_STDIN=$'\n'
  twin tests/scripts/fixtures/call-common password
  expected_rc=1; expected_err="no password given"; label="password blank line"
  each_half assert_rc_err

  TWIN_STDIN=$'p\xC3\xA4ss\n'
  twin tests/scripts/fixtures/call-common password
  expected_rc=1; expected_err="printable ASCII"; label="password non-ASCII"
  each_half assert_rc_err
}

check_password_prompt() {
  t_eq "Password: " "$(cat "$ERR")" "$HALF password prompt format"
}

cert_dir_default_and_override() {
  t_sandbox
  twin tests/scripts/fixtures/call-common cert-dir
  each_half check_cert_dir_default
  TWIN_CERT_DIR_REL=alt/certs twin_continue tests/scripts/fixtures/call-common cert-dir
  each_half check_cert_dir_override
}

check_cert_dir_default() {
  local v
  v=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF cert-dir default exit"
  mkdir -p "$SB/docker/shared/nginx/certs"
  t_eq "$(canon_path "$SB/docker/shared/nginx/certs")" "$(canon_path "$v")" "$HALF cert-dir default"
}

check_cert_dir_override() {
  local v
  v=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF cert-dir override exit"
  mkdir -p "$SB/alt/certs"
  t_eq "$(canon_path "$SB/alt/certs")" "$(canon_path "$v")" "$HALF cert-dir override"
}

find_openssl_prefers_override() {
  t_sandbox
  TWIN_AXON_OPENSSL=/some/openssl
  twin tests/scripts/fixtures/call-common find-openssl
  unset TWIN_AXON_OPENSSL
  expected_rc=0; expected_out="/some/openssl"; label="find-openssl override"
  each_half assert_rc_out

  export AXON_OPENSSL=/some/openssl
  twin_continue tests/scripts/fixtures/call-common find-openssl
  unset AXON_OPENSSL
  each_half check_fake_openssl_path
}

check_fake_openssl_path() {
  local v
  v=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF find-openssl exit"
  case "$v" in
    */fakes/openssl|*/fakes/openssl.ps1|*\\fakes\\openssl|*\\fakes\\openssl.ps1) ;;
    *) t_fail "$HALF find-openssl: expected a path under fakes/ ending in openssl or openssl.ps1, actual '$v'" ;;
  esac
}

find_openssl_missing_errors() {
  local sysbin empty
  t_sandbox
  sysbin="$T_TMP/openssl-missing-bin"
  twin_sysbin "$sysbin" dirname cygpath
  empty="$T_TMP/empty-programs"
  mkdir -p "$empty"
  TWIN_PATH="$sysbin" PROGRAMFILES="$empty" ProgramFiles="$empty" ProgramW6432="$empty" \
    twin tests/scripts/fixtures/call-common find-openssl
  each_half check_openssl_missing
}

check_openssl_missing() {
  t_eq 1 "$RC" "$HALF find-openssl missing exit"
  t_eq "" "$(cat "$OUT")" "$HALF find-openssl missing stdout"
  t_match "openssl not found" "$(cat "$ERR")" "$HALF find-openssl missing error"
}


PG_LOCAL_SCRIPT='db="$1"; tool="$2"; shift 2; if [ "$tool" = psql ]; then exec psql -X -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$db" "$@"; fi; export PGUSER="$POSTGRES_USER" PGDATABASE="$db"; exec "$tool" "$@"'

strict_inspect_log() {
  printf 'docker\tinspect\t--type\tcontainer\t--format\t{{.State.Running}}|{{index .Config.Labels "axon.env"}}\taxon-postgres'
}

pg_local_log() {
  local db=$1 tool=$2
  shift 2
  printf 'docker\texec\t-i\taxon-postgres\tsh\t-c\t%s\tsh\t%s\t%s' "$PG_LOCAL_SCRIPT" "$db" "$tool"
  local a
  for a in "$@"; do
    printf '\t%s' "$a"
  done
}

check_postgres_env_strict() {
  local d
  d="$T_TMP/fake-pg-strict"
  mkdir -p "$d"
  t_sandbox
  printf 'true|development\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin tests/scripts/fixtures/call-common check-postgres-env development required
  each_half check_pg_strict_ok

  printf '1' > "$d/docker.inspect.exit"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common check-postgres-env development required
  each_half check_pg_strict_error 'container not found'
  rm -f "$d/docker.inspect.exit"

  printf 'false|development\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common check-postgres-env development required
  each_half check_pg_strict_error 'not running'

  printf 'true|<no value>\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common check-postgres-env development required
  each_half check_pg_strict_error 'no axon.env label'

  printf 'true|\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common check-postgres-env development required
  each_half check_pg_strict_error 'no axon.env label'

  printf 'true|qa\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common check-postgres-env development required
  each_half check_pg_strict_error "belongs to 'qa', not 'development'"

  printf 'development\n' > "$d/docker.inspect.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common check-postgres-env development
  each_half check_pg_legacy_ok
}

check_pg_strict_ok() {
  t_eq 0 "$RC" "$HALF strict inspect exit"
  t_eq "$(strict_inspect_log)" "$(cat "$(half_log)")" "$HALF strict inspect call"
}

check_pg_strict_error() {
  t_eq 1 "$RC" "$HALF strict error ($1) exit"
  t_match "$1" "$(tr -d '\r' < "$ERR")" "$HALF strict error ($1) message"
  t_eq "$(strict_inspect_log)" "$(cat "$(half_log)")" "$HALF strict error ($1) only inspects"
}

check_pg_legacy_ok() {
  t_eq 0 "$RC" "$HALF legacy inspect exit"
  t_eq "$(printf 'docker\tinspect\t--type\tcontainer\t--format\t{{index .Config.Labels "axon.env"}}\taxon-postgres')" \
       "$(cat "$(half_log)")" "$HALF legacy inspect format stays unchanged"
}

pg_local_runs_in_container() {
  local d
  d="$T_TMP/fake-pg-local"
  mkdir -p "$d"
  printf 'pg-out\n' > "$d/docker.exec.stdout"
  t_sandbox
  AXON_FAKE_DIR="$d" twin tests/scripts/fixtures/call-common pg-local axon psql
  each_half check_pg_local_axon

  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common pg-local postgres psql -c 'SELECT 1'
  each_half check_pg_local_postgres

  printf '7' > "$d/docker.exec.exit"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common pg-local axon psql
  each_half check_pg_local_rc7
}

check_pg_local_axon() {
  t_eq 0 "$RC" "$HALF pg-local exit"
  t_eq "pg-out" "$(tr -d '\r' < "$OUT")" "$HALF pg-local stdout"
  t_eq "$(pg_local_log axon psql)" "$(cat "$(half_log)")" "$HALF pg-local call"
}

check_pg_local_postgres() {
  t_eq 0 "$RC" "$HALF pg-local postgres exit"
  t_eq "$(pg_local_log postgres psql -c 'SELECT 1')" "$(cat "$(half_log)")" "$HALF pg-local postgres call"
}

check_pg_local_rc7() {
  t_eq 7 "$RC" "$HALF pg-local native status"
  t_eq "pg-out" "$(tr -d '\r' < "$OUT")" "$HALF pg-local stdout on failure"
}


invalid_dev_url_case() {
  local label=$1 content=$2 pattern=$3
  t_sandbox
  mkdir -p "$SEED/backend/config"
  printf '%b' "$content" > "$SEED/backend/config/development.toml"
  twin tests/scripts/fixtures/call-common dev-url
  expected_rc=1
  expected_err=$pattern
  each_half assert_rc_err
}

check_dev_secret_hidden() {
  t_not_contains 'pw-secret' "$(tr -d '\r' < "$ERR")" "$HALF development URL error hides credentials"
}

check_dev_port_ok() {
  t_eq 0 "$RC" "$HALF dev-port exit"
  t_eq "$(printf 'docker\tport\taxon-postgres\t5432/tcp')" "$(cat "$(half_log)")" "$HALF dev-port call"
}

check_dev_port_fail() {
  t_eq 1 "$RC" "$HALF dev-port failure exit"
  t_eq "$(printf 'docker\tport\taxon-postgres\t5432/tcp')" "$(cat "$(half_log)")" "$HALF dev-port failure call"
}

dev_db_helpers() {
  local d
  d="$T_TMP/fake-dev-port"
  mkdir -p "$d"

  t_sandbox
  mkdir -p "$SEED/backend/config"
  printf '[decoy]\r\nurl = "postgres://localhost:5999/decoy"\r\n\r\n[database]\r\nurl = "postgres://localhost:5433/axon"\r\n' \
    > "$SEED/backend/config/development.toml"
  twin tests/scripts/fixtures/call-common dev-url
  expected_rc=0; expected_out="postgres://localhost:5433/axon"; label="dev-url CRLF decoy"
  each_half assert_rc_out

  t_sandbox
  twin tests/scripts/fixtures/call-common dev-url
  expected_rc=1; expected_err="development config not found"; label="dev-url missing file"
  each_half assert_rc_err

  invalid_dev_url_case "embedded credentials" \
    '[database]\nurl = "postgres://user:pw-secret@localhost:5433/axon"\n' 'credentials'
  each_half check_dev_secret_hidden
  invalid_dev_url_case "non-loopback" \
    '[database]\nurl = "postgres://db.example.com:5433/axon"\n' 'loopback'
  invalid_dev_url_case "missing database section" \
    '[decoy]\nurl = "postgres://localhost:5999/decoy"\n' 'missing'
  invalid_dev_url_case "duplicate database section" \
    '[database]\nurl = "postgres://localhost:5433/axon"\n[database]\nurl = "postgres://localhost:5434/axon"\n' 'ambiguous'
  invalid_dev_url_case "duplicate url" \
    '[database]\nurl = "postgres://localhost:5433/axon"\nurl = "postgres://localhost:5434/axon"\n' 'ambiguous'
  invalid_dev_url_case "bad scheme" \
    '[database]\nurl = "not-a-url"\n' 'postgres://'
  invalid_dev_url_case "missing url" \
    '[database]\nmax_connections = 10\n' 'missing'
  invalid_dev_url_case "empty url" \
    '[database]\nurl = ""\n' 'missing'

  printf '127.0.0.1:5433\n' > "$d/docker.port.stdout"
  t_sandbox
  AXON_FAKE_DIR="$d" twin tests/scripts/fixtures/call-common dev-port 5433
  each_half check_dev_port_ok

  printf '[::1]:5433\n' > "$d/docker.port.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common dev-port 5433
  each_half check_dev_port_ok

  printf '127.0.0.1:54330\n127.0.0.1:5433\n' > "$d/docker.port.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common dev-port 5433
  each_half check_dev_port_ok

  printf '127.0.0.1:54330\n' > "$d/docker.port.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common dev-port 5433
  each_half check_dev_port_fail

  printf '0.0.0.0:5433\n' > "$d/docker.port.stdout"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common dev-port 5433
  each_half check_dev_port_fail

  printf '1' > "$d/docker.port.exit"
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/call-common dev-port 5433
  each_half check_dev_port_fail
}

t_case env_accepts_the_three env_accepts_the_three
t_case env_rejects_others env_rejects_others
t_case vault_get_reads_data vault_get_reads_data
t_case vault_get_skips_bom vault_get_skips_bom
t_case base62_shape base62_shape
t_case base62_covers_alphabet base62_covers_alphabet
t_case base64_shape base64_shape
t_case sha256_known_vector sha256_known_vector
t_case relative_paths_follow_cwd relative_paths_follow_cwd
t_case find_7z_prefers_override find_7z_prefers_override
t_case find_7z_ignores_user_override find_7z_ignores_user_override
t_case password_from_pipe password_from_pipe
t_case find_docker_prefers_override find_docker_prefers_override
t_case find_docker_ignores_user_override find_docker_ignores_user_override
t_case compose_files_checks_existence compose_files_checks_existence
t_case compose_runs_with_env_and_cwd compose_runs_with_env_and_cwd
t_case compose_restores_env_and_cwd compose_restores_env_and_cwd
t_case compose_passes_stdout_through compose_passes_stdout_through
t_case docker_exec_preserves_paths docker_exec_preserves_paths
t_case docker_exec_passes_stdout_through docker_exec_passes_stdout_through
t_case confirm_matches_exact_text confirm_matches_exact_text
t_case check_postgres_env_guards check_postgres_env_guards
t_case dev_db_helpers dev_db_helpers
t_case check_postgres_env_strict check_postgres_env_strict
t_case pg_local_runs_in_container pg_local_runs_in_container
t_case missing_docker_requests missing_docker_requests
t_case cert_dir_default_and_override cert_dir_default_and_override
t_case find_openssl_prefers_override find_openssl_prefers_override
t_case find_openssl_missing_errors find_openssl_missing_errors
t_done
