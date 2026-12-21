#!/usr/bin/env bash
# Tests for vault help, usage errors and init. No 7-Zip needed.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

vault_value() {
  local sb=$1 env=$2 file=$3 key=$4
  ( . "$sb/scripts/lib/common.sh"; axon_vault_get "$sb/!ref/vault/$env/$file" "$key" )
}

file_keys() {
  local path=$1 line
  while IFS= read -r line || [ -n "$line" ]; do
    printf '%s\n' "${line%%=*}"
  done < "$path"
}

file_mode() {
  stat -c '%a' "$1" 2>/dev/null || stat -f '%Lp' "$1"
}

is_windows_host() {
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) return 0 ;;
    *) return 1 ;;
  esac
}

help_everywhere() {
  local a ps_norm sh_norm
  t_sandbox
  for a in help -h --help ''; do
    if [ -n "$a" ]; then
      twin vault "$a"
    else
      twin vault
    fi
    each_half check_help_sections
    if [ "$HAVE_PWSH" = 1 ]; then
      ps_norm=$(sed -e 's#\./vault\.ps1#./vault.sh#g' \
                    -e 's#-NewPassword#--new-password#g' \
                    -e 's#-Force#--force#g' "$PS_OUT" | tr -s ' ' | tr -d '\r')
      sh_norm=$(tr -s ' ' < "$SH_OUT" | tr -d '\r')
      t_eq "$sh_norm" "$ps_norm" "PowerShell help matches bash (${a:-no command})"
    fi
  done
}

check_help_sections() {
  local out num prev sec
  out=$(cat "$OUT")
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
  local label=$1 pattern=$2
  shift 2
  twin vault "$@"
  each_half check_usage_error
}

check_usage_error() {
  local expected_script="./vault.sh"
  if [ "$HALF" = ps ]; then
    expected_script="./vault.ps1"
  fi
  t_eq 2 "$RC" "$HALF $label: exit"
  t_match "Run '$expected_script help' for usage\." "$(cat "$ERR")" "$HALF $label: usage hint"
  t_match "$pattern" "$(cat "$ERR")" "$HALF $label: message"
}

usage_errors() {
  t_sandbox
  usage_error_request "bogus" "unknown command 'bogus'" bogus
  usage_error_request "--force alone" "unknown command" --force
  usage_error_request "--new-password alone" "unknown command" --new-password
  usage_error_request "init staging" "unknown environment" init staging
  usage_error_request "init qa extra" "unexpected argument 'extra'" init qa extra
  usage_error_request "unpack --new-password" "unknown option .*for unpack" unpack --new-password
  usage_error_request "check --force" "unknown option .*for check" check --force
  usage_error_request "check extra" "unexpected argument 'extra'" check extra
}

init_all_shapes() {
  t_sandbox
  twin vault init
  each_half check_init_all_shapes
}

