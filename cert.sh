#!/usr/bin/env bash
set -euo pipefail
umask 077

CERT_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
. "$CERT_ROOT/scripts/lib/common.sh"

CERT_WORK_DIR=""
CERT_OPENSSL=""
CERT_FORCE=0
CERT_PRIVILEGE=""

cert_cleanup() {
  if [ -n "$CERT_WORK_DIR" ] && [ -d "$CERT_WORK_DIR" ]; then
    rm -rf "$CERT_WORK_DIR"
  fi
}
trap cert_cleanup EXIT

cert_show_help() {
  cat <<'EOF'
cert: generate and trust the development TLS certificate for axon.local.

USAGE
  ./cert.sh <command> [options]

COMMANDS
  setup [--force]         Generate the dev CA and server certificate, then trust the CA.
  gen [--force]           Generate the dev CA and axon.local server certificate; renew it when it expires within 30 days.
  trust                   Install the dev CA into the OS root store, replacing an older one.
  help                    Show this help.

OPTIONS
  --force                 gen, setup: replace the CA and server certificate; the new CA must be trusted again.

EXAMPLES
  ./cert.sh setup
  ./cert.sh gen
  ./cert.sh gen --force
  ./cert.sh trust

EXIT CODES
  0  success
  1  missing CA, missing tool or command failure
  2  usage error

MORE
  docs/scripts.md
EOF
}

cert_usage_error() {
  local message=$1
  axon_usage_error './cert.sh' "$message" || true
  exit 2
}

cert_on_windows() {
  case "$(uname -s 2>/dev/null || printf '')" in
    MINGW*|MSYS*|CYGWIN*) return 0 ;;
    *) return 1 ;;
  esac
}

cert_os() {
  if [ -n "${AXON_OS:-}" ]; then
    printf '%s\n' "$AXON_OS"
    return 0
  fi
  local uname_s
  uname_s=$(uname -s 2>/dev/null || printf '')
  case "$uname_s" in
    MINGW*|MSYS*|CYGWIN*) printf 'windows\n' ;;
    Darwin) printf 'macos\n' ;;
    *) printf 'linux\n' ;;
  esac
}

cert_openssl_path() {
  local path=$1
  if cert_on_windows && command -v cygpath >/dev/null 2>&1; then
    cygpath -m "$path"
  else
    printf '%s' "$path"
  fi
}

cert_find_openssl_or_exit() {
  if ! CERT_OPENSSL=$(axon_find_openssl); then
    exit 1
  fi
}

cert_openssl() {
  MSYS_NO_PATHCONV=1 "$CERT_OPENSSL" "$@"
}

cert_ensure_work() {
  if [ -z "$CERT_WORK_DIR" ]; then
    CERT_WORK_DIR="$AXON_TMP_DIR/cert-work"
    rm -rf "$CERT_WORK_DIR"
    mkdir -p "$CERT_WORK_DIR"
  fi
}

cert_write_ca_config() {
  local file=$1
  cat > "$file" <<'EOF'
[req]
prompt = no
distinguished_name = dn
x509_extensions = v3_ca

[dn]
CN = Axon Development CA
O = Axon

[v3_ca]
basicConstraints = critical, CA:TRUE
keyUsage = critical, keyCertSign, cRLSign
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid:always,issuer
EOF
}

cert_write_server_config() {
  local file=$1
  cat > "$file" <<'EOF'
[req]
prompt = no
distinguished_name = dn
req_extensions = v3_req

[dn]
CN = axon.local
O = Axon

[v3_req]
basicConstraints = critical, CA:FALSE
keyUsage = critical, digitalSignature, keyEncipherment
extendedKeyUsage = serverAuth
subjectAltName = DNS:axon.local, DNS:*.axon.local, IP:127.0.0.1, IP:::1
subjectKeyIdentifier = hash
EOF
}

cert_generate_ca_files() {
  local work
  cert_ensure_work
  work=$CERT_WORK_DIR
  cert_write_ca_config "$work/ca.cnf"
  if ! cert_openssl req -x509 -newkey rsa:2048 -nodes -sha256 -days 3650 \
      -config "$(cert_openssl_path "$work/ca.cnf")" \
      -keyout "$(cert_openssl_path "$work/axon-dev-ca.key")" \
      -out "$(cert_openssl_path "$work/axon-dev-ca.crt")"; then
    axon_err "OpenSSL could not create the development CA"
    exit 1
  fi
}

