#!/usr/bin/env bash
# Tests for the cert operator script: CLI, help, guards and OS trust twins.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

CERT_SYSBIN="$T_TMP/cert-sysbin"
cert_sysbin() {
  if [ ! -d "$CERT_SYSBIN" ]; then
    twin_sysbin "$CERT_SYSBIN" dirname cat mkdir cp rm chmod uname cygpath tr sed head cut
  fi
  printf '%s' "$CERT_SYSBIN"
}

new_fake_bin() {
  local d="$T_TMP/bin-$1"
  rm -rf "$d"
  mkdir -p "$d"
  printf '%s' "$d"
}

seed_ca() {
  local rel=${1:-docker/shared/nginx/certs}
  mkdir -p "$SEED/$rel"
  printf 'dummy-ca\n' > "$SEED/$rel/axon-dev-ca.crt"
}

seed_all_certs() {
  local rel=${1:-docker/shared/nginx/certs}
  mkdir -p "$SEED/$rel"
  printf 'dummy-ca\n' > "$SEED/$rel/axon-dev-ca.crt"
  printf 'dummy-ca-key\n' > "$SEED/$rel/axon-dev-ca.key"
  printf 'dummy-server\n' > "$SEED/$rel/axon.local.crt"
  printf 'dummy-server-key\n' > "$SEED/$rel/axon.local.key"
  printf 'dummy-pfx\n' > "$SEED/$rel/axon.local.pfx"
}

half_log() {
  if [ "$HALF" = sh ]; then
    printf '%s' "$SH_LOG"
  else
    printf '%s' "$PS_LOG"
  fi
}

norm_log() {
  twin_norm_log "$(half_log)" "$SB" | tr '\\' '/'
}

check_help_sections() {
  local out num prev sec
  out=$(tr -d '\r' < "$OUT")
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

check_help_alignment() {
  local columns
  columns=$(tr -d '\r' < "$OUT" | awk '
    /^[A-Z]/ { section = $0; next }
    section != "COMMANDS" && section != "OPTIONS" { next }
    match($0, /[^ ]  +[^ ]/) { print RSTART + RLENGTH - 1; next }
    match($0, /^ +[^ ]/) && RLENGTH > 3 { print RLENGTH }
  ' | sort -u)
  t_eq 27 "$columns" "$HALF help (${a:-no command}): descriptions share one column"
}

help_everywhere() {
  local a ps_norm sh_norm
  t_sandbox
  for a in help -h --help ''; do
    if [ -n "$a" ]; then
      twin cert "$a"
    else
      twin cert
    fi
    each_half check_help_sections
    each_half check_help_alignment
    if [ "$HAVE_PWSH" = 1 ]; then
      ps_norm=$(sed -e 's#\./cert\.ps1#./cert.sh#g' -e 's#-Force#--force#g' "$PS_OUT" | tr -s ' ' | tr -d '\r')
      sh_norm=$(tr -s ' ' < "$SH_OUT" | tr -d '\r')
      t_eq "$sh_norm" "$ps_norm" "PowerShell help matches bash (${a:-no command})"
    fi
  done
}

usage_error_request() {
  local label=$1
  shift
  twin cert "$@"
  each_half check_usage_error
}

check_usage_error() {
  local expected_script="./cert.sh"
  if [ "$HALF" = ps ]; then
    expected_script="./cert.ps1"
  fi
  t_eq 2 "$RC" "$HALF $label: exit"
  t_match "Run '$expected_script help' for usage\." "$(tr -d '\r' < "$ERR")" "$HALF $label: usage hint"
  t_eq "" "$(cat "$(half_log)")" "$HALF $label: no tool calls"
}

usage_errors() {
  local sysbin bin
  t_sandbox
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin usage)
  twin_fake "$bin" sudo
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_SUDO=sudo
  usage_error_request "bogus" bogus
  usage_error_request "--force alone" --force
  usage_error_request "gen extra" gen extra
  usage_error_request "gen --bogus" gen --bogus
  usage_error_request "setup extra" setup extra
  usage_error_request "trust --force" trust --force
  usage_error_request "trust extra" trust extra
}

trust_missing_ca_refuses() {
  local sysbin bin
  t_sandbox
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin missing-ca)
  twin_fake "$bin" sudo
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=windows TWIN_AXON_SUDO=sudo
  twin cert trust
  each_half check_trust_missing_ca
}