check_init_all_shapes() {
  local env file path content expected_keys
  local pg_user pg_pass ax_user ax_pass crypto api b64 decoded_len
  local zit_master zit_user_user zit_user_pass zit_admin_user zit_admin_pass
  local dev_pass qa_pass prod_pass
  local all_values out_text err_text value
  t_eq 0 "$RC" "$HALF init exit"
  for env in development qa production; do
    t_file "$SB/!ref/vault/$env/postgres.env"
    t_file "$SB/!ref/vault/$env/axon.env"
  done
  t_file "$SB/!ref/vault/development/zitadel.env"
  t_no_file "$SB/!ref/vault/qa/zitadel.env"
  t_no_file "$SB/!ref/vault/production/zitadel.env"

  all_values=""
  for env in development qa production; do
    pg_user=$(vault_value "$SB" "$env" postgres.env POSTGRES_USER)
    pg_pass=$(vault_value "$SB" "$env" postgres.env POSTGRES_PASSWORD)
    ax_user=$(vault_value "$SB" "$env" axon.env AXON__DATABASE__USERNAME)
    ax_pass=$(vault_value "$SB" "$env" axon.env AXON__DATABASE__PASSWORD)
    crypto=$(vault_value "$SB" "$env" axon.env AXON__CRYPTO__KEYS)
    api=$(vault_value "$SB" "$env" axon.env AXON__AUTH__API_KEY)

    t_eq "postgres" "$pg_user" "$HALF $env POSTGRES_USER"
    t_match '^[0-9A-Za-z]{43}$' "$pg_pass" "$HALF $env POSTGRES_PASSWORD shape"
    t_eq "$pg_user" "$ax_user" "$HALF $env AXON__DATABASE__USERNAME copies POSTGRES_USER"
    t_eq "$pg_pass" "$ax_pass" "$HALF $env AXON__DATABASE__PASSWORD copies POSTGRES_PASSWORD"
    t_match '^v1:[A-Za-z0-9+/]{43}=$' "$crypto" "$HALF $env AXON__CRYPTO__KEYS shape"
    b64=${crypto#v1:}
    decoded_len=$(printf '%s' "$b64" | base64 -d 2>/dev/null | wc -c | tr -d '[:space:]')
    t_eq 32 "$decoded_len" "$HALF $env AXON__CRYPTO__KEYS decodes to 32 bytes"
    t_match '^axk_[0-9A-Za-z]{43}$' "$api" "$HALF $env AXON__AUTH__API_KEY shape"

    all_values="${all_values}${pg_pass}"$'\n'"${crypto}"$'\n'"${api}"$'\n'

    case "$env" in
      development) dev_pass=$pg_pass ;;
      qa) qa_pass=$pg_pass ;;
      production) prod_pass=$pg_pass ;;
    esac

    if [ "$env" = development ]; then
      zit_master=$(vault_value "$SB" "$env" zitadel.env ZITADEL_MASTERKEY)
      zit_user_user=$(vault_value "$SB" "$env" zitadel.env ZITADEL_DATABASE_POSTGRES_USER_USERNAME)
      zit_user_pass=$(vault_value "$SB" "$env" zitadel.env ZITADEL_DATABASE_POSTGRES_USER_PASSWORD)
      zit_admin_user=$(vault_value "$SB" "$env" zitadel.env ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME)
      zit_admin_pass=$(vault_value "$SB" "$env" zitadel.env ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD)
      t_match '^[0-9A-Za-z]{32}$' "$zit_master" "$HALF dev ZITADEL_MASTERKEY shape"
      t_eq "zitadel" "$zit_user_user" "$HALF dev ZITADEL user username"
      t_match '^[0-9A-Za-z]{43}$' "$zit_user_pass" "$HALF dev ZITADEL user password shape"
      t_true "$HALF dev ZITADEL user password differs from Postgres" test "$zit_user_pass" != "$pg_pass"
      t_eq "$pg_user" "$zit_admin_user" "$HALF dev ZITADEL admin username copies POSTGRES_USER"
      t_eq "$pg_pass" "$zit_admin_pass" "$HALF dev ZITADEL admin password copies POSTGRES_PASSWORD"
      all_values="${all_values}${zit_master}"$'\n'"${zit_user_pass}"$'\n'
    fi
  done

  t_true "$HALF development and qa passwords differ" test "$dev_pass" != "$qa_pass"
  t_true "$HALF qa and production passwords differ" test "$qa_pass" != "$prod_pass"
  t_true "$HALF development and production passwords differ" test "$dev_pass" != "$prod_pass"

  for env in development qa production; do
    for file in postgres.env axon.env; do
      path="$SB/!ref/vault/$env/$file"
      check_vault_file_format "$path"
    done
  done
  check_vault_file_format "$SB/!ref/vault/development/zitadel.env"

  expected_keys=$(printf 'POSTGRES_USER\nPOSTGRES_PASSWORD')
  t_eq "$expected_keys" "$(file_keys "$SB/!ref/vault/development/postgres.env")" "$HALF postgres keys order"
  expected_keys=$(printf 'AXON__DATABASE__USERNAME\nAXON__DATABASE__PASSWORD\nAXON__CRYPTO__KEYS\nAXON__AUTH__API_KEY')
  t_eq "$expected_keys" "$(file_keys "$SB/!ref/vault/development/axon.env")" "$HALF axon keys order"
  expected_keys=$(printf 'ZITADEL_MASTERKEY\nZITADEL_DATABASE_POSTGRES_USER_USERNAME\nZITADEL_DATABASE_POSTGRES_USER_PASSWORD\nZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME\nZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD')
  t_eq "$expected_keys" "$(file_keys "$SB/!ref/vault/development/zitadel.env")" "$HALF zitadel keys order"

  out_text=$(cat "$OUT")
  err_text=$(cat "$ERR")
  while IFS= read -r value; do
    [ -n "$value" ] || continue
    t_not_contains "$value" "$out_text" "$HALF stdout leaks a generated value"
    t_not_contains "$value" "$err_text" "$HALF stderr leaks a generated value"
  done <<EOF_VALUES