cert_generate_server_files() {
  local ca_crt=$1
  local ca_key=$2
  local work
  cert_ensure_work
  work=$CERT_WORK_DIR
  cert_write_server_config "$work/server.cnf"
  if ! cert_openssl req -new -newkey rsa:2048 -nodes \
      -config "$(cert_openssl_path "$work/server.cnf")" \
      -keyout "$(cert_openssl_path "$work/axon.local.key")" \
      -out "$(cert_openssl_path "$work/axon.local.csr")"; then
    axon_err "OpenSSL could not create the server certificate request"
    exit 1
  fi
  if ! cert_openssl x509 -req \
      -in "$(cert_openssl_path "$work/axon.local.csr")" \
      -CA "$(cert_openssl_path "$ca_crt")" \
      -CAkey "$(cert_openssl_path "$ca_key")" \
      -CAcreateserial -CAserial "$(cert_openssl_path "$work/ca.srl")" \
      -out "$(cert_openssl_path "$work/axon.local.crt")" \
      -days 800 -sha256 \
      -extfile "$(cert_openssl_path "$work/server.cnf")" -extensions v3_req; then
    axon_err "OpenSSL could not sign the server certificate"
    exit 1
  fi
  if ! printf '\n' | cert_openssl pkcs12 -export \
      -inkey "$(cert_openssl_path "$work/axon.local.key")" \
      -in "$(cert_openssl_path "$work/axon.local.crt")" \
      -certfile "$(cert_openssl_path "$ca_crt")" \
      -out "$(cert_openssl_path "$work/axon.local.pfx")" \
      -passout stdin; then
    axon_err "OpenSSL could not create the PKCS#12 bundle"
    exit 1
  fi
}

cert_publish_ca() {
  local dir=$1
  local work=$CERT_WORK_DIR
  mkdir -p "$dir"
  cp "$work/axon-dev-ca.key" "$dir/axon-dev-ca.key"
  cp "$work/axon-dev-ca.crt" "$dir/axon-dev-ca.crt"
  if ! cert_on_windows; then
    chmod 600 "$dir/axon-dev-ca.key"
    chmod 644 "$dir/axon-dev-ca.crt"
  fi
}

cert_publish_server() {
  local dir=$1
  local work=$CERT_WORK_DIR
  mkdir -p "$dir"
  cp "$work/axon.local.key" "$dir/axon.local.key"
  cp "$work/axon.local.crt" "$dir/axon.local.crt"
  cp "$work/axon.local.pfx" "$dir/axon.local.pfx"
  if ! cert_on_windows; then
    chmod 600 "$dir/axon.local.key"
    chmod 600 "$dir/axon.local.pfx"
    chmod 644 "$dir/axon.local.crt"
  fi
}

cert_gen() {
  local force=$1
  local dir ca_crt ca_key have_ca_crt=0 have_ca_key=0
  dir=$(axon_cert_dir)
  ca_crt="$dir/axon-dev-ca.crt"
  ca_key="$dir/axon-dev-ca.key"
  if [ "$force" = 1 ]; then
    cert_find_openssl_or_exit
    cert_generate_ca_files
    cert_generate_server_files "$CERT_WORK_DIR/axon-dev-ca.crt" "$CERT_WORK_DIR/axon-dev-ca.key"
    cert_publish_ca "$dir"
    cert_publish_server "$dir"
    return 0
  fi
  if [ -f "$ca_crt" ]; then
    have_ca_crt=1
  fi
  if [ -f "$ca_key" ]; then
    have_ca_key=1
  fi
  if [ "$have_ca_crt" != "$have_ca_key" ]; then
    axon_err "incomplete CA in $dir; pass --force to regenerate"
    exit 1
  fi
  if [ "$have_ca_crt" = 1 ]; then
    if [ -f "$dir/axon.local.crt" ] && [ -f "$dir/axon.local.key" ] && [ -f "$dir/axon.local.pfx" ]; then
      cert_find_openssl_or_exit
      if cert_openssl x509 -checkend 2592000 -noout -in "$(cert_openssl_path "$dir/axon.local.crt")" >/dev/null 2>&1; then
        printf 'certificates already exist in %s; pass --force to regenerate\n' "$dir"
        return 0
      fi
      printf 'server certificate expires within 30 days; re-signing it with the existing CA\n'
      cert_generate_server_files "$ca_crt" "$ca_key"
      cert_publish_server "$dir"
      printf 'restart the running stack to pick up the new certificate: ./compose.sh restart\n'
      return 0
    fi
    cert_find_openssl_or_exit
    cert_generate_server_files "$ca_crt" "$ca_key"
    cert_publish_server "$dir"
    return 0
  fi
  cert_find_openssl_or_exit
  cert_generate_ca_files
  cert_generate_server_files "$CERT_WORK_DIR/axon-dev-ca.crt" "$CERT_WORK_DIR/axon-dev-ca.key"
  cert_publish_ca "$dir"
  cert_publish_server "$dir"
}

cert_run_privileged() {
  if [ -n "$CERT_PRIVILEGE" ]; then
    $CERT_PRIVILEGE "$@"
  else
    "$@"
  fi
}

cert_privilege() {
  if [ "${AXON_SUDO+x}" = x ]; then
    printf '%s\n' "$AXON_SUDO"
    return 0
  fi
  local uid
  uid=$(id -u 2>/dev/null || printf '')
  if [ "$uid" = "0" ]; then
    printf '\n'
    return 0
  fi
  printf 'sudo\n'
}

