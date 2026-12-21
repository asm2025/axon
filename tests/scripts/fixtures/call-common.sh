#!/usr/bin/env bash
. "$(dirname "${BASH_SOURCE[0]}")/../../../scripts/lib/common.sh"
op=${1-}
shift || true
case "$op" in
  env) axon_parse_env "${1-}"; exit $? ;;
  vault-get) axon_vault_get "${1-}" "${2-}"; exit $? ;;
  cwd-vault-get) ( cd "${1-}" && axon_vault_get "${2-}" "${3-}" ); exit $? ;;
  base62) axon_random_base62 "${1-}"; exit $? ;;
  base64) axon_random_base64 "${1-}"; exit $? ;;
  sha256) axon_sha256 "${1-}"; exit $? ;;
  cwd-sha256) ( cd "${1-}" && axon_sha256 "${2-}" ); exit $? ;;
  find-7z) axon_find_7z; exit $? ;;
  password) axon_read_password "Password"; exit $? ;;
  *) printf 'unknown op: %s\n' "$op" >&2; exit 2 ;;
esac
