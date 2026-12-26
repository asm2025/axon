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

node_and_pnpm_versions_match() {
  local nvmrc="$REPO/web/.nvmrc"
  local package_json="$REPO/web/package.json"
  local dockerfile="$REPO/docker/web.Dockerfile"
  local node_ver pnpm_ver dockerfile_text

  t_file "$nvmrc"
  t_file "$package_json"
  t_file "$dockerfile"
  if [ ! -f "$nvmrc" ] || [ ! -f "$package_json" ] || [ ! -f "$dockerfile" ]; then
    return
  fi

  node_ver=$(tr -d '\r\n' < "$nvmrc")
  t_true "node version parsed from web/.nvmrc" test -n "$node_ver"
  pnpm_ver=$(sed -n 's/.*"packageManager"[[:space:]]*:[[:space:]]*"pnpm@\([^"]*\)".*/\1/p' "$package_json" | head -1)
  t_true "pnpm version parsed from web/package.json" test -n "$pnpm_ver"

  dockerfile_text=$(tr -d '\r' < "$dockerfile")
  t_match "^FROM node:${node_ver}-slim AS build$" "$dockerfile_text" \
    "web.Dockerfile node build stage matches web/.nvmrc"
  t_match "pnpm@${pnpm_ver}([[:space:]]|$)" "$dockerfile_text" \
    "web.Dockerfile pnpm install matches web/package.json"
  t_match "^COPY --from=build /dist/ /usr/share/nginx/html/$" "$dockerfile_text" \
    "web.Dockerfile copies /dist/ into the nginx html root"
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

# A docker that logs its arguments and fails, so the CI scripts stop early and clean up.
write_failing_docker() {
  mkdir -p "$T_TMP/bin"
  cat > "$T_TMP/bin/docker" <<EOF
#!/usr/bin/env bash
printf '%s\\n' "\$*" >> "$T_TMP/docker.log"
exit 1
EOF
  chmod +x "$T_TMP/bin/docker"
  : > "$T_TMP/docker.log"
}

smoke_ignores_ambient_project() {
  local rc=0 others
  write_failing_docker
  COMPOSE_PROJECT_NAME=other PATH="$T_TMP/bin:$PATH" bash "$REPO/docker/ci/smoke.sh" \
    > "$T_TMP/smoke.out" 2>&1 || rc=$?
  t_eq 1 "$rc" "smoke.sh exit with a failing docker"
  t_match ' down --volumes --remove-orphans$' "$(cat "$T_TMP/docker.log")" "smoke.sh tears its stack down"
  # -p outranks COMPOSE_PROJECT_NAME; the file's own name does not.
  others=$(grep -v '^compose -p axon-smoke ' "$T_TMP/docker.log" || true)
  t_eq "" "$others" "every smoke.sh compose call names its project"
}

check_removes_its_temp_folders() {
  write_failing_docker
  mkdir -p "$T_TMP/check-tmp"
  TMPDIR="$T_TMP/check-tmp" PATH="$T_TMP/bin:$PATH" bash "$REPO/docker/ci/check.sh" \
    > "$T_TMP/check.out" 2>&1 || true
  t_match '^FAIL context' "$(cat "$T_TMP/check.out")" "check.sh ran the context check"
  t_match '^FAIL config-production' "$(cat "$T_TMP/check.out")" "check.sh ran the config checks"
  t_eq "" "$(ls -A "$T_TMP/check-tmp")" "check.sh leaves no temp folder"
}

# nginx refuses to start on an IPv6 listener when the kernel has IPv6 disabled.
web_listens_on_ipv4_only() {
  local listeners
  listeners=$(tr -d '\r' < "$REPO/docker/web/web.conf.template" | sed -n 's/^[[:space:]]*listen[[:space:]]*//p')
  t_eq "8082;" "$listeners" "web.conf.template listeners"
}

# `compose restart` restarts every container at once, without waiting for Postgres.
development_server_recovers_from_a_restart() {
  local service
  service=$(tr -d '\r' < "$REPO/docker/docker-compose.development.yml" |
    awk '/^  [a-z]/ { inside = ($1 == "axon-server:") } inside')
  t_match "^    restart: unless-stopped$" "$service" "development axon-server restart policy"
}

t_case rust_version_matches rust_version_matches
t_case node_and_pnpm_versions_match node_and_pnpm_versions_match
t_case deployment_variables_agree deployment_variables_agree
t_case smoke_ignores_ambient_project smoke_ignores_ambient_project
t_case check_removes_its_temp_folders check_removes_its_temp_folders
t_case web_listens_on_ipv4_only web_listens_on_ipv4_only
t_case development_server_recovers_from_a_restart development_server_recovers_from_a_restart
t_done
