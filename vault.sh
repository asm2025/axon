#!/usr/bin/env bash
set -euo pipefail
umask 077

VAULT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
. "$VAULT_DIR/scripts/lib/common.sh"

VAULT_7Z=""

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

vault_is_unix() {
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) return 1 ;;
    *) return 0 ;;
  esac
}

VAULT_INIT_CHANGED=0

vault_cleanup_scratch() {
  rm -rf "$AXON_TMP_DIR/vault-work"
}

vault_prepare_scratch() {
  local work="$AXON_TMP_DIR/vault-work"
  rm -rf "$work"
  mkdir -p "$AXON_TMP_DIR"
  mkdir -p "$work/archive"
  if vault_is_unix; then
    chmod 700 "$work"
  fi
  trap vault_cleanup_scratch EXIT
  trap 'vault_cleanup_scratch; exit 130' INT
  trap 'vault_cleanup_scratch; exit 143' TERM
  trap 'vault_cleanup_scratch; exit 129' HUP
}

vault_7z() {
  local password=$1
  shift
  local rc
  set +e
  printf '%s\n' "$password" | "$VAULT_7Z" "$@" >/dev/null 2>&1
  rc=${PIPESTATUS[1]}
  set -e
  return "$rc"
}

vault_extract_current() {
  local password=$1
  if ! ( cd "$AXON_ROOT" && vault_7z "$password" x -y '-o!tmp/vault-work/archive' '!ref/vault.7z' ); then
    axon_err "wrong password or damaged archive: !ref/vault.7z"
    exit 1
  fi
}

vault_env_files() {
  local root=$1
  local env
  for env in $AXON_ENVIRONMENTS; do
    if [ -d "$root/$env" ]; then
      ( cd "$root" && find "$env" -type f )
    fi
  done
}

vault_collect_hashes() {
  local root=$1
  local rel hash tab
  tab=$(printf '\t')
  vault_env_files "$root" | while IFS= read -r rel; do
    hash=$(axon_sha256 "$root/$rel")
    printf '%s\t%s\n' "$rel" "$hash"
  done | LC_ALL=C sort -t "$tab" -k1,1
}

vault_compare() {
  local archive_root=$1
  local disk_root=$2
  local work="$AXON_TMP_DIR/vault-work"
  local tab
  tab=$(printf '\t')
  vault_collect_hashes "$archive_root" > "$work/archive.hashes"
  vault_collect_hashes "$disk_root" > "$work/disk.hashes"
  awk -F "$tab" '
    FILENAME == ARGV[1] { arch[$1] = $2; next }
    {
      if ($1 in arch) {
        if (arch[$1] != $2) {
          printf "%s\t%s\n", $1, "differs: " $1
        }
        delete arch[$1]
      } else {
        printf "%s\t%s\n", $1, "only on disk: " $1
      }
    }
    END {
      for (p in arch) {
        printf "%s\t%s\n", p, "only in archive: " p
      }
    }
  ' "$work/archive.hashes" "$work/disk.hashes" | LC_ALL=C sort -t "$tab" -k1,1 | cut -f 2-
}

vault_count_files() {
  local root=$1
  local count
  count=$(vault_env_files "$root" | wc -l | tr -d '[:space:]')
  printf '%s' "$count"
}

vault_pack_archive() {
  local password=$1
  local env_dirs env
  env_dirs=()
  for env in $AXON_ENVIRONMENTS; do
    if [ -d "$AXON_VAULT_DIR/$env" ]; then
      env_dirs[${#env_dirs[@]}]=$env
    fi
  done
  if ! ( cd "$AXON_VAULT_DIR" && vault_7z "$password" a -t7z -mhe=on -p '../../!tmp/vault-work/vault.7z' ${env_dirs[@]+"${env_dirs[@]}"} ); then
    axon_err "7-Zip failed to pack the vault"
    exit 1
  fi
  if ! ( cd "$AXON_ROOT" && vault_7z "$password" t '!tmp/vault-work/vault.7z' ); then
    axon_err "the new archive could not be verified"
    exit 1
  fi
}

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
  local force=0 arg
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      --force) force=1 ;;
      -*) vault_usage_error "unknown option '$arg' for unpack" ;;
      *) vault_usage_error "unexpected argument '$arg'" ;;
    esac
  done

  vault_prepare_scratch
  if [ ! -f "$AXON_VAULT_ARCHIVE" ]; then
    axon_err "no archive at !ref/vault.7z"
    exit 1
  fi
  VAULT_7Z=$(axon_find_7z)
  local password
  if ! password=$(axon_read_password "Vault password: "); then
    exit 1
  fi
  vault_extract_current "$password"

  local archive_root="$AXON_TMP_DIR/vault-work/archive"
  local lines
  lines=$(vault_compare "$archive_root" "$AXON_VAULT_DIR")
  if [ -n "$lines" ]; then
    printf '%s\n' "$lines"
  fi
  if [ "$force" != 1 ]; then
    case "$lines" in
      *"differs:"*|*"only on disk:"*)
        axon_err "refusing to overwrite; pack these changes first or pass --force"
        exit 1
        ;;
    esac
  fi

  local count
  count=$(vault_count_files "$archive_root")
  mkdir -p "$AXON_VAULT_DIR"
  local env src dest
  for env in $AXON_ENVIRONMENTS; do
    src="$archive_root/$env"
    dest="$AXON_VAULT_DIR/$env"
    if [ -d "$dest" ]; then
      rm -rf "$dest"
    fi
    if [ -d "$src" ]; then
      mv "$src" "$dest"
      if vault_is_unix; then
        chmod 700 "$dest"
        find "$dest" -type f -exec chmod 600 {} \;
      fi
    fi
  done
  printf 'unpacked %s files into !ref/vault/\n' "$count"
}

