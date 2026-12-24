#!/bin/sh
set -eu

WEB_ROOT=${AXON_WEB_ROOT:-/usr/share/nginx/html}
WEB_TEMPLATE=${AXON_WEB_TEMPLATE:-/etc/axon-web/web.conf.template}
WEB_CONF=${AXON_WEB_CONF:-/etc/nginx/conf.d/default.conf}

nl='
'

fail() {
  printf 'error: %s\n' "$1" >&2
  exit 1
}

validate_url() {
  var_name=$1
  value=$2
  case "$value" in
    *"$nl"*)
      fail "$var_name must not contain newlines"
      ;;
  esac
  if ! printf '%s\n' "$value" | grep -Eq '^https?://([A-Za-z0-9.-]+|\[[0-9A-Fa-f:]+\])(:[0-9]+)?(/[A-Za-z0-9._~/-]*)?$'; then
    fail "$var_name must be an http:// or https:// URL"
  fi
}

strip_trailing_slashes() {
  value=$1
  scheme=${value%%://*}
  rest=${value#*://}
  while :; do
    case "$rest" in
      */) rest=${rest%/} ;;
      *) break ;;
    esac
  done
  printf '%s://%s' "$scheme" "$rest"
}

extract_origin() {
  value=$1
  scheme=${value%%://*}
  rest=${value#*://}
  authority=${rest%%/*}
  printf '%s://%s' "$scheme" "$authority"
}

api_url=${AXON_WEB_API_BASE_URL-}
web_env=${AXON_WEB_ENV-}
idp_url=${AXON_WEB_IDP_ORIGIN-}

if [ -z "$api_url" ]; then
  fail "AXON_WEB_API_BASE_URL is required"
fi
validate_url AXON_WEB_API_BASE_URL "$api_url"

case "$web_env" in
  development|qa|production)
    ;;
  *)
    fail "AXON_WEB_ENV must be development, qa or production"
    ;;
esac

if [ -n "$idp_url" ]; then
  validate_url AXON_WEB_IDP_ORIGIN "$idp_url"
fi

api_base_url=$(strip_trailing_slashes "$api_url")
api_origin=$(extract_origin "$api_base_url")
connect_src="'self' $api_origin"

if [ -n "$idp_url" ]; then
  idp_origin=$(extract_origin "$idp_url")
  if [ "$idp_origin" != "$api_origin" ]; then
    connect_src="$connect_src $idp_origin"
  fi
fi

printf '{"API_BASE_URL":"%s","ENV":"%s"}\n' "$api_base_url" "$web_env" > "$WEB_ROOT/config.json"
sed "s|@AXON_WEB_CONNECT_SRC@|${connect_src}|g" "$WEB_TEMPLATE" > "$WEB_CONF"
