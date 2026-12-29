#!/usr/bin/env bash
# Check that an Android release APK contains the TLS verifier classes and trusts only system CAs.
set -euo pipefail

usage() {
  cat <<'USAGE'
usage: app/tool/check-android-release.sh [--allow-dev-trust] <apk>

Fails when the APK's network security config is missing, trusts anything but the system CAs or has
debug-overrides, or when the APK lacks org.rustls.platformverifier.CertificateVerifier or
io.github.asm2025.axon.AxonTlsInit.
--allow-dev-trust skips the network config checks (for the development flavor's release build).
Finds the Android SDK through ANDROID_HOME.
USAGE
}

fail() {
  printf 'error: %s\n' "$1" >&2
  exit 1
}

# Fail when a compiled network config trusts anything but the system CAs.
check_network_config() {
  local file=$1 config
  config=$("$aapt2" dump xmltree --file "$file" "$apk") || fail "aapt2 could not read the network config $file"
  case "$config" in
    *[![:space:]]*) ;;
    *) fail "aapt2 returned an empty network config $file" ;;
  esac
  case "$config" in
    *"E: debug-overrides"*)
      fail "the network config $file has debug-overrides; release APKs (qa/production) must not carry dev trust"
      ;;
  esac
  if printf '%s\n' "$config" | grep '^[[:space:]]*A: src=' | grep -Fv 'A: src="system"' > /dev/null; then
    fail "the network config $file has a non-system trust anchor; release APKs (qa/production) must not carry dev trust"
  fi
}

allow_dev_trust=false
apk=""
while [ $# -gt 0 ]; do
  case "$1" in
    --allow-dev-trust)
      allow_dev_trust=true
      shift
      ;;
    -h|--help|help)
      usage
      exit 0
      ;;
    -*)
      fail "unknown option '$1' (try --help)"
      ;;
    *)
      [ -z "$apk" ] || fail "only one APK may be given"
      apk=$1
      shift
      ;;
  esac
done

[ -n "$apk" ] || fail "an APK path is required"
[ -f "$apk" ] || fail "APK not found: $apk"
[ -n "${ANDROID_HOME:-}" ] || fail "ANDROID_HOME is not set"
ANDROID_HOME=$(printf '%s' "$ANDROID_HOME" | tr '\\' '/')
[ -d "$ANDROID_HOME" ] || fail "ANDROID_HOME does not exist: $ANDROID_HOME"

aapt2=""
for candidate in "$ANDROID_HOME"/build-tools/*/aapt2 "$ANDROID_HOME"/build-tools/*/aapt2.exe; do
  if [ -f "$candidate" ]; then
    aapt2=$candidate
  fi
done
[ -n "$aapt2" ] || fail "aapt2 not found under $ANDROID_HOME/build-tools"

apkanalyzer=""
for candidate in \
  "$ANDROID_HOME/cmdline-tools/latest/bin/apkanalyzer" \
  "$ANDROID_HOME/cmdline-tools/latest/bin/apkanalyzer.bat" \
  "$ANDROID_HOME"/cmdline-tools/*/bin/apkanalyzer.bat \
  "$ANDROID_HOME"/cmdline-tools/*/bin/apkanalyzer \
  "$ANDROID_HOME/tools/bin/apkanalyzer.bat" \
  "$ANDROID_HOME/tools/bin/apkanalyzer"; do
  if [ -f "$candidate" ]; then
    apkanalyzer=$candidate
    break
  fi
done
[ -n "$apkanalyzer" ] || fail "apkanalyzer not found under $ANDROID_HOME"

if [ "$allow_dev_trust" = false ]; then
  manifest=$("$aapt2" dump xmltree --file AndroidManifest.xml "$apk") || fail "aapt2 could not read the APK manifest"
  case "$manifest" in
    *[![:space:]]*) ;;
    *) fail "aapt2 returned an empty APK manifest" ;;
  esac
  config_id=$(printf '%s\n' "$manifest" |
    sed -n 's/.*networkSecurityConfig([^)]*)=@\(0x[0-9a-fA-F]*\).*/\1/p')
  [ -n "$config_id" ] ||
    fail "the manifest has no networkSecurityConfig; without the TLS verifier's, Android blocks revocation lists"
  resources=$("$aapt2" dump resources "$apk") || fail "aapt2 could not read the APK resources"
  case "$resources" in
    *[![:space:]]*) ;;
    *) fail "aapt2 returned empty APK resources" ;;
  esac
  # Resource shrinking renames the files, and one resource can have a file per configuration.
  config_files=$(printf '%s\n' "$resources" | awk -v id="$config_id" '
    $1 == "resource" { on = ($2 == id); next }
    $1 == "type" { on = 0; next }
    on && match($0, /\(file\) [^ ]+/) { print substr($0, RSTART + 7, RLENGTH - 7) }
  ')
  [ -n "$config_files" ] || fail "the network config $config_id has no file in the APK resources"
  while IFS= read -r config_file; do
    check_network_config "$config_file"
  done <<EOF_FILES
$config_files
EOF_FILES
fi

dex=$("$apkanalyzer" dex packages --defined-only "$apk") ||
  fail "apkanalyzer could not read the APK dex packages"
case "$dex" in
  *org.rustls.platformverifier.CertificateVerifier*) ;;
  *) fail "org.rustls.platformverifier.CertificateVerifier is missing from the APK dex (R8 keep rule missing?)" ;;
esac
case "$dex" in
  *io.github.asm2025.axon.AxonTlsInit*) ;;
  *) fail "io.github.asm2025.axon.AxonTlsInit is missing from the APK dex (R8 keep rule missing?)" ;;
esac

printf 'ok: %s has the TLS verifier classes and no forbidden dev trust\n' "$apk"
