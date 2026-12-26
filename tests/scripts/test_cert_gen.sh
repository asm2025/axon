#!/usr/bin/env bash
# Tests for cert generation against a real OpenSSL. Every OpenSSL call goes
# through the openssl fake, which logs it and forwards it to the real binary.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
unset MSYS_NO_PATHCONV

REAL_OPENSSL=$(
  (
    unset AXON_OPENSSL
    PATH=$(printf '%s' "$PATH" | tr ':' '\n' | grep -v 'tests/scripts/fakes' | paste -sd ':' -)
    export PATH
    . "$REPO/scripts/lib/common.sh"
    axon_find_openssl
  ) 2>/dev/null || true
)
if [ -z "$REAL_OPENSSL" ]; then
  if [ -n "${CI:-}" ]; then
    printf 'OpenSSL not found and CI is set\n' >&2
    exit 1
  fi
  t_skip "OpenSSL not found"
fi
export AXON_FAKE_REAL_OPENSSL="$REAL_OPENSSL"

file_sha() {
  ( . "$REPO/scripts/lib/common.sh"; axon_sha256 "$1" )
}

file_mode() {
  stat -c '%a' "$1" 2>/dev/null || stat -f '%Lp' "$1"
}

ospath() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -m "$1"
  else
    printf '%s' "$1"
  fi
}

is_windows_host() {
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) return 0 ;;
    *) return 1 ;;
  esac
}

cert_dir() {
  printf '%s/certs' "$SB"
}

check_mode() {
  local want=$1 path=$2 got
  got=$(file_mode "$path")
  t_eq "$want" "$got" "$HALF mode of $(basename "$path")"
}

verify_chain() {
  local dir
  dir=$(cert_dir)
  if ! "$REAL_OPENSSL" verify -CAfile "$(ospath "$dir/axon-dev-ca.crt")" "$(ospath "$dir/axongw.local.crt")" >/dev/null 2>&1; then
    t_fail "$HALF certificate chain does not verify"
  fi
}

check_pfx_opens() {
  local dir
  dir=$(cert_dir)
  if ! "$REAL_OPENSSL" pkcs12 -in "$(ospath "$dir/axongw.local.pfx")" -noout -passin pass: >/dev/null 2>&1; then
    t_fail "$HALF PKCS#12 bundle does not open with an empty password"
  fi
}

check_all_files_present() {
  local dir f
  dir=$(cert_dir)
  for f in axon-dev-ca.crt axon-dev-ca.key axongw.local.crt axongw.local.key axongw.local.pfx; do
    t_file "$dir/$f"
  done
}

gen_creates_valid_ca_and_server_cert() {
  t_sandbox
  export TWIN_CERT_DIR_REL=certs
  twin cert gen
  each_half check_generated_cert
}

check_generated_cert() {
  local dir crt out start end start_s end_s days
  dir=$(cert_dir)
  crt="$dir/axongw.local.crt"
  t_eq 0 "$RC" "$HALF gen exit"
  check_all_files_present
  t_no_file "$dir/ca.srl"
  t_no_file "$SB/!tmp/cert-work"
  if [ -n "$(find "$dir" -name '*.srl' 2>/dev/null)" ]; then
    t_fail "$HALF gen left an .srl file in the certificate directory"
  fi
  verify_chain
  out=$("$REAL_OPENSSL" x509 -in "$(ospath "$crt")" -noout -text 2>/dev/null)
  t_match 'DNS:axongw\.local' "$out" "$HALF SAN DNS:axongw.local"
  t_match 'DNS:\*\.axongw\.local' "$out" "$HALF SAN wildcard DNS"
  t_match 'IP Address:127\.0\.0\.1' "$out" "$HALF SAN 127.0.0.1"
  t_match 'IP Address:0:0:0:0:0:0:0:1' "$out" "$HALF SAN ::1"
  t_match 'TLS Web Server Authentication' "$out" "$HALF extendedKeyUsage serverAuth"
  start=$("$REAL_OPENSSL" x509 -in "$(ospath "$crt")" -noout -startdate 2>/dev/null | cut -d= -f2)
  end=$("$REAL_OPENSSL" x509 -in "$(ospath "$crt")" -noout -enddate 2>/dev/null | cut -d= -f2)
  start_s=$(date -u -d "$start" +%s 2>/dev/null || printf '')
  end_s=$(date -u -d "$end" +%s 2>/dev/null || printf '')
  if [ -n "$start_s" ] && [ -n "$end_s" ]; then
    days=$(( (end_s - start_s + 86399) / 86400 ))
    t_true "$HALF server certificate validity ${days} days <= 825" test "$days" -le 825
  else
    if "$REAL_OPENSSL" x509 -in "$(ospath "$crt")" -noout -checkend $((825 * 86400)) >/dev/null 2>&1; then
      t_fail "$HALF server certificate remains valid beyond 825 days"
    fi
  fi
  check_pfx_opens
  if ! is_windows_host; then
    check_mode 600 "$dir/axon-dev-ca.key"
    check_mode 600 "$dir/axongw.local.key"
    check_mode 600 "$dir/axongw.local.pfx"
    check_mode 644 "$dir/axon-dev-ca.crt"
    check_mode 644 "$dir/axongw.local.crt"
  fi
}

