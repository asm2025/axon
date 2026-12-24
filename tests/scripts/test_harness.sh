#!/usr/bin/env bash
# Harness self-tests: the fakes are present and both halves of the twin runner
# behave alike.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

fakes_exist() {
  for n in docker sqlx cargo psql pnpm flutter 7z curl openssl; do
    t_file "$REPO/tests/scripts/fakes/$n"
    t_file "$REPO/tests/scripts/fakes/$n.ps1"
  done
}

fakes_log_alike_from_both_halves() {
  t_sandbox
  twin tests/scripts/fixtures/calls-tools
  t_eq 4 "$SH_RC" "bash half exit"
  t_eq "$(printf 'docker\tcompose\t-f\t/var/lib/postgresql\tps\ncurl\t-s\thttp://x/a b\n7z\tt\tarchive')" \
       "$(cat "$SH_LOG")" "bash half log"
  # twin itself fails the case if PS_RC or PS_LOG differ (pwsh present)
}

fake_exit_code_is_configurable() {
  t_sandbox
  AXON_FAKE_EXIT_DOCKER=5 twin tests/scripts/fixtures/calls-tools
  t_eq 5 "$SH_RC" "the fixture stops at the failing docker call"
}

twin_reports_a_mismatch() {
  t_sandbox
  ( T_FAILURES="$T_TMP/inner-failures"; twin tests/scripts/fixtures/mismatch ) >/dev/null 2>&1
  t_true "twin flags different tool calls" test "$HAVE_PWSH" = 0 -o -s "$T_TMP/inner-failures"
}

twin_runs_outside_the_repo() {
  local sh_cwd ps_cwd expected_sh expected_ps
  t_sandbox
  twin tests/scripts/fixtures/calls-tools
  sh_cwd=$(tr -d '\r' < "$SH_OUT")
  expected_sh=$(cd "$T_TMP/cwd" && pwd)
  t_eq "$expected_sh" "$sh_cwd" "bash half ran in T_TMP/cwd"
  if [ "$HAVE_PWSH" = 1 ]; then
    ps_cwd=$(tr -d '\r' < "$PS_OUT")
    expected_ps=$(twin_native_path "$expected_sh")
    t_eq "$expected_ps" "$ps_cwd" "PowerShell half ran in T_TMP/cwd"
  fi
}

fake_subcommand_responses() {
  local d out rc
  d="$T_TMP/fake-dir"
  mkdir -p "$d"
  printf 'qa\n' > "$d/docker.inspect.stdout"
  printf '0' > "$d/docker.inspect.exit"
  printf 'boom\n' > "$d/docker.compose.stderr"
  printf '9' > "$d/docker.compose.exit"
  printf 'generic\n' > "$d/docker.stdout"

  rc=0
  out=$(AXON_FAKE_DIR="$d" bash "$REPO/tests/scripts/fakes/docker" inspect axon-postgres 2>/dev/null) || rc=$?
  t_eq 0 "$rc" "inspect exit from docker.inspect.exit"
  t_eq qa "$out" "inspect stdout from docker.inspect.stdout"

  rc=0
  out=$(AXON_FAKE_DIR="$d" bash "$REPO/tests/scripts/fakes/docker" compose ps 2>&1 >/dev/null) || rc=$?
  t_eq 9 "$rc" "compose exit from docker.compose.exit"
  t_eq boom "$out" "compose stderr from docker.compose.stderr"

  rc=0
  out=$(AXON_FAKE_DIR="$d" bash "$REPO/tests/scripts/fakes/docker" version 2>/dev/null) || rc=$?
  t_eq 0 "$rc" "a subcommand without files falls back to the default exit"
  t_eq generic "$out" "a subcommand without files falls back to docker.stdout"

  rc=0
  out=$(AXON_FAKE_DIR="$d" bash "$REPO/tests/scripts/fakes/docker" --version 2>/dev/null) || rc=$?
  t_eq generic "$out" "a flag is never treated as a subcommand"

  # Both halves see the same per-subcommand exit: calls-tools stops at its docker compose call.
  t_sandbox
  AXON_FAKE_DIR="$d" twin tests/scripts/fixtures/calls-tools
  t_eq 9 "$SH_RC" "bash half stops at docker compose"
  t_match boom "$(cat "$SH_ERR")" "bash half stderr"
  if [ "$T_PS_RAN" = 1 ]; then
    t_match boom "$(cat "$PS_ERR")" "PowerShell half stderr"
  fi
}

