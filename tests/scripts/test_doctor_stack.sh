#!/usr/bin/env bash
# Tests for doctor.{sh,ps1} development checks: TLS, hosts, Postgres, migration, identity,
# bootstrap and web packages.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

half_log() {
  if [ "$HALF" = sh ]; then
    printf '%s' "$SH_LOG"
  else
    printf '%s' "$PS_LOG"
  fi
}

setup_stack_sysbin() {
  STACK_SYSBIN="$T_TMP/doctor-stack-sysbin"
  if [ ! -d "$STACK_SYSBIN" ]; then
    twin_sysbin "$STACK_SYSBIN" dirname tr sed cat mkdir grep cut head tail wc ls uname cygpath printenv env date rm basename sha256sum
  fi
}

seed_dev_config() {
  local port=${1:-5433}
  mkdir -p "$SEED/backend/config"
  printf '[database]\nurl = "postgres://localhost:%s/axon"\n' "$port" \
    > "$SEED/backend/config/development.toml"
}

seed_dev_vault() {
  local dir="$SEED/!ref/vault/development"
  mkdir -p "$dir"
  printf 'POSTGRES_USER=postgres\nPOSTGRES_PASSWORD=pg-secret\n' > "$dir/postgres.env"
  printf 'AXON__DATABASE__USERNAME=postgres\nAXON__DATABASE__PASSWORD=pg-secret\nAXON__CRYPTO__KEYS=v1:key\nAXON__AUTH__API_KEY=axk_key\n' > "$dir/axon.env"
  printf 'ZITADEL_MASTERKEY=master\nZITADEL_DATABASE_POSTGRES_USER_USERNAME=zitadel\nZITADEL_DATABASE_POSTGRES_USER_PASSWORD=zpass\nZITADEL_DATABASE_POSTGRES_ADMIN_USERNAME=postgres\nZITADEL_DATABASE_POSTGRES_ADMIN_PASSWORD=pg-secret\n' > "$dir/zitadel.env"
}

seed_cert_files() {
  local dir="$SEED/docker/shared/nginx/certs"
  mkdir -p "$dir"
  local file
  for file in axon-dev-ca.crt axon-dev-ca.key axon.local.crt axon.local.key axon.local.pfx; do
    printf 'test-%s\n' "$file" > "$dir/$file"
  done
}

seed_local_toml() {
  local content=$1
  mkdir -p "$SEED/backend/config"
  printf '%s' "$content" > "$SEED/backend/config/local.toml"
}

write_hosts() {
  mkdir -p "$T_TMP/cwd"
  printf '%s' "$1" > "$T_TMP/cwd/hosts"
}

write_ready_responses() {
  local d=$1 sha=$2 fingerprint=$3
  rm -rf "$d"
  mkdir -p "$d"
  printf 'Docker version 29.0.0\n' > "$d/docker.version.stdout"
  printf 'Docker Compose version v2.30.0\n' > "$d/docker.compose.stdout"
  printf 'cargo 1.100.1\n' > "$d/cargo.version.stdout"
  printf 'sqlx-cli 0.9.1\n' > "$d/sqlx.version.stdout"
  printf '7-Zip 26.00\n' > "$d/7z.i.stdout"
  printf 'OpenSSL 3.5.7\n' > "$d/openssl.version.stdout"
  printf '10.0.0\n' > "$d/pnpm.version.stdout"
  printf 'Flutter 3.35.0 • channel stable\n' > "$d/flutter.version.stdout"
  printf 'true|development\n' > "$d/docker.3.stdout"
  printf '127.0.0.1:5433\n' > "$d/docker.4.stdout"
  printf '1\n' > "$d/docker.5.stdout"
  printf 'public._sqlx_migrations\n' > "$d/docker.6.stdout"
  printf '1|t|%s\n' "$sha" > "$d/docker.7.stdout"
  printf 'SHA1 Fingerprint=%s\n' "$fingerprint" > "$d/openssl.x509.stdout"
  printf 'SHA2-384(file)= %s\n' "$sha" > "$d/openssl.dgst.stdout"
  printf 'Cert Hash(sha1): %s\n' "$fingerprint" > "$d/certutil.stdout"
  printf '{"issuer":"https://axon.local:44400"}\n' > "$d/curl.stdout"
}