record_idem_hashes() {
  local dir f
  dir=$(cert_dir)
  for f in axon-dev-ca.crt axon-dev-ca.key axongw.local.crt axongw.local.key axongw.local.pfx; do
    file_sha "$dir/$f" > "$T_TMP/idem-$HALF-$f.sha"
  done
}

check_idem_unchanged() {
  local dir f
  dir=$(cert_dir)
  t_eq 0 "$RC" "$HALF idempotent rerun exit"
  for f in axon-dev-ca.crt axon-dev-ca.key axongw.local.crt axongw.local.key axongw.local.pfx; do
    t_eq "$(cat "$T_TMP/idem-$HALF-$f.sha")" "$(file_sha "$dir/$f")" "$HALF $f unchanged on rerun"
  done
}

remove_server_files() {
  local dir
  dir=$(cert_dir)
  rm -f "$dir/axongw.local.crt" "$dir/axongw.local.key" "$dir/axongw.local.pfx"
}

check_idem_resigned() {
  local dir
  dir=$(cert_dir)
  t_eq 0 "$RC" "$HALF regenerate missing server files exit"
  t_eq "$(cat "$T_TMP/idem-$HALF-axon-dev-ca.crt.sha")" "$(file_sha "$dir/axon-dev-ca.crt")" \
    "$HALF CA unchanged when server files are missing"
  t_eq "$(cat "$T_TMP/idem-$HALF-axon-dev-ca.key.sha")" "$(file_sha "$dir/axon-dev-ca.key")" \
    "$HALF CA key unchanged when server files are missing"
  check_all_files_present
  verify_chain
  check_pfx_opens
}

check_idem_forced() {
  local dir
  dir=$(cert_dir)
  t_eq 0 "$RC" "$HALF gen --force exit"
  if [ "$(file_sha "$dir/axon-dev-ca.crt")" = "$(cat "$T_TMP/idem-$HALF-axon-dev-ca.crt.sha")" ]; then
    t_fail "$HALF gen --force replaced the CA (hash changed)"
  fi
  check_all_files_present
  verify_chain
  check_pfx_opens
}

gen_is_idempotent_and_preserves_ca() {
  t_sandbox
  export TWIN_CERT_DIR_REL=certs
  twin cert gen
  each_half record_idem_hashes
  twin_continue cert gen
  each_half check_idem_unchanged
  each_half remove_server_files
  twin_continue cert gen
  each_half check_idem_resigned
  twin_continue cert gen --force
  each_half check_idem_forced
}

record_renew_ca_hash() {
  local dir
  dir=$(cert_dir)
  file_sha "$dir/axon-dev-ca.crt" > "$T_TMP/renew-ca-$HALF.sha"
}

replace_with_short_cert() {
  local dir tmp cfg
  dir=$(cert_dir)
  tmp="$T_TMP/renew-work-$HALF"
  rm -rf "$tmp"
  mkdir -p "$tmp"
  cfg="$tmp/server.cnf"
  printf '%s\n' '[req]' 'prompt = no' 'distinguished_name = dn' '[dn]' 'CN = axongw.local' > "$cfg"
  if ! "$REAL_OPENSSL" req -new -newkey rsa:2048 -nodes -config "$(ospath "$cfg")" \
      -keyout "$(ospath "$tmp/axongw.local.key")" -out "$(ospath "$tmp/axongw.local.csr")" >/dev/null 2>&1; then
    t_fail "$HALF could not create the short-lived CSR"
    return
  fi
  if ! "$REAL_OPENSSL" x509 -req -in "$(ospath "$tmp/axongw.local.csr")" \
      -CA "$(ospath "$dir/axon-dev-ca.crt")" -CAkey "$(ospath "$dir/axon-dev-ca.key")" \
      -CAcreateserial -CAserial "$(ospath "$tmp/ca.srl")" \
      -out "$(ospath "$dir/axongw.local.crt")" -days 1 -sha256 >/dev/null 2>&1; then
    t_fail "$HALF could not sign the short-lived certificate"
  fi
}