check_trust_missing_ca() {
  t_eq 1 "$RC" "$HALF trust missing CA exit"
  t_match "CA certificate not found.*gen" "$(tr -d '\r' < "$ERR")" "$HALF trust missing CA stderr"
  t_eq "" "$(cat "$(half_log)")" "$HALF trust missing CA no tool calls"
}

trust_windows_calls_certutil() {
  local sysbin bin d
  t_sandbox
  seed_ca
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin trust-win)
  twin_fake "$bin" certutil
  d=$(new_fake_bin trust-win-fake)
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=windows TWIN_AXON_SUDO=sudo
  AXON_FAKE_DIR="$d" twin cert trust
  each_half check_windows_trust_ok

  printf '1' > "$d/certutil.delstore.exit"
  AXON_FAKE_DIR="$d" twin_continue cert trust
  each_half check_windows_trust_ok

  printf '1' > "$d/certutil.addstore.exit"
  AXON_FAKE_DIR="$d" twin_continue cert trust
  each_half check_windows_trust_add_fails
}

check_windows_trust_ok() {
  local expected
  t_eq 0 "$RC" "$HALF windows trust exit"
  expected=$(printf '%s\n%s' \
    $'certutil\t-delstore\tRoot\tAxon Development CA' \
    $'certutil\t-addstore\tRoot\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt')
  t_eq "$expected" "$(norm_log)" "$HALF windows trust log"
  t_match '127\.0\.0\.1 axon\.local' "$(tr -d '\r' < "$OUT")" "$HALF windows trust hosts reminder"
}

check_windows_trust_add_fails() {
  local expected
  t_eq 1 "$RC" "$HALF windows trust addstore failure exit"
  expected=$(printf '%s\n%s' \
    $'certutil\t-delstore\tRoot\tAxon Development CA' \
    $'certutil\t-addstore\tRoot\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt')
  t_eq "$expected" "$(norm_log)" "$HALF windows trust addstore failure log"
  t_match "Administrator" "$(tr -d '\r' < "$ERR")" "$HALF windows trust elevated hint"
  t_match "elevated" "$(tr -d '\r' < "$ERR")" "$HALF windows trust elevated hint text"
}

trust_linux_debian_with_and_without_nss() {
  local sysbin bin n
  t_sandbox
  seed_ca
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin linux-deb-nss)
  for n in sudo update-ca-certificates certutil; do
    twin_fake "$bin" "$n"
  done
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=linux TWIN_AXON_SUDO=sudo
  twin cert trust
  each_half check_linux_deb_with_nss

  t_sandbox
  seed_ca
  bin=$(new_fake_bin linux-deb-no-nss)
  for n in sudo update-ca-certificates; do
    twin_fake "$bin" "$n"
  done
  export TWIN_PATH="$bin:$sysbin"
  twin cert trust
  each_half check_linux_deb_without_nss
}

check_linux_deb_with_nss() {
  local expected
  t_eq 0 "$RC" "$HALF linux debian with NSS exit"
  expected=$(printf '%s\n%s\n%s\n%s\n%s' \
    $'sudo\tinstall\t-m\t0644\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt\t/usr/local/share/ca-certificates/axon-dev-ca.crt' \
    $'sudo\tupdate-ca-certificates' \
    $'certutil\t-d\tsql:<HOME>/.pki/nssdb\t-N\t--empty-password' \
    $'certutil\t-d\tsql:<HOME>/.pki/nssdb\t-D\t-n\tAxon Development CA' \
    $'certutil\t-d\tsql:<HOME>/.pki/nssdb\t-A\t-t\tC,,\t-n\tAxon Development CA\t-i\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt')
  t_eq "$expected" "$(norm_log)" "$HALF linux debian with NSS log"
  t_true "$HALF sandbox NSS database directory created" test -d "$T_TMP/home-$HALF/.pki/nssdb"
  # Only the database path: the sandbox itself may lie under the real home, as on a Windows runner.
  t_not_contains "sql:$HOME/.pki" "$(cat "$(half_log)")" "$HALF NSS calls do not use the real home"
}

check_linux_deb_without_nss() {
  local out
  t_eq 0 "$RC" "$HALF linux debian without NSS exit"
  t_eq "$(printf '%s\n%s' \
    $'sudo\tinstall\t-m\t0644\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt\t/usr/local/share/ca-certificates/axon-dev-ca.crt' \
    $'sudo\tupdate-ca-certificates')" \
    "$(norm_log)" "$HALF linux debian without NSS log"
  out=$(tr -d '\r' < "$OUT")
  t_match 'certutil -d "sql:.*" -A -t "C,," -n "Axon Development CA" -i ".*"' "$out" "$HALF manual NSS certutil command"
  t_match 'libnss3-tools' "$out" "$HALF NSS package hint Debian"
  t_match 'nss-tools' "$out" "$HALF NSS package hint Fedora"
}

