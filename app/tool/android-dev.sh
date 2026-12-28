#!/usr/bin/env bash
# Prepare a Google APIs emulator for the development flavor: hosts entry, writable system and the
# dev CA in the user trust store.
set -euo pipefail

usage() {
  cat <<'USAGE'
usage: app/tool/android-dev.sh [--serial <emulator-serial>]

Prepares a Google APIs Android emulator (API 29 to 35) started with -writable-system for the
development flavor: adds 10.0.2.2 axongw.local to /system/etc/hosts, installs the dev CA in the
user trust store and verifies both. Refuses non-emulator serials.

Supported: Google APIs images (without Google Play) of API 29 to 35, started with
`emulator -avd <name> -writable-system`. Tested on Google APIs API 35.
USAGE
}

fail() {
  printf 'error: %s\n' "$1" >&2
  exit 1
}

serial=""
while [ $# -gt 0 ]; do
  case "$1" in
    --serial)
      [ $# -ge 2 ] || fail "--serial needs a value"
      serial=$2
      shift 2
      ;;
    --serial=*)
      serial=${1#--serial=}
      shift
      ;;
    -h|--help|help)
      usage
      exit 0
      ;;
    *)
      fail "unknown argument '$1' (try --help)"
      ;;
  esac
done

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
ca="$root/docker/shared/nginx/certs/axon-dev-ca.crt"
[ -f "$ca" ] || fail "missing $ca; run ./cert.sh gen"

command -v adb >/dev/null 2>&1 || fail "adb is not on PATH"

emulator_devices() {
  adb devices 2>/dev/null | awk 'NR > 1 && $2 == "device" && $1 ~ /^emulator-/ { print $1 }'
}

if [ -z "$serial" ]; then
  devices=$(emulator_devices)
  count=$(printf '%s\n' "$devices" | sed '/^$/d' | wc -l | tr -d ' ')
  if [ "$count" -eq 0 ]; then
    fail "no running emulator; start one with emulator -avd <name> -writable-system"
  fi
  if [ "$count" -gt 1 ]; then
    fail "more than one emulator is running; pass --serial <serial>"
  fi
  serial=$(printf '%s\n' "$devices" | sed '/^$/d' | head -1)
fi

case "$serial" in
  emulator-*) ;;
  *) fail "refusing serial '$serial': only emulator-* serials are allowed (never a phone)" ;;
esac

adb_s() {
  adb -s "$serial" "$@"
}

native_path() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -w "$1"
  else
    printf '%s' "$1"
  fi
}

root_out=$(adb_s root 2>&1 || true)
printf '%s\n' "$root_out" | grep -qi 'cannot run as root' && fail "adb root refused; use a Google APIs image without Google Play"
wait_boot() {
  adb_s wait-for-device >/dev/null 2>&1 || true
  i=0
  while [ "$(adb_s shell getprop sys.boot_completed 2>/dev/null | tr -d '\r\n')" != "1" ]; do
    i=$((i + 1))
    [ "$i" -lt 180 ] || fail "emulator did not finish booting"
    sleep 1
  done
}

remount_out=$(adb_s remount 2>&1 || true)
case "$(printf '%s' "$remount_out" | tr 'A-Z' 'a-z')" in
  *reboot*)
    adb_s reboot >/dev/null 2>&1 || true
    wait_boot
    adb_s root >/dev/null 2>&1 || true
    remount_out=$(adb_s remount 2>&1 || true)
    ;;
esac

avd_name=$(adb_s emu avd name 2>/dev/null | head -1 | tr -d '\r\n' || true)
[ -n "$avd_name" ] || avd_name="<name>"
if ! adb_s shell 'touch /system/etc/.axon-write-probe 2>/dev/null && rm /system/etc/.axon-write-probe' >/dev/null 2>&1; then
  fail "system is read-only; start the emulator with: emulator -avd $avd_name -writable-system"
fi

if ! adb_s shell "grep -q 'axongw.local' /system/etc/hosts" >/dev/null 2>&1; then
  adb_s shell "echo '10.0.2.2 axongw.local' >> /system/etc/hosts" >/dev/null
fi

hash=$(openssl x509 -subject_hash_old -noout -in "$(native_path "$ca")" | tr -d '\r\n')
[ -n "$hash" ] || fail "cannot compute the dev CA hash"
adb_s push "$(native_path "$ca")" /data/local/tmp/axon-dev-ca.crt >/dev/null
adb_s shell "mkdir -p /data/misc/user/0/cacerts-added && cp /data/local/tmp/axon-dev-ca.crt /data/misc/user/0/cacerts-added/$hash.0 && chown system:system /data/misc/user/0/cacerts-added/$hash.0 && chmod 644 /data/misc/user/0/cacerts-added/$hash.0 && restorecon /data/misc/user/0/cacerts-added/$hash.0 2>/dev/null || true; rm -f /data/local/tmp/axon-dev-ca.crt" >/dev/null
adb_s shell "test -f /data/misc/user/0/cacerts-added/$hash.0" >/dev/null 2>&1 || fail "could not install the dev CA in the user trust store"

resolved=""
i=0
while [ "$i" -lt 60 ]; do
  resolved=$(adb_s shell "ping -c 1 -W 2 axongw.local 2>/dev/null | head -1" 2>/dev/null | tr -d '\r\n' || true)
  case "$resolved" in
    *10.0.2.2*) break ;;
  esac
  i=$((i + 1))
  sleep 1
done
case "$resolved" in
  *10.0.2.2*) ;;
  *) fail "axongw.local did not resolve to 10.0.2.2 on the emulator" ;;
esac

printf 'prepared %s: 10.0.2.2 axongw.local, dev CA installed as %s.0 in the user trust store\n' "$serial" "$hash"
printf 'hosts line: '
adb_s shell "grep 'axongw.local' /system/etc/hosts" | tr -d '\r'
printf 'CA file: /data/misc/user/0/cacerts-added/%s.0\n' "$hash"