check_renewed_cert() {
  local dir out
  dir=$(cert_dir)
  t_eq 0 "$RC" "$HALF renewal exit"
  out=$(tr -d '\r' < "$OUT")
  t_match 'server certificate expires within 30 days; re-signing it with the existing CA' "$out" \
    "$HALF renewal message"
  t_match 'compose\.(sh|ps1) restart' "$out" "$HALF renewal stack notice"
  t_eq "$(cat "$T_TMP/renew-ca-$HALF.sha")" "$(file_sha "$dir/axon-dev-ca.crt")" \
    "$HALF CA unchanged on renewal"
  if ! "$REAL_OPENSSL" x509 -in "$(ospath "$dir/axongw.local.crt")" -noout -checkend 2592000 >/dev/null 2>&1; then
    t_fail "$HALF renewed certificate does not remain valid for 30 days"
  fi
  check_all_files_present
  verify_chain
  check_pfx_opens
}

gen_renews_expiring_server_cert() {
  t_sandbox
  export TWIN_CERT_DIR_REL=certs
  twin cert gen
  each_half record_renew_ca_hash
  each_half replace_with_short_cert
  twin_continue cert gen
  each_half check_renewed_cert
}

remove_ca_key() {
  local dir
  dir=$(cert_dir)
  rm -f "$dir/axon-dev-ca.key"
}

record_force_hashes() {
  local dir f
  dir=$(cert_dir)
  for f in axon-dev-ca.crt axon-dev-ca.key axongw.local.crt axongw.local.key axongw.local.pfx; do
    file_sha "$dir/$f" > "$T_TMP/force-$HALF-$f.sha"
  done
}

check_force_failure_unchanged() {
  local dir f
  dir=$(cert_dir)
  t_eq 1 "$RC" "$HALF failed gen --force exit"
  for f in axon-dev-ca.crt axon-dev-ca.key axongw.local.crt axongw.local.key axongw.local.pfx; do
    t_eq "$(cat "$T_TMP/force-$HALF-$f.sha")" "$(file_sha "$dir/$f")" \
      "$HALF $f unchanged after a failed --force"
  done
  t_no_file "$SB/!tmp/cert-work"
  t_no_file "$dir/ca.srl"
}

gen_force_failure_leaves_existing_files() {
  local wrapper
  t_sandbox
  export TWIN_CERT_DIR_REL=certs
  twin cert gen
  each_half record_force_hashes
  wrapper="$T_TMP/failing-openssl"
  {
    printf '#!%s\n' "$BASH"
    printf 'for arg in "$@"; do\n'
    printf '  if [ "$arg" = "x509" ]; then exit 1; fi\n'
    printf 'done\n'
    printf "exec '%s' \"\$@\"\n" "$REAL_OPENSSL"
  } > "$wrapper"
  chmod +x "$wrapper"
  AXON_FAKE_REAL_OPENSSL="$wrapper" twin_continue cert gen --force
  each_half check_force_failure_unchanged
}

gen_refuses_incomplete_ca_without_force() {
  t_sandbox
  export TWIN_CERT_DIR_REL=certs
  twin cert gen
  each_half remove_ca_key
  twin_continue cert gen
  each_half check_incomplete_ca_quiet
  twin_continue cert gen --force
  each_half check_force_recovers
}

check_incomplete_ca_quiet() {
  local log
  if [ "$HALF" = sh ]; then log=$SH_LOG; else log=$PS_LOG; fi
  t_eq 1 "$RC" "$HALF incomplete CA exit"
  t_match 'incomplete CA' "$(tr -d '\r' < "$ERR")" "$HALF incomplete CA stderr"
  t_eq "" "$(cat "$log")" "$HALF incomplete CA no tool calls"
}

check_force_recovers() {
  t_eq 0 "$RC" "$HALF gen --force recovery exit"
  check_all_files_present
  verify_chain
  check_pfx_opens
}

gen_handles_spaces_and_brackets_in_path() {
  t_sandbox
  export TWIN_CERT_DIR_REL=certs
  export TWIN_SANDBOX_TAG='repo [with] space'
  twin cert gen
  each_half check_generated_cert
}

t_case gen_creates_valid_ca_and_server_cert gen_creates_valid_ca_and_server_cert
t_case gen_is_idempotent_and_preserves_ca gen_is_idempotent_and_preserves_ca
t_case gen_renews_expiring_server_cert gen_renews_expiring_server_cert
t_case gen_refuses_incomplete_ca_without_force gen_refuses_incomplete_ca_without_force
t_case gen_force_failure_leaves_existing_files gen_force_failure_leaves_existing_files
t_case gen_handles_spaces_and_brackets_in_path gen_handles_spaces_and_brackets_in_path
t_done