setup_certutil_fake() {
  CERTBIN="$T_TMP/doctor-certbin"
  rm -rf "$CERTBIN"
  mkdir -p "$CERTBIN"
  twin_fake "$CERTBIN" certutil
}

real_sha384() {
  local openssl
  openssl=$(command -v openssl 2>/dev/null || true)
  if [ -z "$openssl" ]; then
    return 1
  fi
  ( cd "$REPO" && "$openssl" dgst -sha384 backend/crates/data/migrations/0001_InitialSchema.sql 2>/dev/null ) |
    awk '{print $NF}'
}

check_development_rows() {
  local out names statuses
  out=$(tr -d '\r' < "$OUT")
  names=$(printf '%s\n' "$out" | awk 'NF >= 2 { print $2 }' | tr '\n' ' ')
  names=${names% }
  t_eq 0 "$RC" "$HALF development order exit"
  t_eq 'docker cargo sqlx 7z openssl pnpm flutter vault certificate certificate-trusted hosts postgres migration identity zitadel-bootstrap web-packages' \
    "$names" "$HALF development row order"
  t_eq 15 "$(printf '%s\n' "$out" | grep -c '^PASS ')" "$HALF development pass rows"
  t_match '^SKIP web-packages ' "$out" "$HALF web packages skipped before 04"
  t_not_contains 'FAIL ' "$out" "$HALF development no fail rows"
  t_not_contains 'WARN ' "$out" "$HALF development no warn rows"
}

development_order() {
  local sha fingerprint
  sha=$(real_sha384)
  fingerprint='01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67'
  setup_certutil_fake
  t_sandbox
  seed_dev_config 5433
  seed_dev_vault
  seed_cert_files
  seed_local_toml $'[auth.oidc]\nissuer = "https://axon.local:44400"\naudiences = ["aud-1"]\nweb_client_id = "web-id"\napp_client_id = "app-id"\ncli_client_id = "cli-id"\n\n[auth.bootstrap]\nadmin_email = "admin@axon.local"\n'
  write_hosts $'127.0.0.1 localhost axon.local\n::1 axon.local # dev\n'
  write_ready_responses "$T_TMP/stack-fake" "$sha" "$fingerprint"
  TWIN_AXON_OS=windows TWIN_ENV_AXON_HOSTS_FILE=hosts \
    AXON_FAKE_DIR="$T_TMP/stack-fake" TWIN_PATH="$CERTBIN:$REPO/tests/scripts/fakes:$PATH" \
    twin doctor check development
  each_half check_development_rows
}

offline_no_live_calls() {
  t_sandbox
  TWIN_ENV_AXON_DOCTOR_ONLY='postgres,migration,identity' TWIN_ENV_AXON_DOCTOR_OFFLINE=1 \
    AXON_FAKE_DIR="$T_TMP/offline-fake" twin doctor check development
  each_half check_offline_rows
}

check_offline_rows() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF offline exit 0"
  t_eq $'SKIP postgres offline\nSKIP migration offline\nSKIP identity offline' "$out" "$HALF offline rows"
  t_eq "" "$(cat "$(half_log)")" "$HALF offline makes no live calls"
}

check_certificate_row() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq "$CERT_RC" "$RC" "$HALF $CERT_LABEL exit"
  t_match "^$CERT_STATUS $CERT_NAME " "$out" "$HALF $CERT_LABEL status"
  t_match "$CERT_PATTERN" "$out" "$HALF $CERT_LABEL detail"
}

run_certificate_case() {
  local label=$1 rc=$2 status=$3 pattern=$4
  CERT_LABEL=$label
  CERT_RC=$rc
  CERT_STATUS=$status
  CERT_PATTERN=$pattern
  CERT_NAME=${5:-certificate}
  each_half check_certificate_row
}

