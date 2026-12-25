#!/usr/bin/env bash
set -euo pipefail

JS_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
. "$JS_DIR/scripts/lib/common.sh"

js_show_help() {
  cat <<'EOF'
js: run pnpm in web/ and check the web client.

USAGE
  ./js.sh <command>

COMMANDS
  install                 Install the web packages.
  update                  Update the web packages within package.json ranges.
  self-update             Update pnpm itself and move the packageManager pin in web/package.json.
  build                   Build the web client.
  check                   Run typecheck, lint, format:check, test and build, stopping at the first failure.
  clean                   Remove generated folders from web/ without pnpm.
  list                    List the web packages.
  audit                   Audit the web packages at high severity, the level CI uses.
  outdated                List outdated web packages.
  help                    Show this help.

OPTIONS
  none

EXAMPLES
  ./js.sh install
  ./js.sh check
  ./js.sh clean

EXIT CODES
  0  success
  1  failure; for audit and outdated, also means something was found
  2  usage error

MORE
  docs/scripts.md
EOF
}

js_usage_error() {
  local message=$1
  axon_usage_error './js.sh' "$message" || true
  exit 2
}

js_reject_args() {
  local command=$1
  shift
  if [ $# -gt 0 ]; then
    case "$1" in
      -*)
        js_usage_error "unknown option '$1' for $command"
        ;;
      *)
        js_usage_error "unexpected argument '$1'"
        ;;
    esac
  fi
}

js_require_web() {
  if [ ! -f "$AXON_ROOT/web/package.json" ]; then
    axon_err 'web/package.json not found; this checkout has no web client'
    exit 1
  fi
}

js_find_pnpm() {
  local found
  if found=$(command -v pnpm 2>/dev/null) && [ -n "$found" ]; then
    printf '%s\n' "$found"
    return 0
  fi
  axon_err 'pnpm not found: install it (winget install pnpm.pnpm, brew install pnpm, npm install -g pnpm)'
  return 1
}

js_run_pnpm() {
  local pnpm rc=0
  if ! pnpm=$(js_find_pnpm); then
    exit 1
  fi
  ( cd "$AXON_ROOT/web" && "$pnpm" ${@+"$@"} ) || rc=$?
  if [ "$rc" -ne 0 ]; then
    exit 1
  fi
}

js_check_command() {
  js_reject_args check ${@+"$@"}
  js_require_web
  local script
  for script in typecheck lint format:check test build; do
    js_run_pnpm run "$script"
  done
}

js_clean_command() {
  js_reject_args clean ${@+"$@"}
  js_require_web
  local name dir
  for name in node_modules dist coverage test-results playwright-report; do
    dir="$AXON_ROOT/web/$name"
    if [ -e "$dir" ] || [ -L "$dir" ]; then
      rm -rf "$dir"
      printf 'removed web/%s\n' "$name"
    fi
  done
}

js_main() {
  local command=${1-}
  if [ $# -eq 0 ] || [ -z "$command" ]; then
    js_show_help
    return 0
  fi
  shift
  case "$command" in
    help|-h|--help)
      js_show_help
      ;;
    install)
      js_reject_args install ${@+"$@"}
      js_require_web
      js_run_pnpm install
      ;;
    update)
      js_reject_args update ${@+"$@"}
      js_require_web
      js_run_pnpm update
      ;;
    self-update)
      js_reject_args self-update ${@+"$@"}
      js_require_web
      js_run_pnpm self-update
      ;;
    build)
      js_reject_args build ${@+"$@"}
      js_require_web
      js_run_pnpm run build
      ;;
    check)
      js_check_command "$@"
      ;;
    clean)
      js_clean_command "$@"
      ;;
    list)
      js_reject_args list ${@+"$@"}
      js_require_web
      js_run_pnpm list
      ;;
    audit)
      js_reject_args audit ${@+"$@"}
      js_require_web
      js_run_pnpm audit --audit-level high
      ;;
    outdated)
      js_reject_args outdated ${@+"$@"}
      js_require_web
      js_run_pnpm outdated
      ;;
    *)
      js_usage_error "unknown command '$command'"
      ;;
  esac
}

js_main "$@"