twin_isolates_docker_and_env() {
  local spy="$REPO/tests/scripts/fixtures/spy-docker-env.sh"
  t_sandbox
  AXON_DOCKER=/ambient/docker AXON_ENV=production AXON_FAKE_REAL_DOCKER="$spy" \
    twin tests/scripts/fixtures/calls-tools
  each_half check_ambient_cleared
  AXON_DOCKER=/ambient/docker AXON_ENV=production AXON_FAKE_REAL_DOCKER="$spy" \
    TWIN_AXON_DOCKER=/twin/docker TWIN_AXON_ENV=qa \
    twin tests/scripts/fixtures/calls-tools
  each_half check_twin_values
}

check_ambient_cleared() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^AXON_DOCKER=$' "$out" "$HALF ambient AXON_DOCKER is cleared"
  t_match '^AXON_ENV=$' "$out" "$HALF ambient AXON_ENV is cleared"
}

check_twin_values() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^AXON_DOCKER=/twin/docker$' "$out" "$HALF TWIN_AXON_DOCKER is exported"
  t_match '^AXON_ENV=qa$' "$out" "$HALF TWIN_AXON_ENV is exported"
}

failing_helper() {
  return 9
}

t_case_catches_nonzero_exit() {
  local out
  out=$(
    T_FAILURES="$T_TMP/inner-nonzero"
    T_FAILED=0
    t_case inner_crash failing_helper
    printf 'FAILED=%s\n' "$T_FAILED"
  )
  t_match '^FAIL inner_crash$' "$out" "t_case reports FAIL on nonzero exit"
  t_match 'exited with status 9' "$out" "t_case names the exit status"
  t_match '^FAILED=1$' "$out" "t_case increments T_FAILED"
}

half_log() {
  if [ "$HALF" = sh ]; then
    printf '%s' "$SH_LOG"
  else
    printf '%s' "$PS_LOG"
  fi
}

openssl_fake_logs_and_obeys_responses() {
  local d log rc out
  d="$T_TMP/openssl-fake-dir"
  mkdir -p "$d"
  log="$T_TMP/openssl-fake.log"
  : > "$log"
  printf 'fake-cert\n' > "$d/openssl.x509.stdout"
  printf '3' > "$d/openssl.x509.exit"
  rc=0
  out=$(AXON_FAKE_REAL_OPENSSL= AXON_FAKE_LOG="$log" AXON_FAKE_DIR="$d" \
    bash "$REPO/tests/scripts/fakes/openssl" x509 -noout 2>/dev/null) || rc=$?
  t_eq 3 "$rc" "openssl fake exit from openssl.x509.exit"
  t_eq fake-cert "$out" "openssl fake stdout from openssl.x509.stdout"
  t_eq "$(printf 'openssl\tx509\t-noout')" "$(cat "$log")" "openssl fake logs its arguments"
  printf 'generic\n' > "$d/openssl.stdout"
  rm -f "$d/openssl.x509.exit"
  rc=0
  out=$(AXON_FAKE_REAL_OPENSSL= AXON_FAKE_LOG="$log" AXON_FAKE_DIR="$d" \
    bash "$REPO/tests/scripts/fakes/openssl" version 2>/dev/null) || rc=$?
  t_eq 0 "$rc" "openssl fake default exit"
  t_eq generic "$out" "openssl fake falls back to openssl.stdout"
}

