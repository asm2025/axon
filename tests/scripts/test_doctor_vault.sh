#!/usr/bin/env bash
# Tests for doctor.{sh,ps1}: vault and deployment matrices.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

half_log() {
  if [ "$HALF" = sh ]; then
    printf '%s' "$SH_LOG"
  else
    printf '%s' "$PS_LOG"
  fi
}

seed_vault_env() {
  local env=$1
  local dir="$SEED/!ref/vault/$env"
  mkdir -p "$dir"
  printf 'POSTGRES_USER=pg-owner-marker\nPOSTGRES_PASSWORD=pg-pass-marker\n' > "$dir/postgres.env"
  printf 'AXON__DATABASE__USERNAME=pg-owner-marker\nAXON__DATABASE__PASSWORD=pg-pass-marker\nAXON__CRYPTO__KEYS=crypto-marker\nAXON__AUTH__API_KEY=api-key-marker\n' > "$dir/axon.env"
  if [ "$env" = development ]; then
    printf 'ZITADEL_MASTERKEY=master-marker\nZITADEL_DATABASE_POSTGRES_USER_USERNAME=zitadel-user-marker\nZITADEL_DATABASE_POSTGRES_USER_PASSWORD=zitadel-user-pass-marker\nZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME=pg-owner-marker\nZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD=pg-pass-marker\n' > "$dir/zitadel.env"
  fi
}

run_vault() {
  local env=$1
  AXON_FAKE_DIR="$T_TMP/no-fake" TWIN_ENV_AXON_DOCTOR_ONLY=vault twin doctor check "$env"
}

assert_no_vault_values() {
  local out err text
  out=$(tr -d '\r' < "$OUT")
  err=$(tr -d '\r' < "$ERR")
  text="$out
$err
$(cat "$(half_log)")"
  local marker
  for marker in pg-owner-marker pg-pass-marker crypto-marker api-key-marker master-marker \
                zitadel-user-marker zitadel-user-pass-marker; do
    t_not_contains "$marker" "$text" "$HALF vault output hides $marker"
  done
}

check_vault_pass() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF vault $VAULT_LABEL exit 0"
  t_match '^PASS vault ' "$out" "$HALF vault $VAULT_LABEL pass row"
  t_eq "" "$(cat "$(half_log)")" "$HALF vault $VAULT_LABEL no tool calls"
  assert_no_vault_values
}

check_vault_fail() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 1 "$RC" "$HALF vault $VAULT_LABEL exit 1"
  t_match '^FAIL vault ' "$out" "$HALF vault $VAULT_LABEL fail row"
  t_match "$VAULT_PATTERN" "$out" "$HALF vault $VAULT_LABEL detail"
  t_eq "" "$(cat "$(half_log)")" "$HALF vault $VAULT_LABEL no tool calls"
  assert_no_vault_values
}

change_vault_value() {
  local file=$1 key=$2 value=$3 tmp="$1.tmp"
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in
      "$key="*)
        printf '%s=%s\n' "$key" "$value"
        ;;
      *)
        printf '%s\n' "$line"
        ;;
    esac
  done < "$file" > "$tmp"
  mv "$tmp" "$file"
}

remove_vault_key() {
  local file=$1 key=$2 tmp="$1.tmp"
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in
      "$key="*) ;;
      *) printf '%s\n' "$line" ;;
    esac
  done < "$file" > "$tmp"
  mv "$tmp" "$file"
}

blank_vault_key() {
  local file=$1 key=$2 tmp="$1.tmp"
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in
      "$key="*) printf '%s=\n' "$key" ;;
      *) printf '%s\n' "$line" ;;
    esac
  done < "$file" > "$tmp"
  mv "$tmp" "$file"
}