certificate_and_hosts() {
  local d
  d="$T_TMP/cert-fake"
  t_sandbox
  seed_cert_files
  mkdir -p "$d"
  printf 'OpenSSL 3.5.7\n' > "$d/openssl.version.stdout"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=certificate twin doctor check development
  tr -d '\r' < "$SH_OUT" > /dev/null
  run_certificate_case 'certificate pass' 0 PASS 'certificate chain, purpose, hostname and expiry are valid'
  check_cert_logs_pass

  t_sandbox
  seed_cert_files
  rm -f "$SEED/docker/shared/nginx/certs/axon.local.pfx"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=certificate twin doctor check development
  run_certificate_case 'certificate missing file' 1 FAIL 'axon\.local\.pfx.*cert\.(sh|ps1) gen'
  t_eq "" "$(cat "$(half_log)")" "$HALF missing certificate skips openssl"

  t_sandbox
  seed_cert_files
  printf '1' > "$d/openssl.verify.exit"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=certificate twin doctor check development
  run_certificate_case 'invalid chain' 1 FAIL 'chain, purpose or hostname'
  rm -f "$d/openssl.verify.exit"

  t_sandbox
  seed_cert_files
  printf '1' > "$d/openssl.x509.2.exit"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=certificate twin doctor check development
  run_certificate_case 'expired certificate' 1 FAIL 'expired'
  rm -f "$d/openssl.x509.2.exit"

  t_sandbox
  seed_cert_files
  printf '1' > "$d/openssl.x509.3.exit"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=certificate twin doctor check development
  run_certificate_case 'renewal warning' 0 WARN 'expires within 30 days'
  rm -f "$d/openssl.x509.3.exit"

  t_sandbox
  seed_cert_files
  setup_stack_sysbin
  TWIN_PATH="$STACK_SYSBIN" PROGRAMFILES="$T_TMP/empty-doctor-programs" \
    ProgramFiles="$T_TMP/empty-doctor-programs" ProgramW6432="$T_TMP/empty-doctor-programs" \
    TWIN_ENV_AXON_DOCTOR_ONLY=certificate twin doctor check development
  run_certificate_case 'missing openssl' 1 FAIL 'openssl not found'
  t_eq "" "$(cat "$(half_log)")" "$HALF missing openssl no tool calls"

  # Certificate trust store checks.
  setup_certutil_fake
  local fingerprint='01:23:45:67:89:AB:CD:EF:01:23:45:67:89:AB:CD:EF:01:23:45:67'
  t_sandbox
  seed_cert_files
  mkdir -p "$d"
  printf 'SHA1 Fingerprint=%s\n' "$fingerprint" > "$d/openssl.x509.stdout"
  printf 'Cert Hash(sha1): %s\n' "$fingerprint" > "$d/certutil.stdout"
  TWIN_AXON_OS=windows AXON_FAKE_DIR="$d" TWIN_PATH="$CERTBIN:$REPO/tests/scripts/fakes:$PATH" \
    TWIN_ENV_AXON_DOCTOR_ONLY=certificate-trusted twin doctor check development
  run_certificate_case 'trusted pass' 0 PASS 'trusted in the Windows Root store' certificate-trusted
  check_trusted_tool_logs

  t_sandbox
  seed_cert_files
  printf 'Cert Hash(sha1): 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00\n' > "$d/certutil.stdout"
  TWIN_AXON_OS=windows AXON_FAKE_DIR="$d" TWIN_PATH="$CERTBIN:$REPO/tests/scripts/fakes:$PATH" \
    TWIN_ENV_AXON_DOCTOR_ONLY=certificate-trusted twin doctor check development
  run_certificate_case 'stale trusted CA' 1 FAIL 'not trusted in the Root store' certificate-trusted

  t_sandbox
  seed_cert_files
  rm -f "$SEED/docker/shared/nginx/certs/axon-dev-ca.crt"
  TWIN_AXON_OS=windows AXON_FAKE_DIR="$d" TWIN_PATH="$CERTBIN:$REPO/tests/scripts/fakes:$PATH" \
    TWIN_ENV_AXON_DOCTOR_ONLY=certificate-trusted twin doctor check development
  run_certificate_case 'missing CA for trust' 1 FAIL 'cert\.(sh|ps1) gen' certificate-trusted
  t_eq "" "$(cat "$(half_log)")" "$HALF missing CA makes no tool calls"

  # Hosts parsing cases.
  t_sandbox
  write_hosts $'127.0.0.1 localhost axon.local # dev\n'
  TWIN_ENV_AXON_HOSTS_FILE=hosts TWIN_ENV_AXON_DOCTOR_ONLY=hosts twin doctor check development
  run_hosts_case 'hosts pass' 0 PASS 'maps axon\.local to 127\.0\.0\.1$'
  t_eq "" "$(cat "$(half_log)")" "$HALF hosts no tool calls"

  t_sandbox
  write_hosts $'127.0.0.1 localhost myaxon.local\n# 127.0.0.1 axon.local\n127.0.0.1 myaxon.local\n'
  TWIN_ENV_AXON_HOSTS_FILE=hosts TWIN_ENV_AXON_DOCTOR_ONLY=hosts twin doctor check development
  run_hosts_case 'hosts partial and commented' 1 FAIL "; add '127\.0\.0\.1 axon\.local'( to |$)"

  t_sandbox
  write_hosts $'127.0.0.1 other.local\n::1 axon.local\n'
  TWIN_ENV_AXON_HOSTS_FILE=hosts TWIN_ENV_AXON_DOCTOR_ONLY=hosts twin doctor check development
  run_hosts_case 'hosts IPv6 entry only' 1 FAIL "; add '127\.0\.0\.1 axon\.local'( to |$)"

  t_sandbox
  TWIN_ENV_AXON_HOSTS_FILE=missing-hosts-file TWIN_ENV_AXON_DOCTOR_ONLY=hosts twin doctor check development
  run_hosts_case 'hosts missing file' 1 FAIL "; add '127\.0\.0\.1 axon\.local'( to |$)"
}