$all_values
EOF_VALUES
}

check_vault_file_format() {
  local path=$1 content
  content=$(cat "$path")
  t_eq "" "$(printf '%s' "$content" | tr -cd '\r')" "$HALF $path has no CR"
  t_true "$HALF $path has no BOM" test "$(head -c 3 "$path" | od -An -tx1 | tr -d ' \n')" != "efbbbf"
  t_eq "" "$(tail -c 1 "$path")" "$HALF $path ends in newline"
}

init_is_idempotent() {
  local expected_complete=$'development: complete\nqa: complete\nproduction: complete'
  t_sandbox
  twin vault init
  each_half snapshot_vault
  twin_continue vault init
  each_half check_idempotent
}

snapshot_vault() {
  local env file
  mkdir -p "$T_TMP/snap-$HALF"
  for env in development qa production; do
    for file in postgres.env axon.env; do
      cp "$SB/!ref/vault/$env/$file" "$T_TMP/snap-$HALF/$env-$file"
    done
  done
  cp "$SB/!ref/vault/development/zitadel.env" "$T_TMP/snap-$HALF/development-zitadel.env"
  t_eq 0 "$RC" "$HALF first init exit"
}

check_idempotent() {
  local env file
  t_eq 0 "$RC" "$HALF second init exit"
  t_eq "$expected_complete" "$(cat "$OUT")" "$HALF second init output"
  for env in development qa production; do
    for file in postgres.env axon.env; do
      t_true "$HALF $env/$file byte-identical" \
        cmp -s "$T_TMP/snap-$HALF/$env-$file" "$SB/!ref/vault/$env/$file"
    done
  done
  t_true "$HALF development/zitadel.env byte-identical" \
    cmp -s "$T_TMP/snap-$HALF/development-zitadel.env" "$SB/!ref/vault/development/zitadel.env"
}

init_fills_gaps() {
  t_sandbox
  mkdir -p "$SEED/!ref/vault/development"
  printf '%s' $'POSTGRES_USER=custom\nPOSTGRES_PASSWORD=keep-me\n' \
    > "$SEED/!ref/vault/development/postgres.env"
  printf '%s' $'AXON__DATABASE__PASSWORD=other\nAXON__AUTH__API_KEY=\n' \
    > "$SEED/!ref/vault/development/axon.env"
  printf '%s' $'POSTGRES_USER=custom\nPOSTGRES_PASSWORD=keep-me\n' \
    > "$T_TMP/expected-fill-postgres.env"
  twin vault init development
  each_half check_init_fills_gaps
}