vault_matrix() {
  local spec file key mode tmp
  t_sandbox
  seed_vault_env development
  VAULT_LABEL='full development'
  run_vault development
  each_half check_vault_pass

  t_sandbox
  seed_vault_env qa
  VAULT_LABEL='full qa'
  run_vault qa
  each_half check_vault_pass

  t_sandbox
  seed_vault_env production
  VAULT_LABEL='full production'
  run_vault production
  each_half check_vault_pass

  t_sandbox
  seed_vault_env development
  rm -f "$SEED/!ref/vault/development/zitadel.env"
  VAULT_LABEL='missing zitadel file'
  VAULT_PATTERN='zitadel.env.*missing'
  run_vault development
  each_half check_vault_fail

  t_sandbox
  seed_vault_env development
  rm -f "$SEED/!ref/vault/development/postgres.env"
  VAULT_LABEL='missing postgres file'
  VAULT_PATTERN='postgres.env.*missing'
  run_vault development
  each_half check_vault_fail

  t_sandbox
  seed_vault_env development
  rm -f "$SEED/!ref/vault/development/axon.env"
  VAULT_LABEL='missing axon file'
  VAULT_PATTERN='axon.env.*missing'
  run_vault development
  each_half check_vault_fail

  # Blank and omit every contract key in turn.
  for spec in \
    'postgres.env:POSTGRES_USER' 'postgres.env:POSTGRES_PASSWORD' \
    'axon.env:AXON__DATABASE__USERNAME' 'axon.env:AXON__DATABASE__PASSWORD' \
    'axon.env:AXON__CRYPTO__KEYS' 'axon.env:AXON__AUTH__API_KEY' \
    'zitadel.env:ZITADEL_MASTERKEY' \
    'zitadel.env:ZITADEL_DATABASE_POSTGRES_USER_USERNAME' \
    'zitadel.env:ZITADEL_DATABASE_POSTGRES_USER_PASSWORD' \
    'zitadel.env:ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME' \
    'zitadel.env:ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD'; do
    file=${spec%%:*}
    key=${spec#*:}
    for mode in blank omit; do
      t_sandbox
      seed_vault_env development
      if [ "$mode" = blank ]; then
        blank_vault_key "$SEED/!ref/vault/development/$file" "$key"
      else
        remove_vault_key "$SEED/!ref/vault/development/$file" "$key"
      fi
      VAULT_LABEL="$mode $file $key"
      VAULT_PATTERN="$file $key is missing or empty"
      run_vault development
      each_half check_vault_fail
    done
  done

  # Copied pairs break independently and never print values.
  t_sandbox
  seed_vault_env development
  change_vault_value "$SEED/!ref/vault/development/axon.env" AXON__DATABASE__USERNAME 'axon-user-other-marker'
  VAULT_LABEL='axon username mismatch'
  VAULT_PATTERN='axon.env AXON__DATABASE__USERNAME does not match postgres.env POSTGRES_USER'
  run_vault development
  each_half check_vault_fail

  t_sandbox
  seed_vault_env development
  change_vault_value "$SEED/!ref/vault/development/axon.env" AXON__DATABASE__PASSWORD 'axon-pass-other-marker'
  VAULT_LABEL='axon password mismatch'
  VAULT_PATTERN='axon.env AXON__DATABASE__PASSWORD does not match postgres.env POSTGRES_PASSWORD'
  run_vault development
  each_half check_vault_fail

  t_sandbox
  seed_vault_env development
  change_vault_value "$SEED/!ref/vault/development/zitadel.env" ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME 'zitadel-admin-other-marker'
  VAULT_LABEL='zitadel admin username mismatch'
  VAULT_PATTERN='zitadel.env ZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME does not match postgres.env POSTGRES_USER'
  run_vault development
  each_half check_vault_fail

  t_sandbox
  seed_vault_env development
  change_vault_value "$SEED/!ref/vault/development/zitadel.env" ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD 'zitadel-admin-pass-other-marker'
  VAULT_LABEL='zitadel admin password mismatch'
  VAULT_PATTERN='zitadel.env ZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD does not match postgres.env POSTGRES_PASSWORD'
  run_vault development
  each_half check_vault_fail

  t_sandbox
  seed_vault_env development
  change_vault_value "$SEED/!ref/vault/development/axon.env" AXON__DATABASE__PASSWORD '$(touch pwned)'
  VAULT_LABEL='shell-looking value stays inert'
  VAULT_PATTERN='axon.env AXON__DATABASE__PASSWORD does not match'
  run_vault development
  each_half check_vault_shell_inert
}

check_vault_shell_inert() {
  check_vault_fail
  t_no_file "$T_TMP/cwd/pwned"
  t_no_file "$SB/pwned"
  t_not_contains '$(touch pwned)' "$(tr -d '\r' < "$OUT")" "$HALF vault output hides shell-looking value"
}

qa_dotenv() {
  cat <<'EOF'
AXON__SERVER__PUBLIC_URL=https://api.example.com
AXON__SERVER__WEB_URL=https://app.example.com
AXON__SERVER__TRUSTED_PROXIES=172.31.0.1/32
AXON__AUTH__OIDC__ISSUER=https://id.example.com
AXON__AUTH__OIDC__AUDIENCES=axon-api
AXON__AUTH__OIDC__WEB_CLIENT_ID=web-client-marker
AXON_WEB_API_BASE_URL=https://api.example.com
AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL=
AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT=
EOF
}

production_dotenv() {
  qa_dotenv
  cat <<'EOF'
AXON_SERVER_IMAGE=axon-server:1.2.3
AXON_WEB_IMAGE=axon-web:1.2.3
EOF
}

write_dotenv() {
  mkdir -p "$SEED/docker"
  "$1" > "$SEED/docker/.env"
}

run_deployment() {
  local env=$1
  AXON_FAKE_DIR="$T_TMP/no-fake" TWIN_ENV_AXON_DOCTOR_ONLY=deployment twin doctor check "$env"
}

assert_no_dotenv_values() {
  local out err text marker
  out=$(tr -d '\r' < "$OUT")
  err=$(tr -d '\r' < "$ERR")
  text="$out
$err
$(cat "$(half_log)")"
  for marker in https://api.example.com https://app.example.com https://id.example.com \
                web-client-marker axon-server:1.2.3 axon-web:1.2.3; do
    t_not_contains "$marker" "$text" "$HALF deployment output hides $marker"
  done
}

check_deployment_pass() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF deployment $DEPLOY_LABEL exit 0"
  t_match '^PASS deployment ' "$out" "$HALF deployment $DEPLOY_LABEL pass row"
  t_eq "" "$(cat "$(half_log)")" "$HALF deployment $DEPLOY_LABEL no tool calls"
  assert_no_dotenv_values
}