check_cert_logs_pass() {
  local log
  log=$(cat "$(half_log)")
  t_match '^openssl	verify	-CAfile	.*axon-dev-ca\.crt	-purpose	sslserver	-verify_hostname	axon\.local	.*axon\.local\.crt' \
    "$log" "$HALF certificate verify args"
  t_match 'openssl	x509	-checkend	2592000	-noout	-in	' "$log" "$HALF certificate expiry check"
}

check_trusted_tool_logs() {
  local log
  log=$(cat "$(half_log)")
  t_match 'openssl	x509	-noout	-fingerprint	-sha1	-in	' "$log" "$HALF trusted fingerprint args"
  t_match 'certutil	-store	Root	Axon Development CA' "$log" "$HALF trusted certutil args"
}

check_hosts_row() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq "$HOSTS_RC" "$RC" "$HALF $HOSTS_LABEL exit"
  t_match "^$HOSTS_STATUS hosts " "$out" "$HALF $HOSTS_LABEL status"
  t_match "$HOSTS_PATTERN" "$out" "$HALF $HOSTS_LABEL detail"
}

run_hosts_case() {
  HOSTS_LABEL=$1
  HOSTS_RC=$2
  HOSTS_STATUS=$3
  HOSTS_PATTERN=$4
  each_half check_hosts_row
}

check_discovery_row() {
  local out log
  out=$(tr -d '\r' < "$OUT")
  log=$(cat "$(half_log)")
  t_eq "$DISC_RC" "$RC" "$HALF $DISC_LABEL exit"
  t_match "^$DISC_STATUS identity " "$out" "$HALF $DISC_LABEL status"
  t_match "$DISC_PATTERN" "$out" "$HALF $DISC_LABEL detail"
  if [ "$DISC_SKIP_LOG" != yes ]; then
    t_match $'^curl\t--disable\t' "$log" "$HALF $DISC_LABEL curl --disable first"
    t_not_contains $'\t-k\t' "$log" "$HALF $DISC_LABEL no -k"
    t_not_contains '--insecure' "$log" "$HALF $DISC_LABEL no --insecure"
    t_not_contains '--ssl-no-revoke' "$log" "$HALF $DISC_LABEL no --ssl-no-revoke"
    t_match $'--connect-timeout\t5' "$log" "$HALF $DISC_LABEL bounded connect timeout"
    t_match $'--max-time\t15' "$log" "$HALF $DISC_LABEL bounded max time"
  fi
}

run_discovery_case() {
  DISC_LABEL=$1
  DISC_RC=$2
  DISC_STATUS=$3
  DISC_PATTERN=$4
  DISC_SKIP_LOG=${5:-no}
  each_half check_discovery_row
}

