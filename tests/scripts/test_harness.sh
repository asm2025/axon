#!/usr/bin/env bash
# Harness self-tests: the fakes are present and both halves of the twin runner
# behave alike.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

fakes_exist() {
  for n in docker sqlx cargo psql pnpm 7z curl; do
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

t_case fakes_exist fakes_exist
t_case fakes_log_alike_from_both_halves fakes_log_alike_from_both_halves
t_case fake_exit_code_is_configurable fake_exit_code_is_configurable
t_case twin_reports_a_mismatch twin_reports_a_mismatch
t_case twin_runs_outside_the_repo twin_runs_outside_the_repo
t_case fake_subcommand_responses fake_subcommand_responses
t_case twin_isolates_docker_and_env twin_isolates_docker_and_env
t_case t_case_catches_nonzero_exit t_case_catches_nonzero_exit
t_done
