#!/usr/bin/env bash
# Shared test harness: assertions, sandbox copies of the repository and the twin
# runner that runs the Bash and PowerShell halves of an operator script alike.

REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
# Git exports GIT_DIR and others to hooks and to `rebase --exec` in a linked worktree. They win over
# the current folder, so a test would commit to that repository instead of its sandbox.
# shellcheck disable=SC2046
unset $(git rev-parse --local-env-vars 2>/dev/null)
# PowerShell reports the real path of a folder, so the tests use it too. On macOS the temporary
# folder is behind a link (/var), and on Windows a long account name gives a short one (RUNNER~1).
T_TMP=$(cd "$(mktemp -d)" && pwd -P)
if command -v cygpath >/dev/null 2>&1; then
  T_TMP=$(cygpath -u "$(cygpath -lm "$T_TMP")")
fi
T_FAILURES="$T_TMP/failures"
T_FAILED=0
T_RAN=0
T_PS_RAN=0
mkdir -p "$T_TMP/cwd"

TWIN_BASH_BIN=$BASH
TWIN_PWSH_BIN=""
if command -v pwsh >/dev/null 2>&1; then
  HAVE_PWSH=1
  TWIN_PWSH_BIN=$(command -v pwsh)
else
  HAVE_PWSH=0
fi

if command -v cygpath >/dev/null 2>&1; then
  AXON_TEST_BASH=$(cygpath -w "$BASH")
else
  AXON_TEST_BASH=$BASH
fi
export AXON_TEST_BASH

if command -v timeout >/dev/null 2>&1; then
  TIMEOUT_BIN=$(command -v timeout)
else
  TIMEOUT_BIN=""
fi

SH_OUT="$T_TMP/sh.out"
SH_ERR="$T_TMP/sh.err"
SH_LOG="$T_TMP/sh.log"
PS_OUT="$T_TMP/ps.out"
PS_ERR="$T_TMP/ps.err"
PS_LOG="$T_TMP/ps.log"
SH_RC=""
PS_RC=""
SB_SH=""
SB_PS=""
SEED=""

cleanup_tmp() {
  rm -rf "$T_TMP"
}
trap cleanup_tmp EXIT INT TERM HUP

t_fail() {
  printf '%s\n' "$1" >> "$T_FAILURES"
}

t_eq() {
  if [ "$1" != "$2" ]; then
    t_fail "$3: expected '$1', actual '$2'"
  fi
}

t_match() {
  if ! printf '%s\n' "$2" | grep -Eq -- "$1"; then
    t_fail "$3: expected to match /$1/, actual '$2'"
  fi
}

t_not_contains() {
  case "$2" in
    *"$1"*) t_fail "$3: expected not to contain '$1', actual '$2'" ;;
  esac
}

t_true() {
  local msg=$1
  shift
  if ! "$@"; then
    t_fail "$msg: command failed: $*"
  fi
}

t_file() {
  if [ ! -f "$1" ]; then
    t_fail "expected file: $1"
  fi
}

t_no_file() {
  if [ -e "$1" ]; then
    t_fail "expected no file: $1"
  fi
}

t_case() {
  local name=$1
  local fn=$2
  local rc=0
  : > "$T_FAILURES"
  ( "$fn" ) || rc=$?
  if [ "$rc" -ne 0 ] && [ ! -s "$T_FAILURES" ]; then
    t_fail "case exited with status $rc"
  fi
  if [ -s "$T_FAILURES" ]; then
    printf 'FAIL %s\n' "$name"
    while IFS= read -r line; do
      printf '  %s\n' "$line"
    done < "$T_FAILURES"
    T_FAILED=$((T_FAILED + 1))
  else
    printf 'ok %s\n' "$name"
  fi
  T_RAN=$((T_RAN + 1))
}

t_skip() {
  printf '%s\n' "$1"
  exit 77
}

t_done() {
  if [ "$T_FAILED" -gt 0 ]; then
    exit 1
  fi
  exit 0
}