flag_first_fake_responses() {
  local bin d log rc out
  bin="$T_TMP/flag-fake-bin"
  d="$T_TMP/flag-fake-dir"
  log="$T_TMP/flag-fake.log"
  mkdir -p "$d"
  : > "$log"
  twin_fake "$bin" certutil
  t_file "$bin/certutil"
  t_file "$bin/certutil.ps1"
  printf '7' > "$d/certutil.addstore.exit"
  printf 'added\n' > "$d/certutil.addstore.stdout"
  rc=0
  out=$(AXON_FAKE_LOG="$log" AXON_FAKE_DIR="$d" "$bin/certutil" -addstore Root x 2>/dev/null) || rc=$?
  t_eq 7 "$rc" "flag-first fake exit from certutil.addstore.exit"
  t_eq added "$out" "flag-first fake stdout from certutil.addstore.stdout"
  printf '4' > "$d/certutil.exit"
  rc=0
  out=$(AXON_FAKE_LOG="$log" AXON_FAKE_DIR="$d" "$bin/certutil" -delstore Root "Axon Development CA" 2>/dev/null) || rc=$?
  t_eq 4 "$rc" "flag without per-flag files falls back to certutil.exit"
  t_eq "" "$out" "flag without per-flag stdout prints nothing"
  t_eq "$(printf 'certutil\t-addstore\tRoot\tx\ncertutil\t-delstore\tRoot\tAxon Development CA')" \
       "$(cat "$log")" "flag-first fake logs both calls"
}

twin_isolates_cert_env() {
  local empty
  empty="$T_TMP/empty-cert-path"
  mkdir -p "$empty"
  t_sandbox
  TWIN_PATH="$empty" AXON_OPENSSL=/ambient/openssl AXON_CERT_DIR=/ambient/certs \
    AXON_OS=windows AXON_SUDO=/ambient/sudo \
    twin tests/scripts/fixtures/probe-env
  each_half check_cert_env_cleared
  TWIN_PATH="$empty" TWIN_AXON_OPENSSL=/twin/openssl TWIN_AXON_CERT_DIR=/twin/certs \
    TWIN_AXON_OS=linux TWIN_AXON_SUDO=sudo \
    twin_continue tests/scripts/fixtures/probe-env
  each_half check_cert_env_twin
  TWIN_PATH="$empty" TWIN_AXON_SUDO= twin_continue tests/scripts/fixtures/probe-env
  each_half check_cert_env_sudo_empty
  TWIN_PATH="$empty" TWIN_CERT_DIR_REL=custom-certs twin_continue tests/scripts/fixtures/probe-env
  each_half check_cert_dir_rel
}

check_cert_env_cleared() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^AXON_OPENSSL=$' "$out" "$HALF ambient AXON_OPENSSL is cleared"
  t_match '^AXON_CERT_DIR=$' "$out" "$HALF ambient AXON_CERT_DIR is cleared"
  t_match '^AXON_OS=$' "$out" "$HALF ambient AXON_OS is cleared"
  t_match '^AXON_SUDO=$' "$out" "$HALF ambient AXON_SUDO is cleared"
  t_match '^AXON_SUDO_SET=no$' "$out" "$HALF ambient AXON_SUDO is unset"
}

check_cert_env_twin() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^AXON_OPENSSL=/twin/openssl$' "$out" "$HALF TWIN_AXON_OPENSSL is exported"
  t_match '^AXON_CERT_DIR=/twin/certs$' "$out" "$HALF TWIN_AXON_CERT_DIR is exported"
  t_match '^AXON_OS=linux$' "$out" "$HALF TWIN_AXON_OS is exported"
  t_match '^AXON_SUDO=sudo$' "$out" "$HALF TWIN_AXON_SUDO is exported"
  t_match '^AXON_SUDO_SET=yes$' "$out" "$HALF TWIN_AXON_SUDO is set"
}

check_cert_env_sudo_empty() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^AXON_SUDO=$' "$out" "$HALF empty TWIN_AXON_SUDO is exported empty"
  t_match '^AXON_SUDO_SET=yes$' "$out" "$HALF empty TWIN_AXON_SUDO is set"
}

