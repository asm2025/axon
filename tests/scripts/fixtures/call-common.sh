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
  find-docker) axon_docker; exit $? ;;
  cert-dir) axon_cert_dir; exit $? ;;
  find-openssl) axon_find_openssl; exit $? ;;
  compose-files) axon_compose_files "${1-}"; exit $? ;;
  compose) axon_compose ${@+"$@"}; exit $? ;;
  compose-restore)
    rc=0
    axon_compose ${@+"$@"} || rc=$?
    if [ "${AXON_ENV+x}" = x ]; then
      printf 'AFTER_ENV=%s\n' "$AXON_ENV"
    else
      printf 'AFTER_ENV=__UNSET__\n'
    fi
    printf 'AFTER_CWD=%s\n' "$PWD"
    exit "$rc"
    ;;
  docker-exec) axon_docker_exec ${@+"$@"}; exit $? ;;
  confirm)
    expected=${1-}
    axon_confirm "Type '$expected' to confirm" "$expected"
    exit $?
    ;;
  check-postgres-env) axon_check_postgres_env "${1-}" "${2-}"; exit $? ;;
  dev-url) axon_dev_db_url; exit $? ;;
  dev-port) axon_check_dev_port "${1-}"; exit $? ;;
  pg-local)
    db=${1-}
    tool=${2-}
    shift 2 || true
    axon_pg_local "$db" "$tool" ${@+"$@"}
    exit $?
    ;;
  password) axon_read_password "Password"; exit $? ;;
  *) printf 'unknown op: %s\n' "$op" >&2; exit 2 ;;
esac
