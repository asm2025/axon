#!/usr/bin/env bash
printf 'HOME=%s\n' "$HOME"
printf 'AXON_OPENSSL=%s\n' "${AXON_OPENSSL-}"
printf 'AXON_CERT_DIR=%s\n' "${AXON_CERT_DIR-}"
printf 'AXON_OS=%s\n' "${AXON_OS-}"
printf 'AXON_SUDO=%s\n' "${AXON_SUDO-}"
if [ "${AXON_SUDO+x}" = x ]; then
  printf 'AXON_SUDO_SET=yes\n'
else
  printf 'AXON_SUDO_SET=no\n'
fi
if command -v certutil >/dev/null 2>&1; then
  printf 'CERTUTIL_FOUND=yes\n'
  certutil -probe
else
  printf 'CERTUTIL_FOUND=no\n'
fi