check_cert_dir_rel() {
  local out v
  out=$(tr -d '\r' < "$OUT")
  v=$(printf '%s\n' "$out" | sed -n 's/^AXON_CERT_DIR=//p' | head -1)
  mkdir -p "$SB/custom-certs"
  t_eq "$(canon_path "$SB/custom-certs")" "$(canon_path "$v")" "$HALF TWIN_CERT_DIR_REL sets AXON_CERT_DIR under its sandbox"
}

twin_gives_each_half_a_sandbox_home() {
  local empty
  empty="$T_TMP/empty-home-path"
  mkdir -p "$empty"
  t_sandbox
  TWIN_PATH="$empty" twin tests/scripts/fixtures/probe-env
  each_half check_sandbox_home
}

check_sandbox_home() {
  local out h expected
  out=$(tr -d '\r' < "$OUT")
  h=$(printf '%s\n' "$out" | sed -n 's/^HOME=//p' | head -1)
  expected="$T_TMP/home-$HALF"
  t_true "$HALF sandbox home exists" test -d "$expected"
  t_eq "$(canon_path "$expected")" "$(canon_path "$h")" "$HALF HOME is its sandbox home"
  t_true "$HALF HOME is not the ambient HOME" test "$(canon_path "$h")" != "$(canon_path "$HOME")"
}

twin_norm_log_normalizes_both_homes() {
  local log got
  mkdir -p "$T_TMP/home-sh" "$T_TMP/home-ps"
  log="$T_TMP/norm-homes.log"
  printf 'sql:%s/.pki/nssdb\n' "$T_TMP/home-sh" > "$log"
  got=$(twin_norm_log "$log" "$T_TMP/cwd")
  t_eq 'sql:<HOME>/.pki/nssdb' "$got" "sh home normalized"
  printf 'sql:%s\\nssdb\n' "$(twin_native_path "$T_TMP/home-ps")" > "$log"
  got=$(twin_norm_log "$log" "$T_TMP/cwd")
  t_eq 'sql:<HOME>\nssdb' "$got" "ps home normalized"
  printf 'sql:%s/sub\n' "$(twin_native_path "$T_TMP/home-sh" | tr '\\' '/')" > "$log"
  got=$(twin_norm_log "$log" "$T_TMP/cwd")
  t_eq 'sql:<HOME>/sub' "$got" "forward-slash home normalized"
}

twin_path_controls_visible_tools() {
  local sysbin fakebin
  t_sandbox
  sysbin="$T_TMP/sysbin-core"
  twin_sysbin "$sysbin" dirname tr sed cat
  t_file "$sysbin/dirname"
  TWIN_PATH="$sysbin" twin tests/scripts/fixtures/probe-env
  each_half check_certutil_absent
  fakebin="$T_TMP/trust-bin"
  twin_fake "$fakebin" certutil
  TWIN_PATH="$fakebin:$sysbin" twin_continue tests/scripts/fixtures/probe-env
  each_half check_certutil_found
}

check_certutil_absent() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^CERTUTIL_FOUND=no$' "$out" "$HALF certutil absent on a restricted PATH"
  t_eq "" "$(cat "$(half_log)")" "$HALF no tool calls when certutil is absent"
}

check_certutil_found() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^CERTUTIL_FOUND=yes$' "$out" "$HALF certutil found on a restricted PATH"
  t_eq "$(printf 'certutil\t-probe')" "$(cat "$(half_log)")" "$HALF fake certutil found and logged"
}


