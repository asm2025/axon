#!/usr/bin/env bash
# Shared helpers for the operator scripts. Sourced by vault.sh and its twins;
# every path is derived from this file's location, never from the environment.

AXON_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
AXON_VAULT_DIR="$AXON_ROOT/!ref/vault"
AXON_VAULT_ARCHIVE="$AXON_ROOT/!ref/vault.7z"
AXON_TMP_DIR="$AXON_ROOT/!tmp"
AXON_ENVIRONMENTS="development qa production"

axon_err() {
  printf 'error: %s\n' "$1" >&2
}

axon_usage_error() {
  local script=$1
  local message=$2
  axon_err "$message"
  printf "Run '%s help' for usage.\n" "$script" >&2
  return 2
}

axon_parse_env() {
  local value=${1-}
  local script=${2-}
  case "$value" in
    development|qa|production)
      printf '%s\n' "$value"
      return 0
      ;;
  esac
  if [ -z "$script" ]; then
    script="./$(basename "${0:-vault}")"
  fi
  axon_usage_error "$script" "unknown environment '$value'; expected development, qa or production"
  return 2
}

axon_vault_get() {
  local file=$1
  local key=$2
  if [ ! -f "$file" ]; then
    return 1
  fi
  local line bom first=1
  bom=$(printf '\357\273\277')
  while IFS= read -r line || [ -n "$line" ]; do
    if [ "$first" = 1 ]; then
      case "$line" in
        "$bom"*) line=${line#"$bom"} ;;
      esac
      first=0
    fi
    case "$line" in
      *$'\r') line=${line%$'\r'} ;;
    esac
    case "$line" in
      "$key"=*)
        printf '%s\n' "${line#*=}"
        return 0
        ;;
    esac
  done < "$file"
  return 1
}

axon_random_base62() {
  local length=$1
  local alphabet='0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz'
  local out="" bytes b idx count=0
  while [ "$count" -lt "$length" ]; do
    bytes=$(od -An -N64 -tu1 /dev/urandom)
    for b in $bytes; do
      if [ "$b" -lt 248 ]; then
        idx=$((b % 62))
        out="$out${alphabet:$idx:1}"
        count=$((count + 1))
        if [ "$count" -ge "$length" ]; then
          break
        fi
      fi
    done
  done
  printf '%s\n' "$out"
}

axon_random_base64() {
  local bytes=$1
  head -c "$bytes" /dev/urandom | base64 | tr -d '\n'
  printf '\n'
}

axon_sha256() {
  local file=$1
  local sum
  if [ ! -f "$file" ]; then
    axon_err "file not found: $file"
    return 1
  fi
  if command -v sha256sum >/dev/null 2>&1; then
    if ! sum=$(sha256sum < "$file"); then
      return 1
    fi
  elif command -v shasum >/dev/null 2>&1; then
    if ! sum=$(shasum -a 256 < "$file"); then
      return 1
    fi
  else
    axon_err "sha256sum or shasum not found"
    return 1
  fi
  printf '%s\n' "${sum%% *}"
}

axon_find_7z() {
  if [ -n "${AXON_7Z:-}" ]; then
    printf '%s\n' "$AXON_7Z"
    return 0
  fi
  local found
  if found=$(command -v 7z 2>/dev/null) && [ -n "$found" ]; then
    printf '%s\n' "$found"
    return 0
  fi
  if found=$(command -v 7zz 2>/dev/null) && [ -n "$found" ]; then
    printf '%s\n' "$found"
    return 0
  fi
  if [ -n "${PROGRAMFILES:-}" ] && command -v cygpath >/dev/null 2>&1; then
    local candidate
    candidate="$PROGRAMFILES/7-Zip/7z.exe"
    if [ -f "$candidate" ]; then
      cygpath -u "$candidate"
      return 0
    fi
  fi
  axon_err "7-Zip not found: install it (winget install 7zip.7zip, brew install sevenzip, apt install 7zip) or set AXON_7Z"
  return 1
}

axon_read_password() {
  local prompt=$1
  local password=""
  printf '%s: ' "$prompt" >&2
  if [ -t 0 ]; then
    if IFS= read -r -s password; then :; fi
    printf '\n' >&2
  else
    if IFS= read -r password; then :; fi
  fi
  case "$password" in
    *$'\r') password=${password%$'\r'} ;;
  esac
  if [ -z "$password" ]; then
    axon_err "no password given"
    return 1
  fi
  local LC_ALL=C
  case "$password" in
    *[!\ -~]*)
      axon_err "the password must be printable ASCII"
      return 1
      ;;
  esac
  printf '%s\n' "$password"
}