trusted_discovery() {
  local d
  d="$T_TMP/discovery-fake"
  t_sandbox
  seed_local_toml $'[auth.oidc]\nissuer = "https://axon.local:44400"\n'
  mkdir -p "$d"
  printf '{"issuer":"https://axon.local:44400"}\n' > "$d/curl.stdout"
  TWIN_AXON_OS=windows AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=identity twin doctor check development
  run_discovery_case 'windows discovery pass' 0 PASS 'discovery answers over trusted TLS'
  each_half check_windows_curl_flag

  t_sandbox
  seed_local_toml $'[auth.oidc]\nissuer = "https://axon.local:44400"\n'
  TWIN_AXON_OS=linux AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=identity twin doctor check development
  run_discovery_case 'linux discovery pass' 0 PASS 'discovery answers over trusted TLS'
  each_half check_linux_curl_no_windows_flag

  t_sandbox
  seed_local_toml $'[auth.oidc]\nissuer = "https://axon.local:44400"\n'
  printf '{"issuer":"https://wrong.example"}\n' > "$d/curl.stdout"
  TWIN_AXON_OS=linux AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=identity twin doctor check development
  run_discovery_case 'wrong issuer' 1 FAIL 'issuer does not match https://axon\.local:44400'

  printf '{"issuer":"https://own.example"}\n' > "$d/curl.stdout"
  local own
  for own in $'[auth.oidc]\nissuer = "https://own.example" # mine\n' \
    'auth = { oidc = { issuer = "https://own.example" } }'; do
    t_sandbox
    seed_local_toml "$own"
    TWIN_AXON_OS=linux AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=identity twin doctor check development
    run_discovery_case "own issuer: ${own%%$'\n'*}" 0 PASS 'discovery answers over trusted TLS'
  done

  printf '{"issuer":"https://axon.local:44400"}\n' > "$d/curl.stdout"
  printf '60' > "$d/curl.exit"
  t_sandbox
  seed_local_toml $'[auth.oidc]\nissuer = "https://axon.local:44400"\n'
  TWIN_AXON_OS=linux AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=identity twin doctor check development
  run_discovery_case 'invalid TLS' 1 FAIL 'discovery failed over trusted TLS'
  rm -f "$d/curl.exit"

  t_sandbox
  setup_stack_sysbin
  TWIN_PATH="$STACK_SYSBIN" TWIN_ENV_AXON_DOCTOR_ONLY=identity twin doctor check development
  run_discovery_case 'missing curl' 1 FAIL 'curl not found' yes
  t_eq "" "$(cat "$(half_log)")" "$HALF missing curl makes no tool calls"
}

check_windows_curl_flag() {
  local log
  log=$(cat "$(half_log)")
  t_match '--ssl-revoke-best-effort' "$log" "$HALF windows curl adds revocation best effort"
  t_match 'https://axon\.local:44400/\.well-known/openid-configuration' "$log" "$HALF discovery URL"
}

check_linux_curl_no_windows_flag() {
  local log
  log=$(cat "$(half_log)")
  t_not_contains '--ssl-revoke-best-effort' "$log" "$HALF linux curl omits Windows flag"
}

check_bootstrap_row() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq "$BOOT_RC" "$RC" "$HALF $BOOT_LABEL exit"
  t_match "^$BOOT_STATUS zitadel-bootstrap " "$out" "$HALF $BOOT_LABEL status"
  t_match "$BOOT_PATTERN" "$out" "$HALF $BOOT_LABEL detail"
  if [ -n "${BOOT_FORBID-}" ]; then
    t_not_contains "$BOOT_FORBID" "$out" "$HALF $BOOT_LABEL forbids $BOOT_FORBID"
  fi
}

run_bootstrap_case() {
  local label=$1 rc=$2 status=$3 pattern=$4
  BOOT_LABEL=$label
  BOOT_RC=$rc
  BOOT_STATUS=$status
  BOOT_PATTERN=$pattern
  BOOT_FORBID=''
  each_half check_bootstrap_row
}