twin_clears_database_and_doctor_env() {
  local empty
  empty="$T_TMP/empty-clear-path"
  mkdir -p "$empty"
  t_sandbox
  export ADMIN_DATABASE_URL=ambient PGPASSWORD=ambient DATABASE_URL=ambient AXON_HOSTS_FILE=ambient
  export AXON_DOCTOR_ONLY=tools AXON_DOCTOR_OFFLINE=1 AXON_DOCTOR_ANY=x
  export AXON_SERVER_IMAGE=ambient AXON_WEB_IMAGE=ambient AXON__SERVER__PUBLIC_URL=ambient
  export AXON__AUTH__OIDC__ISSUER=ambient AXON_WEB_API_BASE_URL=ambient
  TWIN_PATH="$empty" twin tests/scripts/fixtures/probe-env
  each_half check_database_and_doctor_env_cleared
  unset ADMIN_DATABASE_URL PGPASSWORD DATABASE_URL AXON_HOSTS_FILE
  unset AXON_DOCTOR_ONLY AXON_DOCTOR_OFFLINE AXON_DOCTOR_ANY
  unset AXON_SERVER_IMAGE AXON_WEB_IMAGE AXON__SERVER__PUBLIC_URL AXON__AUTH__OIDC__ISSUER AXON_WEB_API_BASE_URL
  TWIN_PATH="$empty" TWIN_ENV_ADMIN_DATABASE_URL='synthetic-target' \
    TWIN_ENV_AXON_DOCTOR_ONLY=tools TWIN_ENV_AXON__SERVER__PUBLIC_URL='https://synthetic' \
    twin_continue tests/scripts/fixtures/probe-env
  each_half check_seeded_env
}

check_database_and_doctor_env_cleared() {
  local out name
  out=$(tr -d '\r' < "$OUT")
  for name in ADMIN_DATABASE_URL PGPASSWORD DATABASE_URL AXON_HOSTS_FILE \
              AXON_DOCTOR_ONLY AXON_DOCTOR_OFFLINE AXON_DOCTOR_ANY \
              AXON_SERVER_IMAGE AXON_WEB_IMAGE AXON__SERVER__PUBLIC_URL \
              AXON__AUTH__OIDC__ISSUER AXON_WEB_API_BASE_URL; do
    t_match "^$name=\$" "$out" "$HALF $name is cleared"
  done
}

check_seeded_env() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^ADMIN_DATABASE_URL=synthetic-target$' "$out" "$HALF seeded ADMIN_DATABASE_URL"
  t_match '^AXON_DOCTOR_ONLY=tools$' "$out" "$HALF seeded AXON_DOCTOR_ONLY"
  t_match '^AXON__SERVER__PUBLIC_URL=https://synthetic$' "$out" "$HALF seeded deployment variable"
}

fake_numbered_responses() {
  local d state log rc out
  d="$T_TMP/numbered-fake"
  state="$T_TMP/numbered-state"
  log="$T_TMP/numbered.log"
  mkdir -p "$d" "$state"
  : > "$log"
  printf 'first\n' > "$d/docker.inspect.1.stdout"
  printf 'second\n' > "$d/docker.inspect.2.stdout"
  printf 'tool-third\n' > "$d/docker.3.stdout"
  printf 'generic\n' > "$d/docker.stdout"
  rc=0
  out=$(AXON_FAKE_STATE="$state" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
    bash "$REPO/tests/scripts/fakes/docker" inspect x 2>/dev/null) || rc=$?
  t_eq 0 "$rc" "numbered call 1 exit"
  t_eq first "$out" "numbered call 1 uses tool.subcommand.1"
  rc=0
  out=$(AXON_FAKE_STATE="$state" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
    bash "$REPO/tests/scripts/fakes/docker" inspect x 2>/dev/null) || rc=$?
  t_eq second "$out" "numbered call 2 uses tool.subcommand.2"
  rc=0
  out=$(AXON_FAKE_STATE="$state" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
    bash "$REPO/tests/scripts/fakes/docker" inspect x 2>/dev/null) || rc=$?
  t_eq tool-third "$out" "numbered call 3 uses tool.3"
  rc=0
  out=$(AXON_FAKE_STATE="$state" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
    bash "$REPO/tests/scripts/fakes/docker" inspect x 2>/dev/null) || rc=$?
  t_eq generic "$out" "unnumbered call falls back to tool stdout"
  printf 'by-subcommand\n' > "$d/docker.inspect.stdout"
  rc=0
  out=$(AXON_FAKE_STATE="$state" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
    bash "$REPO/tests/scripts/fakes/docker" inspect x 2>/dev/null) || rc=$?
  t_eq by-subcommand "$out" "numbered fallback uses current subcommand behavior"
  printf '7' > "$d/docker.exit"
  rc=0
  out=$(AXON_FAKE_STATE="$state" AXON_FAKE_DIR="$d" AXON_FAKE_LOG="$log" \
    bash "$REPO/tests/scripts/fakes/docker" inspect x 2>/dev/null) || rc=$?
  t_eq 7 "$rc" "numbered fallback keeps tool exit"
  t_eq "" "$(find "$d" -name '*.count' -print 2>/dev/null)" "counters stay outside AXON_FAKE_DIR"
}