trust_linux_p11kit() {
  local sysbin bin n
  t_sandbox
  seed_ca
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin linux-p11)
  for n in sudo trust; do
    twin_fake "$bin" "$n"
  done
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=linux TWIN_AXON_SUDO=sudo
  twin cert trust
  each_half check_linux_p11kit
}

check_linux_p11kit() {
  t_eq 0 "$RC" "$HALF linux p11-kit exit"
  t_eq $'sudo\ttrust\tanchor\t--store\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt' \
    "$(norm_log)" "$HALF linux p11-kit log"
}

trust_linux_no_system_tool() {
  local sysbin bin
  t_sandbox
  seed_ca
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin linux-none)
  twin_fake "$bin" sudo
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=linux TWIN_AXON_SUDO=sudo
  twin cert trust
  each_half check_linux_no_system_tool
}

check_linux_no_system_tool() {
  t_eq 1 "$RC" "$HALF linux missing system trust tool exit"
  t_match "neither update-ca-certificates nor trust was found" \
    "$(tr -d '\r' < "$ERR")" "$HALF linux missing system trust tool stderr"
  t_eq "" "$(cat "$(half_log)")" "$HALF linux missing system trust tool log"
}

trust_linux_root_skips_sudo() {
  local sysbin bin fd n
  t_sandbox
  seed_ca
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin linux-root0)
  for n in id install update-ca-certificates; do
    twin_fake "$bin" "$n"
  done
  fd=$(new_fake_bin linux-root0-fake)
  printf '0\n' > "$fd/id.stdout"
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=linux AXON_FAKE_DIR="$fd"
  unset TWIN_AXON_SUDO
  twin cert trust
  each_half check_linux_root_log

  t_sandbox
  seed_ca
  bin=$(new_fake_bin linux-root1000)
  for n in id sudo install update-ca-certificates; do
    twin_fake "$bin" "$n"
  done
  fd=$(new_fake_bin linux-root1000-fake)
  printf '1000\n' > "$fd/id.stdout"
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=linux AXON_FAKE_DIR="$fd"
  unset TWIN_AXON_SUDO
  twin cert trust
  each_half check_linux_sudo_log
}

check_linux_root_log() {
  local expected
  t_eq 0 "$RC" "$HALF linux root exit"
  expected=$(printf '%s\n%s\n%s' \
    $'id\t-u' \
    $'install\t-m\t0644\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt\t/usr/local/share/ca-certificates/axon-dev-ca.crt' \
    $'update-ca-certificates')
  t_eq "$expected" "$(norm_log)" "$HALF linux root skips sudo"
}

check_linux_sudo_log() {
  local expected
  t_eq 0 "$RC" "$HALF linux non-root exit"
  expected=$(printf '%s\n%s\n%s' \
    $'id\t-u' \
    $'sudo\tinstall\t-m\t0644\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt\t/usr/local/share/ca-certificates/axon-dev-ca.crt' \
    $'sudo\tupdate-ca-certificates')
  t_eq "$expected" "$(norm_log)" "$HALF linux non-root uses sudo"
}

trust_linux_missing_id_uses_sudo() {
  local sysbin bin n
  t_sandbox
  seed_ca
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin linux-no-id)
  for n in sudo update-ca-certificates; do
    twin_fake "$bin" "$n"
  done
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=linux
  unset TWIN_AXON_SUDO
  twin cert trust
  each_half check_linux_missing_id_sudo_log
}

check_linux_missing_id_sudo_log() {
  local expected
  t_eq 0 "$RC" "$HALF linux missing id exit"
  expected=$(printf '%s\n%s' \
    $'sudo\tinstall\t-m\t0644\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt\t/usr/local/share/ca-certificates/axon-dev-ca.crt' \
    $'sudo\tupdate-ca-certificates')
  t_eq "$expected" "$(norm_log)" "$HALF linux missing id falls back to sudo"
}

trust_macos_calls_security() {
  local sysbin bin n
  t_sandbox
  seed_ca
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin macos)
  for n in sudo security; do
    twin_fake "$bin" "$n"
  done
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=macos TWIN_AXON_SUDO=sudo
  twin cert trust
  each_half check_macos_trust
}

