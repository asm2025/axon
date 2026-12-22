#!/usr/bin/env bash
# Tests for doctor.{sh,ps1}: help, selection, tools and status aggregation.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

half_log() {
  if [ "$HALF" = sh ]; then
    printf '%s' "$SH_LOG"
  else
    printf '%s' "$PS_LOG"
  fi
}

setup_bins() {
  SYSBIN="$T_TMP/doctor-sysbin"
  TOOLBIN="$T_TMP/doctor-toolbin"
  PROG_EMPTY="$T_TMP/doctor-empty-programs"
  TOOL_FAKE_DIR="$T_TMP/doctor-tool-fakes"
  mkdir -p "$PROG_EMPTY" "$TOOL_FAKE_DIR"
  if [ ! -d "$SYSBIN" ]; then
    twin_sysbin "$SYSBIN" dirname tr sed cat mkdir grep cut head tail wc ls uname cygpath printenv env date rm basename sha256sum
  fi
}

reset_tools() {
  rm -rf "$TOOLBIN"
  mkdir -p "$TOOLBIN"
  rm -f "$TOOL_FAKE_DIR"/*
}

add_tool() {
  twin_fake "$TOOLBIN" "$1"
}

add_all_tools() {
  local tool
  for tool in docker cargo sqlx 7z openssl pnpm flutter; do
    add_tool "$tool"
  done
}

write_tool_responses() {
  printf 'Docker version 29.0.0\n' > "$TOOL_FAKE_DIR/docker.version.stdout"
  printf 'Docker Compose version v2.30.0\n' > "$TOOL_FAKE_DIR/docker.compose.stdout"
  printf 'cargo 1.100.1\n' > "$TOOL_FAKE_DIR/cargo.version.stdout"
  printf 'sqlx-cli 0.9.1\n' > "$TOOL_FAKE_DIR/sqlx.version.stdout"
  printf '7-Zip 26.00\n' > "$TOOL_FAKE_DIR/7z.i.stdout"
  printf 'OpenSSL 3.5.7\n' > "$TOOL_FAKE_DIR/openssl.version.stdout"
  printf '10.0.0\n' > "$TOOL_FAKE_DIR/pnpm.version.stdout"
  printf 'Flutter 3.35.0 • channel stable\n' > "$TOOL_FAKE_DIR/flutter.version.stdout"
}

run_tools() {
  local filter=$1
  AXON_FAKE_DIR="$TOOL_FAKE_DIR" TWIN_PATH="$TOOLBIN:$SYSBIN" \
    PROGRAMFILES="$PROG_EMPTY" ProgramFiles="$PROG_EMPTY" ProgramW6432="$PROG_EMPTY" \
    TWIN_ENV_AXON_DOCTOR_ONLY="$filter" twin doctor check development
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

doctor_cli_help_and_usage() {
  local a ps_norm sh_norm
  setup_bins
  t_sandbox
  for a in help -h --help ''; do
    if [ -n "$a" ]; then
      twin doctor "$a"
    else
      twin doctor
    fi
    each_half check_help_sections
    each_half check_help_alignment
    if [ "$HAVE_PWSH" = 1 ]; then
      ps_norm=$(sed -e 's#\./doctor\.ps1#./doctor.sh#g' \
        -e "s#[$]env:\([A-Z_]*\) = '\([^']*\)'; #\1=\2 #" "$PS_OUT" | tr -s ' ' | tr -d '\r')
      sh_norm=$(tr -s ' ' < "$SH_OUT" | tr -d '\r')
      t_eq "$sh_norm" "$ps_norm" "PowerShell help matches bash (${a:-no command})"
    fi
  done
  twin doctor bogus
  each_half check_doctor_usage
  twin doctor check staging
  each_half check_doctor_usage
  twin doctor check development extra
  each_half check_doctor_usage
  twin doctor check --force
  each_half check_doctor_usage
}

check_doctor_usage() {
  local expected_script="./doctor.sh"
  if [ "$HALF" = ps ]; then
    expected_script="./doctor.ps1"
  fi
  t_eq 2 "$RC" "$HALF usage exit"
  t_eq "" "$(cat "$(half_log)")" "$HALF usage no tool calls"
  t_match "Run '$expected_script help' for usage\." "$(tr -d '\r' < "$ERR")" "$HALF usage hint"
}

check_order_rows() {
  local expected=$1 out names
  out=$(tr -d '\r' < "$OUT")
  names=$(printf '%s\n' "$out" | awk 'NF >= 2 { print $2 }' | tr '\n' ' ')
  names=${names% }
  t_eq "$expected" "$names" "$HALF row order"
}

tool_matrix() {
  setup_bins
  t_sandbox

  reset_tools
  add_all_tools
  write_tool_responses
  run_tools tools
  each_half check_all_tools
  each_half check_tools_row_order

  reset_tools
  write_tool_responses
  add_tool docker
  add_tool cargo
  add_tool sqlx
  add_tool 7z
  add_tool openssl
  run_tools tools
  each_half check_optional_missing
  each_half check_tools_row_order

  reset_tools
  write_tool_responses
  add_tool cargo
  add_tool sqlx
  add_tool 7z
  add_tool openssl
  add_tool pnpm
  add_tool flutter
  run_tools tools
  each_half check_missing_docker
  each_half check_tools_row_order

  reset_tools
  write_tool_responses
  add_tool docker
  add_tool sqlx
  run_tools tools
  each_half check_missing_required_tools
  each_half check_tools_row_order

  t_sandbox
  reset_tools
  add_all_tools
  write_tool_responses
  printf 'sqlx-cli 0.9.0\n' > "$TOOL_FAKE_DIR/sqlx.version.stdout"
  printf 'Flutter 3.34.1 • channel stable\n' > "$TOOL_FAKE_DIR/flutter.version.stdout"
  mkdir -p "$SEED/app"
  printf 'environment:\n  flutter: 3.35.0\n' > "$SEED/app/pubspec.yaml"
  run_tools tools
  each_half check_version_mismatches

  t_sandbox
  reset_tools
  add_all_tools
  write_tool_responses
  printf 'Flutter 3.34.1 • channel stable\n' > "$TOOL_FAKE_DIR/flutter.version.stdout"
  run_tools tools
  each_half check_no_pubspec_comparison
}

check_all_tools() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF all tools exit"
  t_eq 7 "$(printf '%s\n' "$out" | grep -c '^PASS ')" "$HALF all tools pass rows"
  t_not_contains 'FAIL ' "$out" "$HALF all tools no fail"
  t_not_contains 'WARN ' "$out" "$HALF all tools no warn"
}

check_tools_row_order() {
  check_order_rows 'docker cargo sqlx 7z openssl pnpm flutter'
}

check_optional_missing() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF optional missing exit 0"
  t_match '^WARN pnpm .*fix:' "$out" "$HALF optional pnpm warn with fix"
  t_match '^WARN flutter .*fix:' "$out" "$HALF optional flutter warn with fix"
  t_eq 5 "$(printf '%s\n' "$out" | grep -c '^PASS ')" "$HALF required tools still pass"
}

check_missing_docker() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 1 "$RC" "$HALF missing docker exit 1"
  t_match '^FAIL docker .*fix:' "$out" "$HALF missing docker fails with fix"
  t_match '^PASS cargo ' "$out" "$HALF checks continue after missing docker"
  t_match '^PASS sqlx ' "$out" "$HALF sqlx continues after missing docker"
}

check_missing_required_tools() {
  local out fixes
  out=$(tr -d '\r' < "$OUT")
  t_eq 1 "$RC" "$HALF missing required tools exit 1"
  t_match '^PASS docker ' "$out" "$HALF docker present"
  t_match '^FAIL cargo .*fix:' "$out" "$HALF cargo fail with fix"
  t_match '^PASS sqlx ' "$out" "$HALF sqlx present"
  t_match '^FAIL 7z .*fix:' "$out" "$HALF 7z fail with fix"
  t_match '^FAIL openssl .*fix:' "$out" "$HALF openssl fail with fix"
  t_match '^WARN pnpm .*fix:' "$out" "$HALF pnpm warn with fix"
  t_match '^WARN flutter .*fix:' "$out" "$HALF flutter warn with fix"
  fixes=$(printf '%s\n' "$out" | grep -E '^(FAIL|WARN) ' | grep -c 'fix:' || true)
  t_eq 5 "$fixes" "$HALF every failing or warning row names a fix"
}

check_version_mismatches() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 1 "$RC" "$HALF version mismatch exit 1"
  t_match '^FAIL sqlx .*0\.9\.0.*fix: cargo install sqlx-cli --version 0\.9\.1 --locked' "$out" \
    "$HALF sqlx version mismatch fix"
  t_match '^WARN flutter .*3\.34\.1.*3\.35\.0.*fix: install Flutter 3\.35\.0' "$out" \
    "$HALF flutter version mismatch fix"
  t_match '^PASS docker ' "$out" "$HALF other tools still pass"
}

check_no_pubspec_comparison() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF no pubspec exit 0"
  t_match '^PASS flutter ' "$out" "$HALF no pubspec performs no version comparison"
}

check_usage_failure() {
  local err log
  err=$(tr -d '\r' < "$ERR")
  log=$(cat "$(half_log)")
  t_eq 2 "$RC" "$HALF $USAGE_LABEL exit 2"
  t_eq "" "$(tr -d '\r' < "$OUT")" "$HALF $USAGE_LABEL no rows"
  t_eq "" "$log" "$HALF $USAGE_LABEL no tool calls"
  t_match "$USAGE_ERR" "$err" "$HALF $USAGE_LABEL message"
}

expect_usage_error() {
  local label=$1 err=$2 filter=$3 offline=$4 env_name=${5:-development}
  USAGE_LABEL=$label
  USAGE_ERR=$err
  if [ "$offline" = "__UNSET__" ]; then
    TWIN_PATH="$SYSBIN" TWIN_ENV_AXON_DOCTOR_ONLY="$filter" \
      twin doctor check "$env_name"
  else
    TWIN_PATH="$SYSBIN" TWIN_ENV_AXON_DOCTOR_ONLY="$filter" \
      TWIN_ENV_AXON_DOCTOR_OFFLINE="$offline" \
      twin doctor check "$env_name"
  fi
  each_half check_usage_failure
}

selection_and_exit() {
  setup_bins
  t_sandbox
  reset_tools
  add_all_tools
  write_tool_responses

  TWIN_ENV_AXON_DOCTOR_ONLY='flutter,pnpm' AXON_FAKE_DIR="$TOOL_FAKE_DIR" \
    TWIN_PATH="$TOOLBIN:$SYSBIN" PROGRAMFILES="$PROG_EMPTY" ProgramFiles="$PROG_EMPTY" ProgramW6432="$PROG_EMPTY" \
    twin doctor check development
  each_half check_selected_order

  TWIN_ENV_AXON_DOCTOR_ONLY=cargo AXON_FAKE_DIR="$TOOL_FAKE_DIR" \
    TWIN_PATH="$TOOLBIN:$SYSBIN" PROGRAMFILES="$PROG_EMPTY" ProgramFiles="$PROG_EMPTY" ProgramW6432="$PROG_EMPTY" \
    twin_continue doctor check development
  each_half check_single_tool_selected

  expect_usage_error 'empty filter' 'empty check name' '' '__UNSET__'
  expect_usage_error 'trailing comma' 'empty check name' 'tools,' '__UNSET__'
  expect_usage_error 'leading comma' 'empty check name' ',tools' '__UNSET__'
  expect_usage_error 'double comma' 'empty check name' 'tools,,vault' '__UNSET__'
  expect_usage_error 'unknown filter' 'unknown or inapplicable check' bogus '__UNSET__'
  expect_usage_error 'qa certificate filter' 'unknown or inapplicable check' certificate '__UNSET__' qa
  expect_usage_error 'dev deployment filter' 'unknown or inapplicable check' deployment '__UNSET__' development
  expect_usage_error 'qa tools filter' 'unknown or inapplicable check' tools '__UNSET__' qa
  expect_usage_error 'bad offline value 2' 'AXON_DOCTOR_OFFLINE' tools 2
  expect_usage_error 'bad offline value yes' 'AXON_DOCTOR_OFFLINE' tools yes
}

check_selected_order() {
  local log
  log=$(cat "$(half_log)")
  t_eq 0 "$RC" "$HALF selected optional exit 0"
  check_order_rows 'pnpm flutter'
  t_match $'pnpm\t--version' "$log" "$HALF selected pnpm called"
  t_match 'flutter	--version	--suppress-analytics' "$log" "$HALF selected flutter called"
  case "$log" in
    *docker*) t_fail "$HALF unselected docker was called" ;;
  esac
}

check_single_tool_selected() {
  local log
  log=$(cat "$(half_log)")
  t_eq 0 "$RC" "$HALF single cargo exit 0"
  check_order_rows 'cargo'
  t_match 'cargo	--version' "$log" "$HALF single cargo called"
  case "$log" in
    *sqlx*) t_fail "$HALF unselected sqlx was called" ;;
  esac
}

t_case doctor_cli_help_and_usage doctor_cli_help_and_usage
t_case tool_matrix tool_matrix
t_case selection_and_exit selection_and_exit
t_done