twin_resets_fake_state() {
  local d
  d="$T_TMP/reset-fake"
  mkdir -p "$d"
  printf '9' > "$d/docker.compose.1.exit"
  printf '0' > "$d/docker.compose.2.exit"
  printf 'first\n' > "$d/docker.compose.1.stdout"
  printf 'second\n' > "$d/docker.compose.2.stdout"
  t_sandbox
  AXON_FAKE_DIR="$d" twin tests/scripts/fixtures/calls-tools
  t_eq 9 "$SH_RC" "first run uses invocation 1"
  if [ "$T_PS_RAN" = 1 ]; then
    t_eq 9 "$PS_RC" "PowerShell first run uses invocation 1"
  fi
  AXON_FAKE_DIR="$d" twin_continue tests/scripts/fixtures/calls-tools
  t_eq 9 "$SH_RC" "second run resets the invocation counter"
  if [ "$T_PS_RAN" = 1 ]; then
    t_eq 9 "$PS_RC" "PowerShell second run resets the invocation counter"
  fi
  t_eq "" "$(find "$d" -name '*.count' -print 2>/dev/null)" "twin does not write counters into AXON_FAKE_DIR"
}

# Git exports GIT_DIR to hooks and to `rebase --exec` in a linked worktree. A
# test that inherits it would commit to that repository, not to its sandbox.
lib_drops_the_callers_git_repository() {
  local outer inner
  outer="$T_TMP/git-outer"
  inner="$T_TMP/git-inner"
  mkdir -p "$outer" "$inner"
  ( cd "$outer" && git init -q ) || return 1
  printf 'x\n' > "$inner/only"
  (
    GIT_DIR="$(canon_path "$outer")/.git"
    export GIT_DIR
    "$TWIN_BASH_BIN" -c '
      . "$1/tests/scripts/lib.sh"
      cd "$2" || exit 1
      git init -q
      git -c core.autocrlf=false add -A
      git -c user.name=axon-test -c user.email=axon-test@example.com -c commit.gpgsign=false commit -q -m sandbox
    ' _ "$REPO" "$inner"
  ) > /dev/null 2>&1
  t_eq "" "$(cd "$outer" && git for-each-ref)" "the caller's repository gets no commit"
  t_eq sandbox "$(cd "$inner" && git log -1 --format=%s 2>/dev/null)" "the sandbox gets the commit"
}

make_run_sandbox() {
  local dir=$1
  mkdir -p "$dir"
  cp "$REPO/tests/scripts/run.sh" "$dir/run.sh"
  chmod +x "$dir/run.sh"
}

