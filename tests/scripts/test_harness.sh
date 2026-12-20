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
  t_sandbox
  twin tests/scripts/fixtures/calls-tools
  t_eq "$T_TMP/cwd" "$(cd "$T_TMP/cwd" && pwd)" "cwd exists"
}

t_case fakes_exist fakes_exist
t_case fakes_log_alike_from_both_halves fakes_log_alike_from_both_halves
t_case fake_exit_code_is_configurable fake_exit_code_is_configurable
t_case twin_reports_a_mismatch twin_reports_a_mismatch
t_case twin_runs_outside_the_repo twin_runs_outside_the_repo
t_done