check_init_fills_gaps() {
  local axon_path line2 out zit_pass
  axon_path="$SB/!ref/vault/development/axon.env"
  t_eq 0 "$RC" "$HALF fill gaps exit"
  t_true "$HALF postgres.env unchanged" \
    cmp -s "$T_TMP/expected-fill-postgres.env" "$SB/!ref/vault/development/postgres.env"
  t_eq "custom" "$(vault_value "$SB" development axon.env AXON__DATABASE__USERNAME)" "$HALF copied username"
  t_eq "other" "$(vault_value "$SB" development axon.env AXON__DATABASE__PASSWORD)" "$HALF kept password"
  t_match '^axk_[0-9A-Za-z]{43}$' "$(vault_value "$SB" development axon.env AXON__AUTH__API_KEY)" "$HALF filled API key"
  t_match '^v1:[A-Za-z0-9+/]{43}=$' "$(vault_value "$SB" development axon.env AXON__CRYPTO__KEYS)" "$HALF added crypto key"
  t_eq 4 "$(wc -l < "$axon_path" | tr -d '[:space:]')" "$HALF axon.env line count"
  line2=$(sed -n '2p' "$axon_path")
  t_match '^AXON__AUTH__API_KEY=axk_[0-9A-Za-z]{43}$' "$line2" "$HALF filled API key in place on line 2"
  t_eq "custom" "$(vault_value "$SB" development zitadel.env ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME)" "$HALF Zitadel admin username"
  t_eq "keep-me" "$(vault_value "$SB" development zitadel.env ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD)" "$HALF Zitadel admin password"
  zit_pass=$(vault_value "$SB" development zitadel.env ZITADEL_DATABASE_POSTGRES_USER_PASSWORD)
  t_match '^[0-9A-Za-z]{43}$' "$zit_pass" "$HALF Zitadel user password shape"
  t_true "$HALF Zitadel user password differs" test "$zit_pass" != "keep-me"
  out=$(cat "$OUT")
  t_match 'updated development/axon\.env' "$out" "$HALF updated axon.env message"
  t_match 'AXON__AUTH__API_KEY' "$out" "$HALF API key named in output"
  t_match 'AXON__DATABASE__USERNAME' "$out" "$HALF username key named in output"
  t_match 'AXON__CRYPTO__KEYS' "$out" "$HALF crypto key named in output"
  t_match 'created development/zitadel\.env' "$out" "$HALF created zitadel.env message"
}

init_repairs_crlf_and_missing_newline() {
  t_sandbox
  mkdir -p "$SEED/!ref/vault/qa"
  printf '%s' $'POSTGRES_USER=postgres\r\nPOSTGRES_PASSWORD=abc\r\n' \
    > "$SEED/!ref/vault/qa/postgres.env"
  printf '%s' $'AXON__DATABASE__USERNAME=postgres\r\nAXON__DATABASE__PASSWORD=abc' \
    > "$SEED/!ref/vault/qa/axon.env"
  printf '%s' $'POSTGRES_USER=postgres\r\nPOSTGRES_PASSWORD=abc\r\n' \
    > "$T_TMP/expected-crlf-postgres.env"
  twin vault init qa
  each_half check_init_repairs
}

check_init_repairs() {
  local axon
  axon="$SB/!ref/vault/qa/axon.env"
  t_eq 0 "$RC" "$HALF repair exit"
  t_true "$HALF qa/postgres.env unchanged" \
    cmp -s "$T_TMP/expected-crlf-postgres.env" "$SB/!ref/vault/qa/postgres.env"
  t_true "$HALF repaired axon.env has no CR" test "$(grep -c "$(printf '\r')" "$axon")" = 0
  t_eq "" "$(tail -c 1 "$axon")" "$HALF repaired axon.env ends in newline"
  t_eq 4 "$(wc -l < "$axon" | tr -d '[:space:]')" "$HALF repaired axon.env line count"
  t_eq "postgres" "$(vault_value "$SB" qa axon.env AXON__DATABASE__USERNAME)" "$HALF repaired username"
  t_eq "abc" "$(vault_value "$SB" qa axon.env AXON__DATABASE__PASSWORD)" "$HALF repaired password"
  t_match '^AXON__CRYPTO__KEYS=v1:[A-Za-z0-9+/]{43}=$' "$(sed -n '3p' "$axon")" "$HALF crypto key on line 3"
  t_match '^AXON__AUTH__API_KEY=axk_[0-9A-Za-z]{43}$' "$(sed -n '4p' "$axon")" "$HALF API key on line 4"
}

init_strips_bom() {
  t_sandbox
  mkdir -p "$SEED/!ref/vault/development"
  printf '\357\273\277POSTGRES_USER=custom\n' > "$SEED/!ref/vault/development/postgres.env"
  twin vault init development
  each_half check_init_strips_bom
}

check_init_strips_bom() {
  local pg
  pg="$SB/!ref/vault/development/postgres.env"
  t_eq 0 "$RC" "$HALF BOM exit"
  t_true "$HALF postgres.env has no BOM" test "$(head -c 3 "$pg" | od -An -tx1 | tr -d ' \n')" != "efbbbf"
  t_eq 1 "$(grep -c '^POSTGRES_USER=' "$pg")" "$HALF one POSTGRES_USER line"
  t_eq "POSTGRES_USER=custom" "$(sed -n '1p' "$pg")" "$HALF custom username on line 1"
  t_match '^POSTGRES_PASSWORD=[0-9A-Za-z]{43}$' "$(sed -n '2p' "$pg")" "$HALF password on line 2"
  t_eq 2 "$(wc -l < "$pg" | tr -d '[:space:]')" "$HALF postgres.env line count"
}