run_reports_all_outcomes_in_parallel() {
  local dir out rc jobs
  dir="$T_TMP/run-outcomes"
  make_run_sandbox "$dir"
  printf '#!/usr/bin/env bash\nexit 0\n' > "$dir/test_a.sh"
  printf '#!/usr/bin/env bash\nprintf "why\\n"\nexit 77\n' > "$dir/test_b.sh"
  printf '#!/usr/bin/env bash\nprintf "boom\\n"\nexit 1\n' > "$dir/test_c.sh"

  for jobs in 3 unset; do
    rc=0
    out=$(
      unset AXON_TEST_JOBS AXON_TEST_SHARD CI
      if [ "$jobs" != unset ]; then
        export AXON_TEST_JOBS="$jobs"
      fi
      "$TWIN_BASH_BIN" "$dir/run.sh" 2>&1
    ) || rc=$?
    t_eq 1 "$rc" "jobs=$jobs exit"
    t_match '^PASS test_a\.sh \([0-9]+s\)$' "$out" "jobs=$jobs PASS line"
    t_match '^SKIP \(why\) test_b\.sh \([0-9]+s\)$' "$out" "jobs=$jobs SKIP line"
    t_match '^FAIL test_c\.sh \([0-9]+s\)$' "$out" "jobs=$jobs FAIL line"
    t_match 'boom' "$out" "jobs=$jobs includes failure output"
    t_eq '1 passed, 1 skipped, 1 failed' "$(printf '%s\n' "$out" | tail -n 1)" "jobs=$jobs summary line"
  done
}

run_shards_cover_every_file_once() {
  local dir out1 out2 rc1 rc2 names all unique
  dir="$T_TMP/run-shards"
  make_run_sandbox "$dir"
  local i
  for i in 1 2 3 4 5; do
    printf '#!/usr/bin/env bash\nexit 0\n' > "$dir/test_${i}.sh"
  done

  rc1=0
  out1=$(
    unset AXON_TEST_JOBS AXON_TEST_SHARD CI
    export AXON_TEST_SHARD=1/2
    "$TWIN_BASH_BIN" "$dir/run.sh" 2>&1
  ) || rc1=$?
  rc2=0
  out2=$(
    unset AXON_TEST_JOBS AXON_TEST_SHARD CI
    export AXON_TEST_SHARD=2/2
    "$TWIN_BASH_BIN" "$dir/run.sh" 2>&1
  ) || rc2=$?

  t_eq 0 "$rc1" "shard 1/2 exit"
  t_eq 0 "$rc2" "shard 2/2 exit"
  names=$(printf '%s\n%s\n' "$out1" "$out2" | grep -Eo 'test_[1-5]\.sh')
  all=$(printf '%s\n' "$names" | LC_ALL=C sort)
  unique=$(printf '%s\n' "$names" | LC_ALL=C sort -u)
  t_eq 5 "$(printf '%s\n' "$names" | grep -c '^test_')" "shards run 5 total files"
  t_eq "$unique" "$all" "shards do not repeat files"
  t_eq "$(printf 'test_1.sh\ntest_2.sh\ntest_3.sh\ntest_4.sh\ntest_5.sh')" "$unique" "shards cover all 5 files"
}

run_refuses_bad_settings() {
  local dir bad rc out
  dir="$T_TMP/run-bad"
  make_run_sandbox "$dir"
  printf '#!/usr/bin/env bash\nexit 0\n' > "$dir/test_only.sh"

  for bad in 0/2 3/2 x 1/; do
    rc=0
    out=$(
      unset AXON_TEST_JOBS AXON_TEST_SHARD CI
      export AXON_TEST_SHARD="$bad"
      "$TWIN_BASH_BIN" "$dir/run.sh" 2>&1
    ) || rc=$?
    t_eq 2 "$rc" "bad AXON_TEST_SHARD=$bad exit"
  done

  for bad in 0 x; do
    rc=0
    out=$(
      unset AXON_TEST_JOBS AXON_TEST_SHARD CI
      export AXON_TEST_JOBS="$bad"
      "$TWIN_BASH_BIN" "$dir/run.sh" 2>&1
    ) || rc=$?
    t_eq 2 "$rc" "bad AXON_TEST_JOBS=$bad exit"
  done
}