bootstrap_shapes() {
  local fresh dotted quoted unrelated
  fresh=$'[auth.oidc]\nissuer = "https://axon.local:44400"\naudiences = ["404974551210917891"]\nweb_client_id = "web-id"\napp_client_id = "app-id"\ncli_client_id = "cli-id"\n\n[auth.bootstrap]\nadmin_email = "admin@axon.local"\n'
  dotted=$'auth.oidc.audiences = ["aud-1"]\nauth.oidc.web_client_id = "web-id"\nauth.oidc.app_client_id = "app-id"\nauth.oidc.cli_client_id = "cli-id"\nauth.bootstrap.admin_email = "admin@axon.local"\n'
  quoted=$'[auth.oidc]\naudiences = [\n  \'aud-1\', # first\n  "aud#2", # hash stays inside the string\n]\nweb_client_id = \'web-id\'\napp_client_id = "app-id" # comment\ncli_client_id = \'cli-id\'\n\n[auth.bootstrap]\nadmin_subject = \'subject-1\' # manual\n'
  unrelated=$'[other]\nweb_client_id = "wrong"\napp_client_id = "wrong"\ncli_client_id = "wrong"\naudiences = ["wrong"]\n[auth.oidc]\nweb_client_id = "web-id"\n'

  t_sandbox
  seed_local_toml "$fresh"
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'fresh local.toml' 0 PASS 'local\.toml has the client ids'
  t_eq "" "$(cat "$(half_log)")" "$HALF bootstrap no tool calls"

  t_sandbox
  seed_local_toml "$dotted"
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'dotted local.toml' 0 PASS 'local\.toml has the client ids'

  t_sandbox
  seed_local_toml "$quoted"
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'quoted multiline local.toml' 0 PASS 'local\.toml has the client ids'

  t_sandbox
  seed_local_toml "$unrelated"
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'unrelated section partial ids' 1 FAIL 'cargo xtask zitadel-bootstrap'

  local empty_aud='[auth.oidc]
audiences = [""]
web_client_id = "web-id"
app_client_id = "app-id"
cli_client_id = "cli-id"

[auth.bootstrap]
admin_email = "admin@axon.local"
'
  t_sandbox
  seed_local_toml "$empty_aud"
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'empty audience string' 1 FAIL 'nonempty auth\.oidc\.audiences'

  local no_aud='[auth.oidc]
audiences = []
web_client_id = "web-id"
app_client_id = "app-id"
cli_client_id = "cli-id"

[auth.bootstrap]
admin_email = "admin@axon.local"
'
  t_sandbox
  seed_local_toml "$no_aud"
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'empty audiences array' 1 FAIL 'nonempty auth\.oidc\.audiences'

  local both_boot='[auth.oidc]
audiences = ["aud-1"]
web_client_id = "web-id"
app_client_id = "app-id"
cli_client_id = "cli-id"

[auth.bootstrap]
admin_email = "admin@axon.local"
admin_subject = "subject-1"
'
  t_sandbox
  seed_local_toml "$both_boot"
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'both bootstrap rules' 1 FAIL 'keep exactly one.*manually'
  t_not_contains 'cargo xtask' "$(tr -d '\r' < "$SH_OUT")" "sh both bootstrap rules do not suggest rewriting"

  local no_boot='[auth.oidc]
audiences = ["aud-1"]
web_client_id = "web-id"
app_client_id = "app-id"
cli_client_id = "cli-id"

[auth.bootstrap]
'
  t_sandbox
  seed_local_toml "$no_boot"
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'no bootstrap rule' 1 FAIL 'cargo xtask zitadel-bootstrap'

  t_sandbox
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'missing local.toml' 1 FAIL 'local\.toml is missing.*cargo xtask zitadel-bootstrap'

  local hash_email='[auth.oidc]
audiences = ["aud-1"]
web_client_id = "web-id"
app_client_id = "app-id"
cli_client_id = "cli-id"

[auth.bootstrap]
admin_email = "admin#tag@axon.local" # comment
'
  t_sandbox
  seed_local_toml "$hash_email"
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'hash inside quoted bootstrap' 0 PASS 'local\.toml has the client ids'

  # The inline and quoted-key forms zitadel-bootstrap preserves.
  local ids='audiences = ["a,1", "}"], web_client_id = "web-id", app_client_id = "app-id", cli_client_id = "cli-id"' inline
  for inline in \
    "auth = { oidc = { $ids }, bootstrap = { admin_subject = 'sub-1' } }" \
    $'[auth]\noidc = { '"$ids"$' } # comment\nbootstrap = { admin_subject = "sub-1" }' \
    $'["auth" . oidc]\naudiences = ["a"]\nweb_client_id = "w"\napp_client_id = "a"\ncli_client_id = "c"\n[auth]\nbootstrap."admin_email" = "a@axon.local"'; do
    t_sandbox
    seed_local_toml "$inline"
    TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
    run_bootstrap_case "inline: ${inline%%$'\n'*}" 0 PASS 'local\.toml has the client ids'
  done

  t_sandbox
  seed_local_toml 'auth = { oidc = { audiences = [""], web_client_id = "web-id" }, bootstrap = { admin_subject = "s" } }'
  TWIN_ENV_AXON_DOCTOR_ONLY=zitadel-bootstrap twin doctor check development
  run_bootstrap_case 'incomplete inline table' 1 FAIL 'client ids.*nonempty auth\.oidc\.audiences'
}