t_sandbox() {
  SEED=$(mktemp -d "$T_TMP/seed.XXXXXX")
  for f in "$REPO"/*.sh "$REPO"/*.ps1; do
    [ -e "$f" ] || continue
    cp "$f" "$SEED/"
  done
  if [ -d "$REPO/scripts" ]; then
    cp -R "$REPO/scripts" "$SEED/scripts"
  fi
  mkdir -p "$SEED/tests/scripts"
  cp -R "$REPO/tests/scripts/fixtures" "$SEED/tests/scripts/fixtures"
  mkdir -p "$SEED/!tmp"
  : > "$SEED/!tmp/.gitkeep"
  if [ -f "$REPO/backend/Cargo.lock" ]; then
    mkdir -p "$SEED/backend"
    cp "$REPO/backend/Cargo.lock" "$SEED/backend/Cargo.lock"
  fi
  if [ -f "$REPO/backend/crates/data/migrations/0001_InitialSchema.sql" ]; then
    mkdir -p "$SEED/backend/crates/data/migrations"
    cp "$REPO/backend/crates/data/migrations/0001_InitialSchema.sql"       "$SEED/backend/crates/data/migrations/0001_InitialSchema.sql"
  fi
}

twin_translate_arg() {
  case "$1" in
    --help|-h)
      printf '%s' "$1"
      return
      ;;
  esac
  case "$1" in
    --*)
      local s=${1#--}
      local out="-"
      local part first rest first_up
      while :; do
        case "$s" in
          *-*)
            part=${s%%-*}
            s=${s#*-}
            ;;
          *)
            part=$s
            s=""
            ;;
        esac
        first=${part%"${part#?}"}
        rest=${part#?}
        first_up=$(printf '%s' "$first" | tr '[:lower:]' '[:upper:]')
        out="$out$first_up$rest"
        [ -n "$s" ] || break
      done
      printf '%s' "$out"
      ;;
    *)
      printf '%s' "$1"
      ;;
  esac
}

twin_native_path() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -w "$1"
  else
    printf '%s' "$1"
  fi
}

twin_replace_all() {
  local text=$1
  local search=$2
  local repl=$3
  local out=""
  if [ -z "$search" ]; then
    printf '%s' "$text"
    return
  fi
  while :; do
    case "$text" in
      *"$search"*)
        out="$out${text%%"$search"*}$repl"
        text=${text#*"$search"}
        ;;
      *)
        out="$out$text"
        break
        ;;
    esac
  done
  printf '%s' "$out"
}

canon_path() {
  local p
  p=$(cd "$1" && pwd -P) || return 1
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -m "$p"
  else
    printf '%s\n' "$p"
  fi
}

twin_replace_spellings() {
  local text=$1
  local target=$2
  local repl=$3
  local w m b
  text=$(twin_replace_all "$text" "$target" "$repl")
  if command -v cygpath >/dev/null 2>&1; then
    w=$(cygpath -w "$target" 2>/dev/null || true)
    m=$(cygpath -m "$target" 2>/dev/null || true)
    if [ -n "$w" ]; then
      text=$(twin_replace_all "$text" "$w" "$repl")
    fi
    if [ -n "$m" ]; then
      text=$(twin_replace_all "$text" "$m" "$repl")
    fi
  fi
  b=$(printf '%s' "$target" | tr '/' '\\')
  if [ "$b" != "$target" ]; then
    text=$(twin_replace_all "$text" "$b" "$repl")
  fi
  printf '%s' "$text"
}

twin_norm_log() {
  local log=$1
  local root=$2
  local text
  text=$(cat "$log")
  text=$(twin_replace_spellings "$text" "$root" '<root>')
  text=$(twin_replace_spellings "$text" "$T_TMP/home-sh" '<HOME>')
  text=$(twin_replace_spellings "$text" "$T_TMP/home-ps" '<HOME>')
  printf '%s' "$text"
}

twin_shell_quote() {
  local s=$1
  local out="'"
  while :; do
    case "$s" in
      *\'*)
        out="$out${s%%\'*}'\\''"
        s=${s#*\'}
        ;;
      *)
        out="$out$s'"
        break
        ;;
    esac
  done
  printf '%s' "$out"
}

twin_fake() {
  local dir=$1
  local name=$2
  local bash_q core_q name_q
  mkdir -p "$dir"
  bash_q=$(twin_shell_quote "$TWIN_BASH_BIN")
  core_q=$(twin_shell_quote "$REPO/tests/scripts/fakes/_core.sh")
  name_q=$(twin_shell_quote "$name")
  {
    printf '#!%s\n' "$TWIN_BASH_BIN"
    printf 'exec %s %s %s "$@"\n' "$bash_q" "$core_q" "$name_q"
  } > "$dir/$name"
  chmod +x "$dir/$name"
  {
    printf '%s\n' "\$env:MSYS_NO_PATHCONV = '1'"
    printf '%s\n' "\$input | & \$env:AXON_TEST_BASH (Join-Path \$PSScriptRoot '$name') @args"
    printf '%s\n' 'exit $LASTEXITCODE'
  } > "$dir/$name.ps1"
}

twin_sysbin() {
  local dir=$1
  shift
  local tool found q
  mkdir -p "$dir"
  for tool in "$@"; do
    found=$(command -v "$tool" 2>/dev/null) || continue
    [ -n "$found" ] || continue
    q=$(twin_shell_quote "$found")
    {
      printf '#!%s\n' "$TWIN_BASH_BIN"
      printf 'exec %s "$@"\n' "$q"
    } > "$dir/$tool"
    chmod +x "$dir/$tool"
  done
}

twin_prepare_env() {
  local name target
  for name in ADMIN_DATABASE_URL PGPASSWORD DATABASE_URL AXON_HOSTS_FILE; do
    unset "$name"
  done
  for name in $(compgen -e); do
    case "$name" in
      AXON_DOCTOR_*|AXON__SERVER__*|AXON__AUTH__*|AXON_WEB_*|AXON_SERVER_IMAGE|AXON_VERSION|AXON_GIT_SHA)
        unset "$name"
        ;;
    esac
  done
  for name in $(compgen -e); do
    case "$name" in
      TWIN_ENV_*)
        target=${name#TWIN_ENV_}
        export "$target=${!name}"
        unset "$name"
        ;;
    esac
  done
}

twin_run() {
  local script=$1
  shift
  local sh_args ps_args a ps_script native stdin_src
  sh_args=("$@")
  ps_args=()
  local bypass_ps=0
  if [ "$script" = db ] && [ $# -ge 1 ] && [ "${1-}" = test ]; then
    bypass_ps=1
  fi
  for a in "$@"; do
    if [ "$bypass_ps" = 1 ]; then
      ps_args[${#ps_args[@]}]="$a"
    else
      ps_args[${#ps_args[@]}]=$(twin_translate_arg "$a")
    fi
  done

  : > "$SH_OUT"
  : > "$SH_ERR"
  : > "$SH_LOG"
  : > "$PS_OUT"
  : > "$PS_ERR"
  : > "$PS_LOG"

  mkdir -p "$T_TMP/cwd" "$T_TMP/home-sh" "$T_TMP/home-ps"
  rm -rf "$T_TMP/fake-state-sh" "$T_TMP/fake-state-ps"
  mkdir -p "$T_TMP/fake-state-sh" "$T_TMP/fake-state-ps"
  if [ -n "${TWIN_STDIN-}" ]; then
    printf '%s' "$TWIN_STDIN" > "$T_TMP/twin-stdin"
    stdin_src="$T_TMP/twin-stdin"
  else
    stdin_src="/dev/null"
  fi

  (
    cd "$T_TMP/cwd" || exit 90
    twin_prepare_env
    unset AXON_7Z
    if [ "${TWIN_AXON_7Z+x}" = x ]; then
      AXON_7Z=$TWIN_AXON_7Z
      export AXON_7Z
    fi
    unset AXON_DOCKER
    if [ "${TWIN_AXON_DOCKER+x}" = x ]; then
      AXON_DOCKER=$TWIN_AXON_DOCKER
      export AXON_DOCKER
    fi
    unset AXON_ENV
    if [ "${TWIN_AXON_ENV+x}" = x ]; then
      AXON_ENV=$TWIN_AXON_ENV
      export AXON_ENV
    fi
    unset AXON_OPENSSL
    if [ "${TWIN_AXON_OPENSSL+x}" = x ]; then
      AXON_OPENSSL=$TWIN_AXON_OPENSSL
      export AXON_OPENSSL
    fi
    unset AXON_CERT_DIR
    if [ "${TWIN_AXON_CERT_DIR+x}" = x ]; then
      AXON_CERT_DIR=$TWIN_AXON_CERT_DIR
      export AXON_CERT_DIR
    fi
    if [ -n "${TWIN_CERT_DIR_REL-}" ]; then
      AXON_CERT_DIR="$SB_SH/$TWIN_CERT_DIR_REL"
      export AXON_CERT_DIR
    fi
    unset AXON_OS
    if [ "${TWIN_AXON_OS+x}" = x ]; then
      AXON_OS=$TWIN_AXON_OS
      export AXON_OS
    fi
    unset AXON_SUDO
    if [ "${TWIN_AXON_SUDO+x}" = x ]; then
      AXON_SUDO=$TWIN_AXON_SUDO
      export AXON_SUDO
    fi
    unset MSYS_NO_PATHCONV
    export HOME="$T_TMP/home-sh"
    if [ "${TWIN_PATH+x}" = x ]; then
      export PATH="$TWIN_PATH"
    else
      export PATH="$REPO/tests/scripts/fakes:$PATH"
    fi
    export AXON_FAKE_LOG="$SH_LOG"
    export AXON_FAKE_STATE="$T_TMP/fake-state-sh"
    export TWIN_SANDBOX_ROOT="$SB_SH"
    if [ -n "$TIMEOUT_BIN" ]; then
      "$TIMEOUT_BIN" 120 "$TWIN_BASH_BIN" "$SB_SH/$script.sh" ${sh_args[@]+"${sh_args[@]}"}
    else
      "$TWIN_BASH_BIN" "$SB_SH/$script.sh" ${sh_args[@]+"${sh_args[@]}"}
    fi
  ) < "$stdin_src" > "$SH_OUT" 2> "$SH_ERR"
  SH_RC=$?
  if [ "$SH_RC" = 124 ]; then
    t_fail "sh timed out"
  fi

  T_PS_RAN=0
  PS_RC=""
  if [ "$HAVE_PWSH" = 1 ]; then
    T_PS_RAN=1
    ps_script="$SB_PS/$script.ps1"
    native=$(twin_native_path "$ps_script")
    (
      cd "$T_TMP/cwd" || exit 90
      twin_prepare_env
      unset AXON_7Z
      if [ "${TWIN_AXON_7Z+x}" = x ]; then
        AXON_7Z=$TWIN_AXON_7Z
        export AXON_7Z
      fi
      unset AXON_DOCKER
      if [ "${TWIN_AXON_DOCKER+x}" = x ]; then
        AXON_DOCKER=$TWIN_AXON_DOCKER
        export AXON_DOCKER
      fi
      unset AXON_ENV
      if [ "${TWIN_AXON_ENV+x}" = x ]; then
        AXON_ENV=$TWIN_AXON_ENV
        export AXON_ENV
      fi
      unset AXON_OPENSSL
      if [ "${TWIN_AXON_OPENSSL+x}" = x ]; then
        AXON_OPENSSL=$TWIN_AXON_OPENSSL
        export AXON_OPENSSL
      fi
      unset AXON_CERT_DIR
      if [ "${TWIN_AXON_CERT_DIR+x}" = x ]; then
        AXON_CERT_DIR=$TWIN_AXON_CERT_DIR
        export AXON_CERT_DIR
      fi
      if [ -n "${TWIN_CERT_DIR_REL-}" ]; then
        AXON_CERT_DIR="$(twin_native_path "$SB_PS/$TWIN_CERT_DIR_REL")"
        export AXON_CERT_DIR
      fi
      unset AXON_OS
      if [ "${TWIN_AXON_OS+x}" = x ]; then
        AXON_OS=$TWIN_AXON_OS
        export AXON_OS
      fi
      unset AXON_SUDO
      if [ "${TWIN_AXON_SUDO+x}" = x ]; then
        AXON_SUDO=$TWIN_AXON_SUDO
        export AXON_SUDO
      fi
      unset MSYS_NO_PATHCONV
      export HOME="$(twin_native_path "$T_TMP/home-ps")"
      if [ "${TWIN_PATH+x}" = x ]; then
        export PATH="$TWIN_PATH"
      else
        export PATH="$REPO/tests/scripts/fakes:$PATH"
      fi
      export AXON_FAKE_LOG="$PS_LOG"
      export AXON_FAKE_STATE="$T_TMP/fake-state-ps"
      export TWIN_SANDBOX_ROOT="$SB_PS"
      if [ -n "$TIMEOUT_BIN" ]; then
        MSYS2_ARG_CONV_EXCL='*' MSYS2_ENV_CONV_EXCL='*' \
          "$TIMEOUT_BIN" 120 "$TWIN_PWSH_BIN" -NoProfile -NonInteractive -File "$native" ${ps_args[@]+"${ps_args[@]}"}
      else
        MSYS2_ARG_CONV_EXCL='*' MSYS2_ENV_CONV_EXCL='*' \
          "$TWIN_PWSH_BIN" -NoProfile -NonInteractive -File "$native" ${ps_args[@]+"${ps_args[@]}"}
      fi
    ) < "$stdin_src" > "$PS_OUT" 2> "$PS_ERR"
    PS_RC=$?
    if [ "$PS_RC" = 124 ]; then
      t_fail "ps timed out"
    fi
    if [ "$SH_RC" != "$PS_RC" ]; then
      t_fail "exit codes differ: sh=$SH_RC ps=$PS_RC"
    fi
    local sh_log ps_log
    sh_log=$(twin_norm_log "$SH_LOG" "$SB_SH")
    ps_log=$(twin_norm_log "$PS_LOG" "$SB_PS")
    if [ "$sh_log" != "$ps_log" ]; then
      t_fail "tool-call logs differ: sh=[$sh_log] ps=[$ps_log]"
    fi
  fi
}

twin() {
  local script=$1
  shift
  local sh_prefix="sh" ps_prefix="ps"
  if [ -n "${TWIN_SANDBOX_TAG-}" ]; then
    sh_prefix=$TWIN_SANDBOX_TAG
    ps_prefix=$TWIN_SANDBOX_TAG
  fi
  SB_SH=$(mktemp -d "$T_TMP/$sh_prefix.XXXXXX")
  SB_PS=$(mktemp -d "$T_TMP/$ps_prefix.XXXXXX")
  cp -R "$SEED"/. "$SB_SH"/
  cp -R "$SEED"/. "$SB_PS"/
  twin_run "$script" "$@"
}

twin_continue() {
  local script=$1
  shift
  twin_run "$script" "$@"
}

each_half() {
  local fn=$1
  HALF=sh
  SB=$SB_SH
  RC=$SH_RC
  OUT=$SH_OUT
  ERR=$SH_ERR
  "$fn"
  if [ "$HAVE_PWSH" = 1 ] && [ "$T_PS_RAN" = 1 ]; then
    HALF=ps
    SB=$SB_PS
    RC=$PS_RC
    OUT=$PS_OUT
    ERR=$PS_ERR
    "$fn"
  fi
}

# The tool log of the half that each_half is running.
half_log() {
  if [ "$HALF" = sh ]; then
    printf '%s' "$SH_LOG"
  else
    printf '%s' "$PS_LOG"
  fi
}