run_refuses_an_empty_selection() {
  local dir out rc
  dir="$T_TMP/run-empty"
  make_run_sandbox "$dir"
  printf '#!/usr/bin/env bash\nexit 0\n' > "$dir/test_only.sh"

  rc=0
  out=$(
    unset AXON_TEST_JOBS AXON_TEST_SHARD CI
    "$TWIN_BASH_BIN" "$dir/run.sh" does_not_match 2>&1
  ) || rc=$?
  t_eq 1 "$rc" "empty filter exit"
  t_match 'no test file' "$out" "empty filter message"

  rc=0
  out=$(
    unset AXON_TEST_JOBS AXON_TEST_SHARD CI
    export AXON_TEST_SHARD=2/2
    "$TWIN_BASH_BIN" "$dir/run.sh" 2>&1
  ) || rc=$?
  t_eq 1 "$rc" "empty shard exit"
  t_match 'no test file' "$out" "empty shard message"
}

run_needs_pwsh_in_ci() {
  local dir sysbin out rc
  dir="$T_TMP/run-pwsh"
  sysbin="$T_TMP/run-pwsh-sysbin"
  make_run_sandbox "$dir"
  twin_sysbin "$sysbin" bash dirname basename mktemp rm sort xargs cat
  printf '#!/usr/bin/env bash\nexit 0\n' > "$dir/test_only.sh"

  rc=0
  out=$(
    unset AXON_TEST_JOBS AXON_TEST_SHARD CI
    export CI=true PATH="$sysbin"
    "$TWIN_BASH_BIN" "$dir/run.sh" 2>&1
  ) || rc=$?
  t_eq 1 "$rc" "missing pwsh in CI exit"
  t_match 'pwsh' "$out" "missing pwsh in CI message"

  rc=0
  out=$(
    unset AXON_TEST_JOBS AXON_TEST_SHARD CI
    export PATH="$sysbin"
    "$TWIN_BASH_BIN" "$dir/run.sh" 2>&1
  ) || rc=$?
  t_eq 0 "$rc" "missing pwsh outside CI exit"
  t_match 'note: pwsh not found; PowerShell halves skipped' "$out" "missing pwsh outside CI note"
  t_match '^PASS test_only\.sh' "$out" "missing pwsh outside CI still runs test"
}

t_case fakes_exist fakes_exist
t_case fakes_log_alike_from_both_halves fakes_log_alike_from_both_halves
t_case fake_exit_code_is_configurable fake_exit_code_is_configurable
t_case twin_reports_a_mismatch twin_reports_a_mismatch
t_case twin_runs_outside_the_repo twin_runs_outside_the_repo
t_case fake_subcommand_responses fake_subcommand_responses
t_case twin_isolates_docker_and_env twin_isolates_docker_and_env
t_case t_case_catches_nonzero_exit t_case_catches_nonzero_exit
t_case openssl_fake_logs_and_obeys_responses openssl_fake_logs_and_obeys_responses
t_case flag_first_fake_responses flag_first_fake_responses
t_case twin_isolates_cert_env twin_isolates_cert_env
t_case twin_gives_each_half_a_sandbox_home twin_gives_each_half_a_sandbox_home
t_case twin_norm_log_normalizes_both_homes twin_norm_log_normalizes_both_homes
t_case twin_path_controls_visible_tools twin_path_controls_visible_tools
t_case twin_clears_database_and_doctor_env twin_clears_database_and_doctor_env
t_case fake_numbered_responses fake_numbered_responses
t_case twin_resets_fake_state twin_resets_fake_state
t_case lib_drops_the_callers_git_repository lib_drops_the_callers_git_repository
t_case run_reports_all_outcomes_in_parallel run_reports_all_outcomes_in_parallel
t_case run_shards_cover_every_file_once run_shards_cover_every_file_once
t_case run_refuses_bad_settings run_refuses_bad_settings
t_case run_refuses_an_empty_selection run_refuses_an_empty_selection
t_case run_needs_pwsh_in_ci run_needs_pwsh_in_ci
t_done
