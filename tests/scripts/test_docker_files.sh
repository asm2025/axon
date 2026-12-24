#!/usr/bin/env bash
# Static checks for the Dockerfiles, compose overlays and environment templates.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

rust_version_matches() {
  local toolchain="$REPO/backend/rust-toolchain.toml"
  local dockerfile="$REPO/docker/server.Dockerfile"
  local channel

  t_file "$toolchain"
  t_file "$dockerfile"
  if [ ! -f "$dockerfile" ]; then
    return
  fi

  channel=$(sed -n 's/^channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$toolchain" | head -1)
  t_true "channel parsed from rust-toolchain.toml" test -n "$channel"

  t_match "^FROM rust:${channel}-slim-trixie([[:space:]]|$)" "$(tr -d '\r' < "$dockerfile")" \
    "server.Dockerfile FROM rust tag matches rust-toolchain.toml"
  t_match "RUSTUP_TOOLCHAIN=${channel}([[:space:]]|$)" "$(tr -d '\r' < "$dockerfile")" \
    "server.Dockerfile RUSTUP_TOOLCHAIN matches rust-toolchain.toml"
}

extract_compose_vars() {
  local file=$1 mode=$2
  case "$mode" in
    required)
      grep -Eo '\$\{[A-Z0-9_]+:\?' "$file" | sed -e 's/^\${//' -e 's/:?$//' | LC_ALL=C sort -u
      ;;
    optional)
      grep -Eo '\$\{[A-Z0-9_]+:-' "$file" | sed -e 's/^\${//' -e 's/:-$//' | LC_ALL=C sort -u
      ;;
    all)
      grep -Eo '\$\{[A-Z0-9_]+' "$file" | sed -e 's/^\${//' | LC_ALL=C sort -u
      ;;
  esac
}

extract_doctor_sh_base_required() {
  local env=$1 file="$REPO/doctor.sh" vars
  vars=$(sed -n '/^doctor_check_deployment()/,/^}/p' "$file" \
    | sed -n 's/^  local required="\([^"]*\)".*/\1/p' | tr ' ' '\n')
  if [ "$env" = production ]; then
    local prod
    prod=$(sed -n '/^doctor_check_deployment()/,/^}/p' "$file" \
      | sed -n 's/^    required="\$required \([^"]*\)".*/\1/p' | tr ' ' '\n')
    vars="${vars}"$'\n'"${prod}"
  fi
  printf '%s\n' "$vars" | sed '/^$/d' | LC_ALL=C sort -u
}

extract_doctor_ps_base_required() {
  local env=$1 file="$REPO/doctor.ps1" block vars
  block=$(sed -n '/^function Test-DoctorDeployment/,/^}/p' "$file")
  vars=$(printf '%s\n' "$block" \
    | awk '/\$required = @\(/{flag=1; next} /\)/{if(flag){flag=0}} flag' \
    | grep -Eo "'[A-Z0-9_]+'" | tr -d "'")
  if [ "$env" = production ]; then
    local prod
    prod=$(printf '%s\n' "$block" \
      | awk '/envName -ceq .production./{flag=1; next} /\}/{if(flag){flag=0}} flag' \
      | grep -F '$required += @(' \
      | grep -Eo "'[A-Z0-9_]+'" | tr -d "'")
    vars="${vars}"$'\n'"${prod}"
  fi
  printf '%s\n' "$vars" | sed '/^$/d' | LC_ALL=C sort -u
}

deployment_variables_agree() {
  local env overlay required sh_req ps_req opt_vars oidc_var all_overlay env_example_keys
  local oidc_vars="AXON__AUTH__OIDC__ISSUER AXON__AUTH__OIDC__AUDIENCES AXON__AUTH__OIDC__WEB_CLIENT_ID AXON__AUTH__OIDC__APP_CLIENT_ID AXON__AUTH__OIDC__CLI_CLIENT_ID"

  for env in qa production; do
    overlay="$REPO/docker/docker-compose.${env}.yml"
    t_file "$overlay"
    [ -f "$overlay" ] || continue

    required=$(extract_compose_vars "$overlay" required | grep -vx 'AXON_ENV' | LC_ALL=C sort -u)
    sh_req=$(extract_doctor_sh_base_required "$env")
    ps_req=$(extract_doctor_ps_base_required "$env")

    t_eq "$required" "$sh_req" "$env: doctor.sh required vars match compose :? vars"
    t_eq "$required" "$ps_req" "$env: doctor.ps1 required vars match compose :? vars"

    opt_vars=$(extract_compose_vars "$overlay" optional)
    for oidc_var in $oidc_vars; do
      t_match "^${oidc_var}\$" "$opt_vars" "$env: $oidc_var is optional in compose"
    done
  done

  all_overlay=$(
    {
      extract_compose_vars "$REPO/docker/docker-compose.qa.yml" all
      extract_compose_vars "$REPO/docker/docker-compose.production.yml" all
    } | grep -vxE 'AXON_ENV|AXON_VERSION|AXON_GIT_SHA' | LC_ALL=C sort -u
  )
  env_example_keys=$(
    sed -n 's/^\([A-Z][A-Z0-9_]*\)=.*/\1/p' "$REPO/docker/.env.example" | LC_ALL=C sort -u
  )
  t_eq "$all_overlay" "$env_example_keys" "docker/.env.example keys match compose vars"
}

t_case rust_version_matches rust_version_matches
t_case deployment_variables_agree deployment_variables_agree
t_done