check_deployment_fail() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 1 "$RC" "$HALF deployment $DEPLOY_LABEL exit 1"
  t_match '^FAIL deployment .*fix:' "$out" "$HALF deployment $DEPLOY_LABEL fail with fix"
  t_match "$DEPLOY_PATTERN" "$out" "$HALF deployment $DEPLOY_LABEL detail"
  t_eq "" "$(cat "$(half_log)")" "$HALF deployment $DEPLOY_LABEL no tool calls"
  assert_no_dotenv_values
}

deployment_matrix() {
  t_sandbox
  write_dotenv qa_dotenv
  DEPLOY_LABEL='complete qa'
  run_deployment qa
  each_half check_deployment_pass

  t_sandbox
  write_dotenv production_dotenv
  DEPLOY_LABEL='complete production'
  run_deployment production
  each_half check_deployment_pass

  t_sandbox
  write_dotenv qa_dotenv
  DEPLOY_LABEL='production missing images'
  DEPLOY_PATTERN='AXON_SERVER_IMAGE.*AXON_WEB_IMAGE'
  run_deployment production
  each_half check_deployment_fail
  each_half check_production_image_fix

  t_sandbox
  DEPLOY_LABEL='missing dotenv with process values'
  TWIN_ENV_AXON__SERVER__PUBLIC_URL=https://api.example.com \
    TWIN_ENV_AXON__SERVER__WEB_URL=https://app.example.com \
    TWIN_ENV_AXON__SERVER__TRUSTED_PROXIES=172.31.0.1/32 \
    TWIN_ENV_AXON__AUTH__OIDC__ISSUER=https://id.example.com \
    TWIN_ENV_AXON__AUTH__OIDC__AUDIENCES=axon-api \
    TWIN_ENV_AXON__AUTH__OIDC__CLI_CLIENT_ID=cli-client-marker \
    TWIN_ENV_AXON_WEB_API_BASE_URL=https://api.example.com \
    TWIN_ENV_AXON_SERVER_IMAGE=axon-server:1.2.3 \
    TWIN_ENV_AXON_WEB_IMAGE=axon-web:1.2.3 \
    run_deployment production
  each_half check_deployment_pass

  t_sandbox
  DEPLOY_LABEL='missing dotenv without process values'
  DEPLOY_PATTERN='docker/\.env\.example'
  run_deployment qa
  each_half check_deployment_fail

  t_sandbox
  write_dotenv qa_dotenv
  DEPLOY_LABEL='explicit blank process override'
  DEPLOY_PATTERN='AXON__SERVER__PUBLIC_URL'
  TWIN_ENV_AXON__SERVER__PUBLIC_URL='' run_deployment qa
  each_half check_deployment_fail

  t_sandbox
  write_dotenv qa_dotenv
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__WEB_CLIENT_ID
  DEPLOY_LABEL='no client id'
  DEPLOY_PATTERN='at least one of AXON__AUTH__OIDC__WEB_CLIENT_ID'
  run_deployment qa
  each_half check_deployment_fail

  t_sandbox
  write_dotenv qa_dotenv
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__WEB_CLIENT_ID
  printf 'AXON__AUTH__OIDC__CLI_CLIENT_ID=cli-client-marker\n' >> "$SEED/docker/.env"
  DEPLOY_LABEL='one client id'
  run_deployment qa
  each_half check_deployment_pass

  t_sandbox
  write_dotenv qa_dotenv
  change_vault_value "$SEED/docker/.env" AXON__AUTH__BOOTSTRAP__ADMIN_EMAIL 'admin@example.com'
  change_vault_value "$SEED/docker/.env" AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT 'subject-1'
  DEPLOY_LABEL='both bootstrap rules'
  DEPLOY_PATTERN='ADMIN_EMAIL.*ADMIN_SUBJECT.*keep only one'
  run_deployment qa
  each_half check_deployment_fail

  t_sandbox
  write_dotenv qa_dotenv
  change_vault_value "$SEED/docker/.env" AXON__AUTH__BOOTSTRAP__ADMIN_SUBJECT 'subject-1'
  DEPLOY_LABEL='subject-only bootstrap'
  run_deployment qa
  each_half check_deployment_pass

  t_sandbox
  write_dotenv qa_dotenv
  change_vault_value "$SEED/docker/.env" AXON__SERVER__PUBLIC_URL '$(touch pwned)'
  DEPLOY_LABEL='shell-looking deployment value'
  run_deployment qa
  each_half check_deployment_pass
  t_no_file "$T_TMP/cwd/pwned"
  t_no_file "$SB/pwned"
  t_not_contains '$(touch pwned)' "$(tr -d '\r' < "$OUT")" "$HALF deployment hides shell-looking value"

  # api_key mode needs no OIDC settings in qa or production.
  t_sandbox
  write_dotenv qa_dotenv
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__ISSUER
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__AUDIENCES
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__WEB_CLIENT_ID
  printf 'AXON__AUTH__MODE=api_key\n' >> "$SEED/docker/.env"
  DEPLOY_LABEL='api_key qa without oidc'
  run_deployment qa
  each_half check_deployment_pass

  t_sandbox
  write_dotenv production_dotenv
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__ISSUER
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__AUDIENCES
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__WEB_CLIENT_ID
  printf 'AXON__AUTH__MODE=api_key\n' >> "$SEED/docker/.env"
  DEPLOY_LABEL='api_key production without oidc'
  run_deployment production
  each_half check_deployment_pass

  # Mode blank and explicit oidc still require OIDC settings.
  t_sandbox
  write_dotenv qa_dotenv
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__ISSUER
  printf 'AXON__AUTH__MODE=\n' >> "$SEED/docker/.env"
  DEPLOY_LABEL='blank mode requires issuer'
  DEPLOY_PATTERN='AXON__AUTH__OIDC__ISSUER'
  run_deployment qa
  each_half check_deployment_fail

  t_sandbox
  write_dotenv qa_dotenv
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__AUDIENCES
  printf 'AXON__AUTH__MODE=oidc\n' >> "$SEED/docker/.env"
  DEPLOY_LABEL='oidc mode requires audiences'
  DEPLOY_PATTERN='AXON__AUTH__OIDC__AUDIENCES'
  run_deployment qa
  each_half check_deployment_fail

  # api_key mode still requires URLs, trusted proxy and (in production) images.
  t_sandbox
  write_dotenv qa_dotenv
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__ISSUER
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__AUDIENCES
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__WEB_CLIENT_ID
  remove_vault_key "$SEED/docker/.env" AXON__SERVER__PUBLIC_URL
  remove_vault_key "$SEED/docker/.env" AXON__SERVER__TRUSTED_PROXIES
  printf 'AXON__AUTH__MODE=api_key\n' >> "$SEED/docker/.env"
  DEPLOY_LABEL='api_key qa missing urls and proxy'
  DEPLOY_PATTERN='AXON__SERVER__PUBLIC_URL.*AXON__SERVER__TRUSTED_PROXIES'
  run_deployment qa
  each_half check_deployment_fail

  t_sandbox
  write_dotenv qa_dotenv
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__ISSUER
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__AUDIENCES
  remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__WEB_CLIENT_ID
  printf 'AXON__AUTH__MODE=api_key\n' >> "$SEED/docker/.env"
  DEPLOY_LABEL='api_key production missing images'
  DEPLOY_PATTERN='AXON_SERVER_IMAGE.*AXON_WEB_IMAGE'
  run_deployment production
  each_half check_deployment_fail

  # Invalid mode names the variable and accepted values without echoing the bad value.
  t_sandbox
  write_dotenv qa_dotenv
  printf 'AXON__AUTH__MODE=bogus-mode-sentinel\n' >> "$SEED/docker/.env"
  DEPLOY_LABEL='invalid auth mode'
  DEPLOY_PATTERN='AXON__AUTH__MODE.*oidc.*api_key'
  run_deployment qa
  each_half check_deployment_fail
  each_half check_no_mode_sentinel
}

