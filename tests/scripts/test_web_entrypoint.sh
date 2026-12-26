#!/usr/bin/env bash
# Tests for docker/web/30-axon-web.sh, run with POSIX sh.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

ENTRYPOINT="$REPO/docker/web/30-axon-web.sh"

run_entrypoint() {
  local api_url=$1 web_env=$2 idp_origin=$3
  local dir rc=0
  dir=$(mktemp -d "$T_TMP/web.XXXXXX")
  mkdir -p "$dir/html" "$dir/etc" "$dir/conf.d"
  printf 'connect-src @AXON_WEB_CONNECT_SRC@;\n' > "$dir/etc/web.conf.template"

  W_ROOT="$dir/html"
  W_CONF="$dir/conf.d/default.conf"
  W_ERR="$dir/err"
  W_OUT="$dir/out"

  (
    export AXON_WEB_ROOT="$W_ROOT"
    export AXON_WEB_TEMPLATE="$dir/etc/web.conf.template"
    export AXON_WEB_CONF="$W_CONF"
    if [ -n "$api_url" ]; then
      export AXON_WEB_API_BASE_URL="$api_url"
    else
      unset AXON_WEB_API_BASE_URL
    fi
    if [ -n "$web_env" ]; then
      export AXON_WEB_ENV="$web_env"
    else
      unset AXON_WEB_ENV
    fi
    if [ -n "$idp_origin" ]; then
      export AXON_WEB_IDP_ORIGIN="$idp_origin"
    else
      unset AXON_WEB_IDP_ORIGIN
    fi
    sh "$ENTRYPOINT"
  ) > "$W_OUT" 2> "$W_ERR" || rc=$?
  W_RC=$rc
}

assert_no_files() {
  t_no_file "$W_ROOT/config.json"
  t_no_file "$W_CONF"
}

qa_plain_url() {
  run_entrypoint "https://api.example.com" "qa" ""
  t_eq 0 "$W_RC" "exit code"
  t_eq '{"API_BASE_URL":"https://api.example.com","ENV":"qa"}' "$(cat "$W_ROOT/config.json")" "config.json"
  t_eq "connect-src 'self' https://api.example.com;" "$(cat "$W_CONF")" "csp connect-src"
}

qa_trailing_slash_trimmed() {
  run_entrypoint "https://api.example.com/" "qa" ""
  t_eq 0 "$W_RC" "exit code"
  t_eq '{"API_BASE_URL":"https://api.example.com","ENV":"qa"}' "$(cat "$W_ROOT/config.json")" "config.json"
  t_eq "connect-src 'self' https://api.example.com;" "$(cat "$W_CONF")" "csp connect-src"
}

production_path_kept_in_json_only() {
  run_entrypoint "https://example.com/axon/" "production" ""
  t_eq 0 "$W_RC" "exit code"
  t_eq '{"API_BASE_URL":"https://example.com/axon","ENV":"production"}' "$(cat "$W_ROOT/config.json")" "config.json"
  t_eq "connect-src 'self' https://example.com;" "$(cat "$W_CONF")" "csp connect-src"
}

development_with_idp_origin() {
  run_entrypoint "https://axongw.local:44410" "development" "https://axongw.local:44400"
  t_eq 0 "$W_RC" "exit code"
  t_eq '{"API_BASE_URL":"https://axongw.local:44410","ENV":"development"}' "$(cat "$W_ROOT/config.json")" "config.json"
  t_eq "connect-src 'self' https://axongw.local:44410 https://axongw.local:44400;" "$(cat "$W_CONF")" "csp connect-src"
}

idp_url_with_path_reduced_to_origin() {
  run_entrypoint "https://api.example.com" "qa" "https://id.example.com/realms/axon"
  t_eq 0 "$W_RC" "exit code"
  t_eq '{"API_BASE_URL":"https://api.example.com","ENV":"qa"}' "$(cat "$W_ROOT/config.json")" "config.json"
  t_eq "connect-src 'self' https://api.example.com https://id.example.com;" "$(cat "$W_CONF")" "csp connect-src"
}

empty_api_url_refused() {
  run_entrypoint "" "qa" ""
  t_eq 1 "$W_RC" "exit code"
  t_match "AXON_WEB_API_BASE_URL" "$(cat "$W_ERR")" "stderr names AXON_WEB_API_BASE_URL"
  assert_no_files
}

api_url_injection_refused() {
  run_entrypoint 'https://a.example.com";x' "qa" ""
  t_eq 1 "$W_RC" "exit code"
  t_match "AXON_WEB_API_BASE_URL" "$(cat "$W_ERR")" "stderr names AXON_WEB_API_BASE_URL"
  assert_no_files
}

api_url_ftp_refused() {
  run_entrypoint "ftp://a.example.com" "qa" ""
  t_eq 1 "$W_RC" "exit code"
  t_match "AXON_WEB_API_BASE_URL" "$(cat "$W_ERR")" "stderr names AXON_WEB_API_BASE_URL"
  assert_no_files
}

invalid_env_refused() {
  run_entrypoint "https://api.example.com" "staging" ""
  t_eq 1 "$W_RC" "exit code"
  t_match "AXON_WEB_ENV" "$(cat "$W_ERR")" "stderr names AXON_WEB_ENV"
  assert_no_files
}

idp_origin_injection_refused() {
  run_entrypoint "https://api.example.com" "qa" "https://id.example.com; script-src *"
  t_eq 1 "$W_RC" "exit code"
  t_match "AXON_WEB_IDP_ORIGIN" "$(cat "$W_ERR")" "stderr names AXON_WEB_IDP_ORIGIN"
  assert_no_files
}

t_case qa_plain_url qa_plain_url
t_case qa_trailing_slash_trimmed qa_trailing_slash_trimmed
t_case production_path_kept_in_json_only production_path_kept_in_json_only
t_case development_with_idp_origin development_with_idp_origin
t_case idp_url_with_path_reduced_to_origin idp_url_with_path_reduced_to_origin
t_case empty_api_url_refused empty_api_url_refused
t_case api_url_injection_refused api_url_injection_refused
t_case api_url_ftp_refused api_url_ftp_refused
t_case invalid_env_refused invalid_env_refused
t_case idp_origin_injection_refused idp_origin_injection_refused
t_done
