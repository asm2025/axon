#!/usr/bin/env bash
set -euo pipefail
umask 077

VAULT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
. "$VAULT_DIR/scripts/lib/common.sh"

vault_show_help() {
  cat <<'EOF'
vault: the encrypted secrets archive !ref/vault.7z and the folders !ref/vault/<env>/ extracted from it.

USAGE
  ./vault.sh <command> [options]

COMMANDS
  init [env] [--force]    Write every missing vault file and key; all environments when env is left out.
  unpack [--force]        Extract !ref/vault.7z into !ref/vault/.
  pack [--new-password] [--force]
                          Pack !ref/vault/ into !ref/vault.7z.
  check                   Compare !ref/vault.7z with !ref/vault/ by SHA-256.
  help                    Show this help.

OPTIONS
  --force                 init: write an environment that the archive holds but that is not unpacked.
                          unpack: replace extracted files that differ from the archive or exist only on disk.
                          pack: drop files that are in the archive but no longer on disk.
  --new-password          pack: change the archive password (asked twice).

EXAMPLES
  ./vault.sh init development
  ./vault.sh unpack
  ./vault.sh pack
  ./vault.sh check

EXIT CODES
  0  success
  1  refused, wrong password or failure
  2  usage error
  3  check found a difference between the archive and the extracted files

MORE
  docs/scripts.md
EOF
}

vault_usage_error() {
  local message=$1
  axon_usage_error './vault.sh' "$message" || true
  exit 2
}

VAULT_INIT_CHANGED=0

vault_apply_file() {
  local env=$1
  local file=$2
  shift 2
  local dir="$AXON_VAULT_DIR/$env"
  local target="$dir/$file"
  local existed=0
  if [ -f "$target" ]; then
    existed=1
  fi
  local lines
  lines=()
  local n=0 line bom first=1
  if [ "$existed" = 1 ]; then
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
      lines[$n]="$line"
      n=$((n + 1))
    done < "$target"
  fi

  local changed_keys="" key value i found idx current
  while [ $# -gt 0 ]; do
    key=$1
    value=$2
    shift 2
    found=0
    idx=-1
    i=0
    while [ "$i" -lt "$n" ]; do
      case "${lines[$i]}" in
        "$key"=*)
          idx=$i
          found=1
          break
          ;;
      esac
      i=$((i + 1))
    done
    if [ "$found" = 1 ]; then
      current=${lines[$idx]#*=}
      if [ -z "$current" ]; then
        lines[$idx]="$key=$value"
        changed_keys="${changed_keys:+$changed_keys, }$key"
      fi
    else
      lines[$n]="$key=$value"
      n=$((n + 1))
      changed_keys="${changed_keys:+$changed_keys, }$key"
    fi
  done

  if [ -z "$changed_keys" ]; then
    return 0
  fi
  VAULT_INIT_CHANGED=1
  local tmp
  tmp=$(mktemp "$dir/.$file.XXXXXX")
  {
    i=0
    while [ "$i" -lt "$n" ]; do
      printf '%s\n' "${lines[$i]}"
      i=$((i + 1))
    done
  } > "$tmp"
  mv -f "$tmp" "$target"
  if [ "$existed" = 1 ]; then
    printf 'updated %s/%s: %s\n' "$env" "$file" "$changed_keys"
  else
    printf 'created %s/%s\n' "$env" "$file"
  fi
}

vault_init_env() {
  local env=$1
  VAULT_INIT_CHANGED=0
  local dir="$AXON_VAULT_DIR/$env"
  if [ ! -d "$dir" ]; then
    mkdir -p "$dir"
  fi

  local pg_pass pg_user pg_password crypto api
  pg_pass=$(axon_random_base62 43)
  vault_apply_file "$env" postgres.env \
    POSTGRES_USER postgres \
    POSTGRES_PASSWORD "$pg_pass"

  pg_user=$(axon_vault_get "$dir/postgres.env" POSTGRES_USER)
  pg_password=$(axon_vault_get "$dir/postgres.env" POSTGRES_PASSWORD)

  crypto="v1:$(axon_random_base64 32)"
  api="axk_$(axon_random_base62 43)"
  vault_apply_file "$env" axon.env \
    AXON__DATABASE__USERNAME "$pg_user" \
    AXON__DATABASE__PASSWORD "$pg_password" \
    AXON__CRYPTO__KEYS "$crypto" \
    AXON__AUTH__API_KEY "$api"

  if [ "$env" = development ]; then
    local masterkey zit_pass
    masterkey=$(axon_random_base62 32)
    zit_pass=$(axon_random_base62 43)
    vault_apply_file "$env" zitadel.env \
      ZITADEL_MASTERKEY "$masterkey" \
      ZITADEL_DATABASE_POSTGRES_USER_USERNAME zitadel \
      ZITADEL_DATABASE_POSTGRES_USER_PASSWORD "$zit_pass" \
      ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME "$pg_user" \
      ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD "$pg_password"
  fi

  if [ "$VAULT_INIT_CHANGED" = 0 ]; then
    printf '%s: complete\n' "$env"
  fi
}

vault_init_command() {
  local force=0 env_arg="" have_env=0 arg
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      --force)
        force=1
        ;;
      -*)
        vault_usage_error "unknown option '$arg' for init"
        ;;
      *)
        if [ "$have_env" = 1 ]; then
          vault_usage_error "unexpected argument '$arg'"
        fi
        env_arg=$arg
        have_env=1
        ;;
    esac
  done

  local env_scope parsed
  if [ "$have_env" = 1 ]; then
    if ! parsed=$(axon_parse_env "$env_arg"); then
      exit 2
    fi
    env_scope=$parsed
  else
    env_scope=$AXON_ENVIRONMENTS
  fi

  if [ "$force" != 1 ] && [ -f "$AXON_VAULT_ARCHIVE" ]; then
    local e
    for e in $env_scope; do
      if [ ! -d "$AXON_VAULT_DIR/$e" ]; then
        axon_err "!ref/vault.7z exists but !ref/vault/$e/ does not: run vault unpack first, or pass --force to create new values"
        exit 1
      fi
    done
  fi

  local e
  for e in $env_scope; do
    vault_init_env "$e"
  done
}

vault_unpack_command() {
  local arg
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      --force) ;;
      -*) vault_usage_error "unknown option '$arg' for unpack" ;;
      *) vault_usage_error "unexpected argument '$arg'" ;;
    esac
  done
  axon_err "not implemented yet"
  exit 1
}

vault_pack_command() {
  local arg
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      --new-password|--force) ;;
      -*) vault_usage_error "unknown option '$arg' for pack" ;;
      *) vault_usage_error "unexpected argument '$arg'" ;;
    esac
  done
  axon_err "not implemented yet"
  exit 1
}

vault_check_command() {
  local arg
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      -*) vault_usage_error "unknown option '$arg' for check" ;;
      *) vault_usage_error "unexpected argument '$arg'" ;;
    esac
  done
  axon_err "not implemented yet"
  exit 1
}

vault_main() {
  local command=${1-}
  if [ $# -eq 0 ] || [ -z "$command" ]; then
    vault_show_help
    return 0
  fi
  shift
  case "$command" in
    help|-h|--help)
      vault_show_help
      ;;
    init)
      vault_init_command "$@"
      ;;
    unpack)
      vault_unpack_command "$@"
      ;;
    pack)
      vault_pack_command "$@"
      ;;
    check)
      vault_check_command "$@"
      ;;
    *)
      vault_usage_error "unknown command '$command'"
      ;;
  esac
}

vault_main "$@"