init_one_env() {
  t_sandbox
  twin vault init qa
  each_half check_init_one_env
}

check_init_one_env() {
  t_eq 0 "$RC" "$HALF init qa exit"
  t_file "$SB/!ref/vault/qa/postgres.env"
  t_file "$SB/!ref/vault/qa/axon.env"
  t_no_file "$SB/!ref/vault/qa/zitadel.env"
  t_no_file "$SB/!ref/vault/development"
  t_no_file "$SB/!ref/vault/production"
}

init_refuses_before_unpack() {
  t_sandbox
  mkdir -p "$SEED/!ref"
  : > "$SEED/!ref/vault.7z"
  refused_label="init"
  refused_env="development"
  twin vault init
  each_half check_init_refusal
  refused_label="init qa"
  refused_env="qa"
  twin_continue vault init qa
  each_half check_init_refusal
}

check_init_refusal() {
  t_eq 1 "$RC" "$HALF $refused_label exit"
  t_match "run vault unpack first" "$(cat "$ERR")" "$HALF $refused_label error"
  t_match "vault/$refused_env/" "$(cat "$ERR")" "$HALF $refused_label names environment"
  t_no_file "$SB/!ref/vault"
}

init_force_without_unpack() {
  t_sandbox
  mkdir -p "$SEED/!ref"
  : > "$SEED/!ref/vault.7z"
  twin vault init qa --force
  each_half check_init_force_qa

  t_sandbox
  mkdir -p "$SEED/!ref/vault/development"
  : > "$SEED/!ref/vault.7z"
  printf '%s' $'POSTGRES_USER=postgres\nPOSTGRES_PASSWORD=keep\n' \
    > "$SEED/!ref/vault/development/postgres.env"
  twin vault init development
  each_half check_init_existing_folder
}

check_init_force_qa() {
  t_eq 0 "$RC" "$HALF init qa --force exit"
  t_file "$SB/!ref/vault/qa/postgres.env"
  t_file "$SB/!ref/vault/qa/axon.env"
  t_no_file "$SB/!ref/vault/development"
}

check_init_existing_folder() {
  t_eq 0 "$RC" "$HALF init development exit"
  t_file "$SB/!ref/vault/development/axon.env"
  t_file "$SB/!ref/vault/development/zitadel.env"
  t_eq "keep" "$(vault_value "$SB" development postgres.env POSTGRES_PASSWORD)" "$HALF kept password"
}

init_permissions() {
  if is_windows_host; then
    return
  fi
  t_sandbox
  twin vault init
  each_half check_init_permissions
}

check_init_permissions() {
  local env file
  t_eq 0 "$RC" "$HALF permissions exit"
  t_eq 700 "$(file_mode "$SB/!ref")" "$HALF !ref folder mode"
  t_eq 700 "$(file_mode "$SB/!ref/vault")" "$HALF !ref/vault folder mode"
  for env in development qa production; do
    t_eq 700 "$(file_mode "$SB/!ref/vault/$env")" "$HALF $env folder mode"
    for file in postgres.env axon.env; do
      t_eq 600 "$(file_mode "$SB/!ref/vault/$env/$file")" "$HALF $env/$file mode"
    done
  done
  t_eq 600 "$(file_mode "$SB/!ref/vault/development/zitadel.env")" "$HALF development/zitadel.env mode"
}

t_case help_everywhere help_everywhere
t_case usage_errors usage_errors
t_case init_all_shapes init_all_shapes
t_case init_is_idempotent init_is_idempotent
t_case init_fills_gaps init_fills_gaps
t_case init_repairs_crlf_and_missing_newline init_repairs_crlf_and_missing_newline
t_case init_strips_bom init_strips_bom
t_case init_one_env init_one_env
t_case init_refuses_before_unpack init_refuses_before_unpack
t_case init_force_without_unpack init_force_without_unpack
t_case init_permissions init_permissions
t_done
