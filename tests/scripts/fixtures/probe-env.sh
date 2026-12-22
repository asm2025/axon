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
printf 'ADMIN_DATABASE_URL=%s\n' "${ADMIN_DATABASE_URL-}"
printf 'PGPASSWORD=%s\n' "${PGPASSWORD-}"
printf 'DATABASE_URL=%s\n' "${DATABASE_URL-}"
printf 'AXON_HOSTS_FILE=%s\n' "${AXON_HOSTS_FILE-}"
printf 'AXON_DOCTOR_ONLY=%s\n' "${AXON_DOCTOR_ONLY-}"
printf 'AXON_DOCTOR_OFFLINE=%s\n' "${AXON_DOCTOR_OFFLINE-}"
printf 'AXON_DOCTOR_ANY=%s\n' "${AXON_DOCTOR_ANY-}"
printf 'AXON_SERVER_IMAGE=%s\n' "${AXON_SERVER_IMAGE-}"
printf 'AXON_WEB_IMAGE=%s\n' "${AXON_WEB_IMAGE-}"
printf 'AXON__SERVER__PUBLIC_URL=%s\n' "${AXON__SERVER__PUBLIC_URL-}"
printf 'AXON__AUTH__OIDC__ISSUER=%s\n' "${AXON__AUTH__OIDC__ISSUER-}"
printf 'AXON_WEB_API_BASE_URL=%s\n' "${AXON_WEB_API_BASE_URL-}"
if command -v certutil >/dev/null 2>&1; then
  printf 'CERTUTIL_FOUND=yes\n'
  certutil -probe
else
  printf 'CERTUTIL_FOUND=no\n'
fi