cert_trust_windows() {
  local ca=$1
  local win_ca=$ca
  if command -v cygpath >/dev/null 2>&1; then
    win_ca=$(cygpath -w "$ca")
  fi
  MSYS_NO_PATHCONV=1 certutil -delstore Root "Axon Development CA" >/dev/null 2>&1 || true
  if ! MSYS_NO_PATHCONV=1 certutil -addstore Root "$win_ca"; then
    axon_err "certutil could not add the CA to the Root store; run this from an elevated (Administrator) terminal"
    return 1
  fi
}

cert_trust_linux() {
  local ca=$1
  local home=${HOME:-}
  local nssdir dbarg
  CERT_PRIVILEGE=$(cert_privilege)
  if command -v update-ca-certificates >/dev/null 2>&1; then
    if ! cert_run_privileged install -m 0644 "$ca" /usr/local/share/ca-certificates/axon-dev-ca.crt; then
      axon_err "could not install the CA certificate into /usr/local/share/ca-certificates"
      return 1
    fi
    if ! cert_run_privileged update-ca-certificates; then
      axon_err "update-ca-certificates failed"
      return 1
    fi
  elif command -v trust >/dev/null 2>&1; then
    if ! cert_run_privileged trust anchor --store "$ca"; then
      axon_err "trust anchor --store failed"
      return 1
    fi
  else
    axon_err "neither update-ca-certificates nor trust was found"
    return 1
  fi
  nssdir="$home/.pki/nssdb"
  dbarg="sql:$nssdir"
  if command -v certutil >/dev/null 2>&1; then
    mkdir -p "$nssdir"
    if [ ! -f "$nssdir/cert9.db" ]; then
      if ! certutil -d "$dbarg" -N --empty-password; then
        axon_err "certutil could not create the NSS database in $nssdir"
        return 1
      fi
    fi
    certutil -d "$dbarg" -D -n "Axon Development CA" >/dev/null 2>&1 || true
    if ! certutil -d "$dbarg" -A -t "C,," -n "Axon Development CA" -i "$ca"; then
      axon_err "certutil could not add the CA to the NSS database in $nssdir"
      return 1
    fi
  else
    printf 'NSS certutil not found; Chrome on Linux reads its own NSS database.\n'
    printf 'Install libnss3-tools (Debian/Ubuntu) or nss-tools (Fedora), then run:\n'
    printf '  certutil -d "sql:%s" -A -t "C,," -n "Axon Development CA" -i "%s"\n' "$nssdir" "$ca"
    printf 'Firefox profiles with their own NSS store are covered in docs/scripts.md.\n'
  fi
}

cert_trust_macos() {
  local ca=$1
  CERT_PRIVILEGE=$(cert_privilege)
  cert_run_privileged security delete-certificate -c "Axon Development CA" /Library/Keychains/System.keychain >/dev/null 2>&1 || true
  if ! cert_run_privileged security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain "$ca"; then
    axon_err "security add-trusted-cert failed"
    return 1
  fi
}

cert_print_hosts() {
  printf 'Add these entries to your hosts file (cert does not modify it):\n'
  printf '  127.0.0.1 axon.local\n'
  printf '  ::1 axon.local\n'
}

cert_trust() {
  local dir ca os
  dir=$(axon_cert_dir)
  ca="$dir/axon-dev-ca.crt"
  if [ ! -f "$ca" ]; then
    axon_err "CA certificate not found: $ca; run './cert.sh gen' first"
    exit 1
  fi
  os=$(cert_os)
  case "$os" in
    windows)
      cert_trust_windows "$ca" || exit 1
      ;;
    linux)
      cert_trust_linux "$ca" || exit 1
      ;;
    macos)
      cert_trust_macos "$ca" || exit 1
      ;;
    *)
      axon_err "unsupported platform '$os'"
      exit 1
      ;;
  esac
  cert_print_hosts
}

cert_parse_gen_or_setup() {
  local command=$1
  shift
  local arg
  CERT_FORCE=0
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      --force)
        CERT_FORCE=1
        ;;
      -*)
        cert_usage_error "unknown option '$arg' for $command"
        ;;
      *)
        cert_usage_error "unexpected argument '$arg'"
        ;;
    esac
  done
}

cert_parse_trust() {
  local arg
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      -*)
        cert_usage_error "unknown option '$arg' for trust"
        ;;
      *)
        cert_usage_error "unexpected argument '$arg'"
        ;;
    esac
  done
}

cert_main() {
  local command=${1-}
  if [ $# -eq 0 ] || [ -z "$command" ]; then
    cert_show_help
    return 0
  fi
  shift
  case "$command" in
    help|-h|--help)
      cert_show_help
      ;;
    gen)
      cert_parse_gen_or_setup gen "$@"
      cert_gen "$CERT_FORCE"
      ;;
    setup)
      cert_parse_gen_or_setup setup "$@"
      cert_gen "$CERT_FORCE"
      cert_trust
      ;;
    trust)
      cert_parse_trust "$@"
      cert_trust
      ;;
    *)
      cert_usage_error "unknown command '$command'"
      ;;
  esac
}

cert_main "$@"