check_macos_trust() {
  local expected
  t_eq 0 "$RC" "$HALF macos trust exit"
  expected=$(printf '%s\n%s' \
    $'sudo\tsecurity\tdelete-certificate\t-c\tAxon Development CA\t/Library/Keychains/System.keychain' \
    $'sudo\tsecurity\tadd-trusted-cert\t-d\t-r\ttrustRoot\t-k\t/Library/Keychains/System.keychain\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt')
  t_eq "$expected" "$(norm_log)" "$HALF macos trust log"
}

trust_macos_delete_failure_is_quiet() {
  local sysbin bin d
  t_sandbox
  seed_ca
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin macos-quiet)
  twin_fake "$bin" id
  twin_fake "$bin" security
  d=$(new_fake_bin macos-quiet-fake)
  printf '0\n' > "$d/id.stdout"
  printf 'The specified item could not be found.\n' > "$d/security.delete-certificate.stderr"
  printf '1' > "$d/security.delete-certificate.exit"
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=macos AXON_FAKE_DIR="$d"
  unset TWIN_AXON_SUDO
  twin cert trust
  each_half check_macos_delete_quiet
}

check_macos_delete_quiet() {
  t_eq 0 "$RC" "$HALF macos delete failure exit"
  t_eq "" "$(tr -d '\r' < "$ERR")" "$HALF macos delete failure stderr is quiet"
  t_match '127\.0\.0\.1 axon\.local' "$(tr -d '\r' < "$OUT")" "$HALF macos delete failure hosts reminder"
}

gen_all_present_checks_expiry_only() {
  local sysbin bin
  t_sandbox
  seed_all_certs
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin gen-present)
  twin_fake "$bin" openssl
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_SUDO=sudo
  twin cert gen
  each_half check_gen_all_present
}

check_gen_all_present() {
  local out
  t_eq 0 "$RC" "$HALF gen all present exit"
  out=$(tr -d '\r' < "$OUT")
  t_match 'certificates already exist in ' "$out" "$HALF gen all present message"
  t_match 'pass (--force|-Force) to regenerate' "$out" "$HALF gen all present force hint"
  t_eq $'openssl\tx509\t-checkend\t2592000\t-noout\t-in\t<root>/docker/shared/nginx/certs/axon.local.crt' \
    "$(norm_log)" "$HALF gen all present log"
  t_no_file "$SB/!tmp/cert-work"
}

setup_runs_gen_then_trust() {
  local sysbin bin n
  t_sandbox
  seed_all_certs
  sysbin=$(cert_sysbin)
  bin=$(new_fake_bin setup)
  for n in openssl certutil sudo; do
    twin_fake "$bin" "$n"
  done
  export TWIN_PATH="$bin:$sysbin" TWIN_AXON_OS=windows TWIN_AXON_SUDO=sudo
  twin cert setup
  each_half check_setup_gen_then_trust
}

check_setup_gen_then_trust() {
  local expected
  t_eq 0 "$RC" "$HALF setup exit"
  expected=$(printf '%s\n%s\n%s' \
    $'openssl\tx509\t-checkend\t2592000\t-noout\t-in\t<root>/docker/shared/nginx/certs/axon.local.crt' \
    $'certutil\t-delstore\tRoot\tAxon Development CA' \
    $'certutil\t-addstore\tRoot\t<root>/docker/shared/nginx/certs/axon-dev-ca.crt')
  t_eq "$expected" "$(norm_log)" "$HALF setup gen then trust log"
  t_match '127\.0\.0\.1 axon\.local' "$(tr -d '\r' < "$OUT")" "$HALF setup hosts reminder"
}

t_case help_everywhere help_everywhere
t_case usage_errors usage_errors
t_case trust_missing_ca_refuses trust_missing_ca_refuses
t_case trust_windows_calls_certutil trust_windows_calls_certutil
t_case trust_linux_debian_with_and_without_nss trust_linux_debian_with_and_without_nss
t_case trust_linux_p11kit trust_linux_p11kit
t_case trust_linux_no_system_tool trust_linux_no_system_tool
t_case trust_linux_root_skips_sudo trust_linux_root_skips_sudo
t_case trust_linux_missing_id_uses_sudo trust_linux_missing_id_uses_sudo
t_case trust_macos_calls_security trust_macos_calls_security
t_case trust_macos_delete_failure_is_quiet trust_macos_delete_failure_is_quiet
t_case gen_all_present_checks_expiry_only gen_all_present_checks_expiry_only
t_case setup_runs_gen_then_trust setup_runs_gen_then_trust
t_done