check_migration_rows() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq "$MIG_RC" "$RC" "$HALF $MIG_LABEL exit"
  t_match "$MIG_PATTERN" "$out" "$HALF $MIG_LABEL detail"
  local log
  log=$(cat "$(half_log)")
  t_not_contains 'DROP SCHEMA' "$log" "$HALF $MIG_LABEL read-only"
}

run_migration_case() {
  local label=$1 rc=$2 pattern=$3
  MIG_LABEL=$label
  MIG_RC=$rc
  MIG_PATTERN=$pattern
  each_half check_migration_rows
}

migration_states() {
  local d sha
  d="$T_TMP/migration-fake"
  sha=$(real_sha384)
  mkdir -p "$d"

  # Complete data for a passing postgres and migration pair.
  setup_migration_responses() {
    local port=$1 row_sha=$2
    rm -f "$d"/*
    printf 'true|development\n' > "$d/docker.1.stdout"
    printf '127.0.0.1:%s\n' "$port" > "$d/docker.2.stdout"
    printf '1\n' > "$d/docker.3.stdout"
    printf 'public._sqlx_migrations\n' > "$d/docker.4.stdout"
    printf '1|t|%s\n' "$row_sha" > "$d/docker.5.stdout"
    printf 'SHA2-384(file)= %s\n' "$sha" > "$d/openssl.dgst.stdout"
  }

  t_sandbox
  seed_dev_config 5433
  setup_migration_responses 5433 "$sha"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY='postgres,migration' twin doctor check development
  run_migration_case 'postgres and migration pass' 0 '^PASS (postgres|migration) '
  each_half check_both_pass_rows
  each_half check_migration_log_pass

  t_sandbox
  seed_dev_config 5444
  setup_migration_responses 5444 "$sha"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY='postgres,migration' twin doctor check development
  run_migration_case 'different configured port' 0 'PASS migration '
  each_half check_postgres_port_5444

  t_sandbox
  seed_dev_config 5433
  setup_migration_responses 54330 "$sha"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY='postgres,migration' twin doctor check development
  run_migration_case 'port substring mismatch' 1 'FAIL postgres .*5433'

  t_sandbox
  seed_dev_config 5433
  setup_migration_responses 5433 "$sha"
  printf '1' > "$d/docker.1.exit"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY='postgres,migration' twin doctor check development
  run_migration_case 'failing inspect' 1 'FAIL postgres .*axon-postgres'
  each_half check_postgres_failed_skips_migration

  t_sandbox
  seed_dev_config 5433
  setup_migration_responses 5433 "$sha"
  printf '1' > "$d/docker.3.exit"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY='postgres,migration' twin doctor check development
  run_migration_case 'failing select' 1 'FAIL postgres .*SELECT 1'
  each_half check_postgres_failed_skips_migration

  t_sandbox
  seed_dev_config 5433
  setup_migration_responses 5433 "$sha"
  : > "$d/docker.4.stdout"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY='postgres,migration' twin doctor check development
  run_migration_case 'missing migration table' 0 'SKIP migration .*cargo serve'
  each_half check_missing_table_log

  t_sandbox
  seed_dev_config 5433
  setup_migration_responses 5433 "$sha"
  : > "$d/docker.5.stdout"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY='postgres,migration' twin doctor check development
  run_migration_case 'empty migration table' 0 'SKIP migration .*cargo serve'

  t_sandbox
  seed_dev_config 5433
  setup_migration_responses 5433 "$sha"
  printf '1|f|%s\n' "$sha" > "$d/docker.5.stdout"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY='postgres,migration' twin doctor check development
  run_migration_case 'unsuccessful migration' 1 'FAIL migration .*db\.(sh|ps1) drop development.*deletes all data'
  each_half check_unsuccessful_log

  t_sandbox
  seed_dev_config 5433
  setup_migration_responses 5433 '000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000'
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY='postgres,migration' twin doctor check development
  run_migration_case 'checksum drift' 1 'FAIL migration .*db\.(sh|ps1) drop development.*deletes all data'

  t_sandbox
  rm -f "$d"/*
  printf '1' > "$d/docker.1.exit"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=migration twin doctor check development
  run_migration_case 'standalone migration unavailable' 1 'FAIL migration .*Postgres is unavailable'
  each_half check_standalone_log

  t_sandbox
  rm -f "$d"/*
  printf 'true|development\n' > "$d/docker.1.stdout"
  printf '1' > "$d/docker.2.exit"
  AXON_FAKE_DIR="$d" TWIN_ENV_AXON_DOCTOR_ONLY=migration twin doctor check development
  run_migration_case 'standalone query failure' 1 'FAIL migration .*could not inspect'
}

check_migration_log_pass() {
  local log
  log=$(cat "$(half_log)")
  t_match '_sqlx_migrations' "$log" "$HALF migration queries table"
  t_match 'WHERE version = 1' "$log" "$HALF migration reads version 1"
  t_match 'openssl	dgst	-sha384	' "$log" "$HALF migration hashes the file"
}

check_both_pass_rows() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^PASS postgres ' "$out" "$HALF postgres passes"
  t_match '^PASS migration ' "$out" "$HALF migration passes"
}

check_postgres_port_5444() {
  t_match '^PASS postgres .*port 5444' "$(tr -d '\r' < "$OUT")" "$HALF configured port used"
}

check_postgres_failed_skips_migration() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_match '^SKIP migration postgres is unavailable$' "$out" "$HALF migration skipped after postgres failure"
}

check_missing_table_log() {
  t_not_contains 'WHERE version = 1' "$(cat "$(half_log)")" "$HALF missing table skips row query"
}

check_unsuccessful_log() {
  t_not_contains 'dgst' "$(cat "$(half_log)")" "$HALF unsuccessful migration skips hashing"
}

check_standalone_log() {
  local log
  log=$(cat "$(half_log)")
  t_match 'docker	inspect' "$log" "$HALF standalone migration checks ownership"
  t_not_contains 'to_regclass' "$log" "$HALF standalone unavailable skips query"
}

check_web_row() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq "$WEB_RC" "$RC" "$HALF $WEB_LABEL exit"
  t_match "^$WEB_STATUS web-packages " "$out" "$HALF $WEB_LABEL status"
  t_match "$WEB_PATTERN" "$out" "$HALF $WEB_LABEL detail"
}

run_web_case() {
  WEB_LABEL=$1
  WEB_RC=$2
  WEB_STATUS=$3
  WEB_PATTERN=$4
  each_half check_web_row
}

web_packages() {
  t_sandbox
  TWIN_ENV_AXON_DOCTOR_ONLY=web-packages twin doctor check development
  run_web_case 'no web directory' 0 SKIP 'before contract 04'

  t_sandbox
  mkdir -p "$SEED/web"
  TWIN_ENV_AXON_DOCTOR_ONLY=web-packages twin doctor check development
  run_web_case 'empty web directory' 0 SKIP 'before contract 04'

  t_sandbox
  mkdir -p "$SEED/web"
  printf '{"name":"web"}\n' > "$SEED/web/package.json"
  TWIN_ENV_AXON_DOCTOR_ONLY=web-packages twin doctor check development
  run_web_case 'missing packages' 0 WARN 'fix: \./js\.(sh|ps1) install'
  t_eq "" "$(cat "$(half_log)")" "$HALF web packages does not call pnpm"

  t_sandbox
  mkdir -p "$SEED/web/node_modules"
  printf '{"name":"web"}\n' > "$SEED/web/package.json"
  printf 'lockfileVersion: 9\n' > "$SEED/web/node_modules/.modules.yaml"
  TWIN_ENV_AXON_DOCTOR_ONLY=web-packages twin doctor check development
  run_web_case 'installed modules yaml' 0 PASS 'web packages are installed'

  t_sandbox
  mkdir -p "$SEED/web/node_modules/pkg"
  printf '{"name":"web"}\n' > "$SEED/web/package.json"
  TWIN_ENV_AXON_DOCTOR_ONLY=web-packages twin doctor check development
  run_web_case 'installed node_modules directory' 0 PASS 'web packages are installed'
}

t_case development_order development_order
t_case offline_no_live_calls offline_no_live_calls
t_case certificate_and_hosts certificate_and_hosts
t_case trusted_discovery trusted_discovery
t_case bootstrap_shapes bootstrap_shapes
t_case migration_states migration_states
t_case web_packages web_packages
t_done