vault_pack_command() {
  local force=0 new_password=0 arg
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      --force) force=1 ;;
      --new-password) new_password=1 ;;
      -*) vault_usage_error "unknown option '$arg' for pack" ;;
      *) vault_usage_error "unexpected argument '$arg'" ;;
    esac
  done

  vault_prepare_scratch
  local any_env=0 env
  for env in $AXON_ENVIRONMENTS; do
    if [ -d "$AXON_VAULT_DIR/$env" ]; then
      any_env=1
    fi
  done
  if [ "$any_env" = 0 ]; then
    axon_err "nothing to pack: run vault init"
    exit 1
  fi
  VAULT_7Z=$(axon_find_7z)

  local password current_password repeat
  if [ -f "$AXON_VAULT_ARCHIVE" ]; then
    if [ "$new_password" = 1 ]; then
      if ! current_password=$(axon_read_password "Current vault password: "); then
        exit 1
      fi
    else
      if ! current_password=$(axon_read_password "Vault password: "); then
        exit 1
      fi
    fi
    vault_extract_current "$current_password"
    local archive_root="$AXON_TMP_DIR/vault-work/archive"
    local lines
    lines=$(vault_compare "$archive_root" "$AXON_VAULT_DIR")
    if [ -n "$lines" ]; then
      printf '%s\n' "$lines"
    fi
    if [ "$force" != 1 ]; then
      case "$lines" in
        *"only in archive:"*)
          axon_err "refusing to drop files that are only in the archive; run vault unpack first or pass --force"
          exit 1
          ;;
      esac
    fi
    if [ "$new_password" = 1 ]; then
      if ! password=$(axon_read_password "New vault password: "); then
        exit 1
      fi
      if ! repeat=$(axon_read_password "Repeat the new password: "); then
        exit 1
      fi
      if [ "$password" != "$repeat" ]; then
        axon_err "the passwords differ"
        exit 1
      fi
    else
      password=$current_password
    fi
  else
    if ! password=$(axon_read_password "New vault password: "); then
      exit 1
    fi
    if ! repeat=$(axon_read_password "Repeat the new password: "); then
      exit 1
    fi
    if [ "$password" != "$repeat" ]; then
      axon_err "the passwords differ"
      exit 1
    fi
  fi

  vault_pack_archive "$password"
  local count
  count=$(vault_count_files "$AXON_VAULT_DIR")
  mv -f "$AXON_TMP_DIR/vault-work/vault.7z" "$AXON_VAULT_ARCHIVE"
  if vault_is_unix; then
    chmod 600 "$AXON_VAULT_ARCHIVE"
  fi
  printf 'packed %s files into !ref/vault.7z\n' "$count"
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

  vault_prepare_scratch
  if [ ! -f "$AXON_VAULT_ARCHIVE" ]; then
    axon_err "no archive at !ref/vault.7z"
    exit 1
  fi
  VAULT_7Z=$(axon_find_7z)
  local password
  if ! password=$(axon_read_password "Vault password: "); then
    exit 1
  fi
  vault_extract_current "$password"

  local archive_root="$AXON_TMP_DIR/vault-work/archive"
  local lines
  lines=$(vault_compare "$archive_root" "$AXON_VAULT_DIR")
  if [ -z "$lines" ]; then
    printf 'the vault matches !ref/vault.7z\n'
    exit 0
  fi
  printf '%s\n' "$lines"
  exit 3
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
