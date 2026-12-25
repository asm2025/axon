#!/usr/bin/env bash
# Tests for the js operator script, run through the twin runner.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

seed_web() {
  mkdir -p "$SEED/web"
  printf '{"name":"web"}\n' > "$SEED/web/package.json"
}

pnpm_log_line() {
  printf 'pnpm'
  local a
  for a in "$@"; do
    printf '\t%s' "$a"
  done
}

check_cmd_ok() {
  t_eq 0 "$RC" "$HALF $label: exit"
  t_eq "" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout"
  t_eq "$expected_log" "$(cat "$(half_log)")" "$HALF $label: pnpm log"
}

help_everywhere() {
  local a ps_norm sh_norm
  t_sandbox
  for a in help -h --help ''; do
    if [ -n "$a" ]; then
      twin js "$a"
    else
      twin js
    fi
    each_half check_help_sections
    each_half check_help_alignment
    if [ "$HAVE_PWSH" = 1 ]; then
      ps_norm=$(sed -e 's#\./js\.ps1#./js.sh#g' "$PS_OUT" | tr -s ' ' | tr -d '\r')
      sh_norm=$(tr -s ' ' < "$SH_OUT" | tr -d '\r')
      t_eq "$sh_norm" "$ps_norm" "PowerShell help matches bash (${a:-no command})"
    fi
  done
}

# Every description in COMMANDS and OPTIONS starts in the same column, in each half.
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

usage_error_request() {
  local label=$1
  shift
  twin js "$@"
  each_half check_usage_error
}

check_usage_error() {
  local expected_script="./js.sh"
  if [ "$HALF" = ps ]; then
    expected_script="./js.ps1"
  fi
  t_eq 2 "$RC" "$HALF $label: exit"
  t_match "Run '$expected_script help' for usage\." "$(tr -d '\r' < "$ERR")" "$HALF $label: usage hint"
  t_eq "" "$(cat "$(half_log)")" "$HALF $label: no tool calls"
}

usage_errors() {
  t_sandbox
  seed_web
  usage_error_request "bogus" bogus
  usage_error_request "install extra" install extra
  usage_error_request "check --force" check --force
  usage_error_request "--force alone" --force
}

commands_call_pnpm() {
  t_sandbox
  seed_web

  label="install"
  twin js install
  expected_log=$(pnpm_log_line install)
  each_half check_cmd_ok

  label="update"
  twin js update
  expected_log=$(pnpm_log_line update)
  each_half check_cmd_ok

  label="self-update"
  twin js self-update
  expected_log=$(pnpm_log_line self-update)
  each_half check_cmd_ok

  label="build"
  twin js build
  expected_log=$(pnpm_log_line run build)
  each_half check_cmd_ok

  label="list"
  twin js list
  expected_log=$(pnpm_log_line list)
  each_half check_cmd_ok

  label="audit"
  twin js audit
  expected_log=$(pnpm_log_line audit --audit-level high)
  each_half check_cmd_ok

  label="outdated"
  twin js outdated
  expected_log=$(pnpm_log_line outdated)
  each_half check_cmd_ok
}

check_runs_the_gate_in_order() {
  t_sandbox
  seed_web
  label="check"
  twin js check
  expected_log="$(pnpm_log_line run typecheck)
$(pnpm_log_line run lint)
$(pnpm_log_line run format:check)
$(pnpm_log_line run test)
$(pnpm_log_line run build)"
  each_half check_cmd_ok
}

check_stops_at_the_first_failure() {
  local d
  d="$T_TMP/fake-js-stop"
  mkdir -p "$d"
  printf '1' > "$d/pnpm.run.2.exit"
  t_sandbox
  seed_web
  label="check stops at lint"
  AXON_FAKE_DIR="$d" twin js check
  expected_log="$(pnpm_log_line run typecheck)
$(pnpm_log_line run lint)"
  each_half check_cmd_failed
}

check_cmd_failed() {
  t_eq 1 "$RC" "$HALF $label: exit"
  t_eq "$expected_log" "$(cat "$(half_log)")" "$HALF $label: pnpm log"
}

tool_codes_become_1() {
  local d
  d="$T_TMP/fake-js-tool-code"
  mkdir -p "$d"
  printf '2' > "$d/pnpm.run.exit"
  t_sandbox
  seed_web
  label="build exits 2"
  AXON_FAKE_DIR="$d" twin js build
  expected_log=$(pnpm_log_line run build)
  each_half check_cmd_failed
}