# doctor must read docker/.env as Compose does, or it judges another deployment.
deployment_reads_dotenv_like_compose() {
  local form
  for form in 'AXON__AUTH__MODE=api_key # local key' 'AXON__AUTH__MODE=api_key  ' \
              'AXON__AUTH__MODE="api_key" # local key' '  AXON__AUTH__MODE = api_key'; do
    t_sandbox
    write_dotenv qa_dotenv
    remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__ISSUER
    remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__AUDIENCES
    remove_vault_key "$SEED/docker/.env" AXON__AUTH__OIDC__WEB_CLIENT_ID
    # The appended line wins over this one.
    printf 'AXON__AUTH__MODE=oidc\n%s\n' "$form" >> "$SEED/docker/.env"
    DEPLOY_LABEL="form [$form]"
    run_deployment qa
    each_half check_deployment_pass
  done

  t_sandbox
  write_dotenv qa_dotenv
  printf 'AXON__SERVER__PUBLIC_URL=\n' >> "$SEED/docker/.env"
  DEPLOY_LABEL='last duplicate is blank'
  DEPLOY_PATTERN='AXON__SERVER__PUBLIC_URL'
  run_deployment qa
  each_half check_deployment_fail
}

check_no_mode_sentinel() {
  t_not_contains 'bogus-mode-sentinel' "$(tr -d '\r' < "$OUT")" "$HALF deployment hides invalid auth mode"
}

check_production_image_fix() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match 'AXON_SERVER_IMAGE' "$out" "$HALF production image missing key named"
  t_match 'docker\.env\.example|set them' "$out" "$HALF production image fix names template or setting"
}

t_case vault_matrix vault_matrix
t_case deployment_matrix deployment_matrix
t_case deployment_reads_dotenv_like_compose deployment_reads_dotenv_like_compose
t_done
