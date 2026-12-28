#!/usr/bin/env bash
# Check that an Android release APK contains the TLS verifier classes and no dev trust config.
set -euo pipefail

usage() {
  cat <<'USAGE'
usage: app/tool/check-android-release.sh [--allow-dev-trust] <apk>

Fails when the APK has a networkSecurityConfig attribute, the network_security_config resource,
or lacks org.rustls.platformverifier.CertificateVerifier or io.github.asm2025.axon.AxonTlsInit.
--allow-dev-trust skips the first two checks (for the development flavor's release build).
Finds the Android SDK through ANDROID_HOME.
USAGE
}

fail() {
  printf 'error: %s\n' "$1" >&2
  exit 1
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
  case "$manifest" in
    *networkSecurityConfig*)
      fail "the manifest declares networkSecurityConfig; release APKs (qa/production) must not carry dev trust"
      ;;
  esac
  resources=$("$aapt2" dump resources "$apk") || fail "aapt2 could not read the APK resources"
  case "$resources" in
    *[![:space:]]*) ;;
    *) fail "aapt2 returned empty APK resources" ;;
  esac
  case "$resources" in
    *xml/network_security_config*)
      fail "the APK contains xml/network_security_config; release APKs (qa/production) must not carry dev trust"
      ;;
  esac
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