runs_in_web() {
  t_sandbox
  seed_web
  printf '{"name":"other"}\n' > "$T_TMP/cwd/package.json"
  label="install runs in web"
  AXON_FAKE_REAL_PNPM="$REPO/tests/scripts/fixtures/print-cwd.sh" twin js install
  each_half check_cwd_web
  rm -f "$T_TMP/cwd/package.json"
}

check_cwd_web() {
  t_eq 0 "$RC" "$HALF $label: exit"
  t_eq "cwd=web" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout"
}

seed_clean_folders() {
  local d
  for d in node_modules dist coverage test-results playwright-report; do
    mkdir -p "$SEED/web/$d"
    printf 'generated\n' > "$SEED/web/$d/file"
  done
  mkdir -p "$SEED/web/src"
  printf 'keep\n' > "$SEED/web/src/keep"
  printf 'lockfileVersion: 9\n' > "$SEED/web/pnpm-lock.yaml"
}

clean_removes_only_generated_folders() {
  t_sandbox
  seed_web
  seed_clean_folders
  label="clean"
  twin js clean
  expected_out="removed web/node_modules
removed web/dist
removed web/coverage
removed web/test-results
removed web/playwright-report"
  each_half check_clean_result
}

check_clean_result() {
  local d
  t_eq 0 "$RC" "$HALF $label: exit"
  t_eq "$expected_out" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout"
  t_eq "" "$(cat "$(half_log)")" "$HALF $label: no pnpm calls"
  for d in node_modules dist coverage test-results playwright-report; do
    t_no_file "$SB/web/$d"
  done
  t_file "$SB/web/src/keep"
  t_file "$SB/web/pnpm-lock.yaml"
}

clean_twice_is_fine() {
  t_sandbox
  seed_web
  seed_clean_folders
  label="first clean"
  twin js clean
  expected_out="removed web/node_modules
removed web/dist
removed web/coverage
removed web/test-results
removed web/playwright-report"
  each_half check_clean_result
  label="second clean"
  twin_continue js clean
  each_half check_second_clean
}

check_second_clean() {
  t_eq 0 "$RC" "$HALF $label: exit"
  t_eq "" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout"
  t_eq "" "$(cat "$(half_log)")" "$HALF $label: no pnpm calls"
}

# A script called in an open session leaves LASTEXITCODE alone unless it calls exit.
clean_resets_the_session_exit_code() {
  local code
  if [ "$HAVE_PWSH" != 1 ]; then
    return 0
  fi
  t_sandbox
  seed_web
  code=$(cd "$SEED" && "$TWIN_PWSH_BIN" -NoProfile -Command \
    '$global:LASTEXITCODE = 1; ./js.ps1 clean; [Console]::Out.Write($LASTEXITCODE)' < /dev/null)
  t_eq 0 "$code" "LASTEXITCODE after js.ps1 clean in a session"
}

no_web_client() {
  local command
  t_sandbox
  for command in install update self-update build check clean list audit outdated; do
    label="no web client: $command"
    twin js "$command"
    each_half check_no_web
  done
}

check_no_web() {
  t_eq 1 "$RC" "$HALF $label: exit"
  t_eq "error: web/package.json not found; this checkout has no web client" "$(tr -d '\r' < "$ERR")" "$HALF $label: stderr"
  t_eq "" "$(cat "$(half_log)")" "$HALF $label: no tool calls"
}

missing_pnpm() {
  local sysbin
  t_sandbox
  seed_web
  sysbin="$T_TMP/js-missing-bin"
  twin_sysbin "$sysbin" dirname cygpath
  label="missing pnpm"
  TWIN_PATH="$sysbin" twin js install
  each_half check_missing_pnpm
}

check_missing_pnpm() {
  local err
  err=$(tr -d '\r' < "$ERR")
  t_eq 1 "$RC" "$HALF $label: exit"
  case "$err" in
    "error: pnpm not found: install it"*) ;;
    *) t_fail "$HALF $label: stderr expected to start with 'error: pnpm not found: install it', actual '$err'" ;;
  esac
  t_eq "" "$(cat "$(half_log)")" "$HALF $label: no tool calls"
}

t_case help_everywhere help_everywhere
t_case usage_errors usage_errors
t_case commands_call_pnpm commands_call_pnpm
t_case check_runs_the_gate_in_order check_runs_the_gate_in_order
t_case check_stops_at_the_first_failure check_stops_at_the_first_failure
t_case tool_codes_become_1 tool_codes_become_1
t_case runs_in_web runs_in_web
t_case clean_removes_only_generated_folders clean_removes_only_generated_folders
t_case clean_twice_is_fine clean_twice_is_fine
t_case clean_resets_the_session_exit_code clean_resets_the_session_exit_code
t_case no_web_client no_web_client
t_case missing_pnpm missing_pnpm
t_done
