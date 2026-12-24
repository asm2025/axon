#!/usr/bin/env bash
# Tests for the compose operator script, run through the twin runner.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

seed_base_compose() {
  mkdir -p "$SEED/docker"
  : > "$SEED/docker/docker-compose.yml"
  : > "$SEED/docker/docker-compose.development.yml"
}

seed_compose_files() {
  seed_base_compose
  : > "$SEED/docker/docker-compose.qa.yml"
  : > "$SEED/docker/docker-compose.production.yml"
}

half_log() {
  if [ "$HALF" = sh ]; then
    printf '%s' "$SH_LOG"
  else
    printf '%s' "$PS_LOG"
  fi
}

log_compose_line() {
  local env=$1
  shift
  printf 'docker\tcompose\t-p\taxon\t-f\tdocker/docker-compose.yml\t-f\tdocker/docker-compose.%s.yml' "$env"
  local a
  for a in "$@"; do
    printf '\t%s' "$a"
  done
}

inspect_log_line() {
  printf 'docker\tinspect\t--type\tcontainer\t--format\t{{index .Config.Labels "axon.env"}}\taxon-postgres'
}

check_cmd_ok() {
  t_eq 0 "$RC" "$HALF $label: exit"
  t_eq "" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout"
  t_eq "$expected_log" "$(cat "$(half_log)")" "$HALF $label: docker log"
}

help_everywhere() {
  local a ps_norm sh_norm
  t_sandbox
  for a in help -h --help ''; do
    if [ -n "$a" ]; then
      twin compose "$a"
    else
      twin compose
    fi
    each_half check_help_sections
    each_half check_help_alignment
    if [ "$HAVE_PWSH" = 1 ]; then
      ps_norm=$(sed -e 's#\./compose\.ps1#./compose.sh#g' \
                    -e 's#-App#--app#g' \
                    -e 's#-Volumes#--volumes#g' \
                    -e 's#-Force#--force#g' "$PS_OUT" | tr -s ' ' | tr -d '\r')
      sh_norm=$(tr -s ' ' < "$SH_OUT" | tr -d '\r')
      t_eq "$sh_norm" "$ps_norm" "PowerShell help matches bash (${a:-no command})"
    fi
  done
}

# Every description in COMMANDS and OPTIONS starts in the same column, in each half.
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

usage_error_request() {
  local label=$1
  shift
  twin compose "$@"
  each_half check_usage_error
}

check_usage_error() {
  local expected_script="./compose.sh"
  if [ "$HALF" = ps ]; then
    expected_script="./compose.ps1"
  fi
  t_eq 2 "$RC" "$HALF $label: exit"
  t_match "Run '$expected_script help' for usage\." "$(tr -d '\r' < "$ERR")" "$HALF $label: usage hint"
  t_eq "" "$(cat "$(half_log)")" "$HALF $label: no tool calls"
}

usage_errors() {
  t_sandbox
  seed_compose_files
  usage_error_request "bogus" bogus
  usage_error_request "--app alone" --app
  usage_error_request "--volumes alone" --volumes
  usage_error_request "--force alone" --force
  usage_error_request "up staging" up staging
  usage_error_request "up development extra" up development extra
  usage_error_request "up qa --app" up qa --app
  usage_error_request "up production --app" up production --app
  usage_error_request "down development --force" down development --force
  usage_error_request "down development --app" down development --app
  usage_error_request "restart qa --force" restart qa --force
  usage_error_request "ps development extra" ps development extra
  usage_error_request "logs staging" logs staging
  usage_error_request "logs development axon-postgres extra" logs development axon-postgres extra
  usage_error_request "logs development --app" logs development --app
  usage_error_request "config development --volumes" config development --volumes
  usage_error_request "build qa --app" build qa --app
}

missing_overlay_refuses() {
  t_sandbox
  seed_base_compose
  twin compose up qa
  label="up qa missing overlay"
  each_half check_missing_overlay
}

check_missing_overlay() {
  t_eq 1 "$RC" "$HALF $label: exit"
  t_match "compose file not found" "$(tr -d '\r' < "$ERR")" "$HALF $label: stderr"
  t_eq "" "$(cat "$(half_log)")" "$HALF $label: no tool calls"
}

up_default_and_app() {
  t_sandbox
  seed_compose_files

  label="up default"
  twin compose up
  expected_log=$(inspect_then_compose_log development up -d --wait)
  each_half check_cmd_ok

  label="up development"
  twin compose up development
  expected_log=$(inspect_then_compose_log development up -d --wait)
  each_half check_cmd_ok

  label="up --app"
  twin compose up --app
  expected_log=$(inspect_then_compose_log development --profile app up -d --wait)
  each_half check_cmd_ok

  label="up development --app"
  twin compose up development --app
  expected_log=$(inspect_then_compose_log development --profile app up -d --wait)
  each_half check_cmd_ok

  label="up --app development"
  twin compose up --app development
  expected_log=$(inspect_then_compose_log development --profile app up -d --wait)
  each_half check_cmd_ok

  label="up qa"
  twin compose up qa
  expected_log=$(inspect_then_compose_log qa up -d --wait --no-build)
  each_half check_cmd_ok

  label="up production"
  twin compose up production
  expected_log=$(inspect_then_compose_log production up -d --wait --no-build)
  each_half check_cmd_ok
}

dev_commands_include_app_profile() {
  t_sandbox
  seed_compose_files

  label="down default"
  twin compose down
  expected_log=$(inspect_then_compose_log development --profile app down)
  each_half check_cmd_ok

  label="restart"
  twin compose restart
  expected_log=$(inspect_then_compose_log development --profile app restart)
  each_half check_cmd_ok

  label="ps"
  twin compose ps
  expected_log=$(log_compose_line development --profile app ps)
  each_half check_cmd_ok

  label="logs"
  twin compose logs
  expected_log=$(log_compose_line development --profile app logs -f)
  each_half check_cmd_ok

  label="logs service"
  twin compose logs development axon-postgres
  expected_log=$(log_compose_line development --profile app logs -f axon-postgres)
  each_half check_cmd_ok

  label="config"
  twin compose config
  expected_log=$(log_compose_line development --profile app config --no-env-resolution)
  each_half check_cmd_ok

  label="build"
  twin compose build
  expected_log=$(log_compose_line development --profile app build)
  each_half check_cmd_ok
}

qa_and_prod_omit_app_profile() {
  t_sandbox
  seed_compose_files

  label="down qa"
  twin compose down qa
  expected_log=$(inspect_then_compose_log qa down)
  each_half check_cmd_ok

  label="restart qa"
  twin compose restart qa
  expected_log=$(inspect_then_compose_log qa restart)
  each_half check_cmd_ok

  label="ps production"
  twin compose ps production
  expected_log=$(log_compose_line production ps)
  each_half check_cmd_ok

  label="logs qa axon-api"
  twin compose logs qa axon-api
  expected_log=$(log_compose_line qa logs -f axon-api)
  each_half check_cmd_ok

  label="config production"
  twin compose config production
  expected_log=$(log_compose_line production config --no-env-resolution)
  each_half check_cmd_ok

  label="build qa"
  twin compose build qa
  expected_log=$(log_compose_line qa build)
  each_half check_cmd_ok
}

propagates_docker_exit_code() {
  local d
  d="$T_TMP/fake-compose-exit"
  mkdir -p "$d"
  printf '17' > "$d/docker.compose.exit"
  t_sandbox
  seed_compose_files
  label="ps development exit 17"
  AXON_FAKE_DIR="$d" twin compose ps development
  each_half check_compose_exit17
}

check_compose_exit17() {
  t_eq 17 "$RC" "$HALF $label: exit"
  t_eq "" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout"
}

ps_output_reaches_stdout() {
  local d
  d="$T_TMP/fake-compose-output"
  mkdir -p "$d"
  printf 'NAME axon-postgres\n' > "$d/docker.compose.stdout"
  t_sandbox
  seed_compose_files

  label="ps output"
  AXON_FAKE_DIR="$d" twin compose ps
  each_half check_compose_stdout

  label="logs output"
  AXON_FAKE_DIR="$d" twin compose logs development
  each_half check_compose_stdout

  label="config output"
  AXON_FAKE_DIR="$d" twin compose config
  each_half check_compose_stdout
}

check_compose_stdout() {
  t_eq 0 "$RC" "$HALF $label: exit"
  t_eq "NAME axon-postgres" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout passthrough"
}

sets_axon_env_over_ambient() {
  local spy="$REPO/tests/scripts/fixtures/spy-docker-env.sh"
  t_sandbox
  seed_compose_files
  label="ambient AXON_ENV overridden"
  TWIN_AXON_ENV=production AXON_FAKE_REAL_DOCKER="$spy" twin compose ps development
  each_half check_ambient_env_override
}

check_ambient_env_override() {
  t_eq 0 "$RC" "$HALF $label: exit"
  t_match '^AXON_ENV=development$' "$(tr -d '\r' < "$OUT")" "$HALF $label: AXON_ENV"
}

check_down_volumes_success() {
  t_eq 0 "$RC" "$HALF $label: exit"
  t_eq "" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout"
  t_eq "$expected_log" "$(cat "$(half_log)")" "$HALF $label: docker log"
}

check_down_refused_before_compose() {
  t_eq 1 "$RC" "$HALF $label: exit"
  t_eq "" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout"
  t_eq "$expected_log" "$(cat "$(half_log)")" "$HALF $label: docker log"
  t_match "confirmation did not match" "$(tr -d '\r' < "$ERR")" "$HALF $label: stderr"
}

inspect_then_compose_log() {
  local env=$1
  shift
  printf '%s\n%s' "$(inspect_log_line)" "$(log_compose_line "$env" "$@")"
}

down_volumes_dev_and_qa() {
  t_sandbox
  seed_compose_files

  label="dev empty stdin"
  expected_log=$(inspect_log_line)
  TWIN_STDIN='' twin compose down development --volumes
  each_half check_down_refused_before_compose

  label="dev wrong text"
  expected_log=$(inspect_log_line)
  TWIN_STDIN=$'wrong\n' twin compose down development --volumes
  each_half check_down_refused_before_compose

  label="dev confirmation"
  expected_log=$(inspect_then_compose_log development --profile app down --volumes)
  TWIN_STDIN=$'development\n' twin compose down development --volumes
  each_half check_down_volumes_success

  label="dev --force"
  expected_log=$(inspect_then_compose_log development --profile app down --volumes)
  TWIN_STDIN='' twin compose down development --volumes --force
  each_half check_down_volumes_success

  label="dev flipped flags --force"
  expected_log=$(inspect_then_compose_log development --profile app down --volumes)
  TWIN_STDIN='' twin compose down --volumes --force development
  each_half check_down_volumes_success

  label="qa --force"
  expected_log=$(inspect_then_compose_log qa down --volumes)
  TWIN_STDIN='' twin compose down qa --volumes --force
  each_half check_down_volumes_success
}

down_volumes_production_rules() {
  t_sandbox
  seed_compose_files

  label="production without --force"
  expected_log=""
  TWIN_STDIN=$'production\n' twin compose down production --volumes
  each_half check_down_production_needs_force

  label="production --force empty stdin"
  expected_log=$(inspect_log_line)
  TWIN_STDIN='' twin compose down production --volumes --force
  each_half check_down_refused_before_compose

  label="production --force wrong text"
  expected_log=$(inspect_log_line)
  TWIN_STDIN=$'development\n' twin compose down production --volumes --force
  each_half check_down_refused_before_compose

  label="production --force confirmed"
  expected_log=$(inspect_then_compose_log production down --volumes)
  TWIN_STDIN=$'production\n' twin compose down production --volumes --force
  each_half check_down_volumes_success
}

check_down_production_needs_force() {
  t_eq 1 "$RC" "$HALF $label: exit"
  t_eq "" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout"
  t_eq "$expected_log" "$(cat "$(half_log)")" "$HALF $label: no docker calls"
  t_match "refusing to remove production volumes without" "$(tr -d '\r' < "$ERR")" "$HALF $label: stderr"
}

down_volumes_refuses_other_env_pg() {
  local d
  d="$T_TMP/fake-pg-env-compose"
  mkdir -p "$d"
  t_sandbox
  seed_compose_files

  label="pg owned by qa vs development"
  printf 'qa\n' > "$d/docker.inspect.stdout"
  expected_log=$(inspect_log_line)
  TWIN_STDIN='' AXON_FAKE_DIR="$d" twin compose down development --volumes --force
  owner=qa expected_env=development each_half check_pg_other_env

  label="pg owned by development vs production"
  printf 'development\n' > "$d/docker.inspect.stdout"
  expected_log=$(inspect_log_line)
  TWIN_STDIN=$'production\n' AXON_FAKE_DIR="$d" twin compose down production --volumes --force
  owner=development expected_env=production each_half check_pg_other_env

  label="pg absent"
  rm -f "$d/docker.inspect.stdout"
  printf '1' > "$d/docker.inspect.exit"
  expected_log=$(inspect_then_compose_log development --profile app down --volumes)
  TWIN_STDIN='' AXON_FAKE_DIR="$d" twin compose down development --volumes --force
  each_half check_down_volumes_success
}

check_pg_other_env() {
  t_eq 1 "$RC" "$HALF $label: exit"
  t_eq "" "$(tr -d '\r' < "$OUT")" "$HALF $label: stdout"
  t_eq "$expected_log" "$(cat "$(half_log)")" "$HALF $label: inspect only"
  t_match "axon-postgres belongs to '$owner', not '$expected_env'" "$(tr -d '\r' < "$ERR")" "$HALF $label: stderr"
}

# up, down and restart act on the containers, whose names every environment shares, so each
# refuses when axon-postgres belongs to another environment; read-only commands do not ask.
state_commands_refuse_other_env_pg() {
  local d
  d="$T_TMP/fake-pg-env-state"
  mkdir -p "$d"
  printf 'qa\n' > "$d/docker.inspect.stdout"
  t_sandbox
  seed_compose_files
  expected_log=$(inspect_log_line)

  label="up vs qa postgres"
  AXON_FAKE_DIR="$d" twin compose up
  owner=qa expected_env=development each_half check_pg_other_env

  label="up --app vs qa postgres"
  AXON_FAKE_DIR="$d" twin compose up --app
  owner=qa expected_env=development each_half check_pg_other_env

  label="down vs qa postgres"
  AXON_FAKE_DIR="$d" twin compose down
  owner=qa expected_env=development each_half check_pg_other_env

  label="restart vs qa postgres"
  AXON_FAKE_DIR="$d" twin compose restart development
  owner=qa expected_env=development each_half check_pg_other_env

  label="down production vs qa postgres"
  AXON_FAKE_DIR="$d" twin compose down production
  owner=qa expected_env=production each_half check_pg_other_env

  label="ps is not guarded"
  expected_log=$(log_compose_line development --profile app ps)
  AXON_FAKE_DIR="$d" twin compose ps
  each_half check_compose_ran

  label="up qa vs qa postgres"
  expected_log=$(inspect_then_compose_log qa up -d --wait --no-build)
  AXON_FAKE_DIR="$d" twin compose up qa
  each_half check_compose_ran
}

check_compose_ran() {
  t_eq 0 "$RC" "$HALF $label: exit"
  t_eq "$expected_log" "$(cat "$(half_log)")" "$HALF $label: docker log"
}

# The environment check never lets docker read the confirmation piped to the script.
inspect_never_reads_confirmation() {
  local spy="$REPO/tests/scripts/fixtures/stdin-eater-docker.sh"
  t_sandbox
  seed_compose_files
  label="inspect with a stdin-reading docker"
  expected_log=$(inspect_then_compose_log development --profile app down --volumes)
  TWIN_STDIN=$'development\n' AXON_FAKE_REAL_DOCKER="$spy" twin compose down development --volumes
  each_half check_compose_ran
}

seed_version_and_git() {
  local dir=$1
  mkdir -p "$dir/backend" "$dir/docs"
  cat > "$dir/backend/Cargo.toml" <<'EOF'
[workspace]
resolver = "3"

[workspace.package]
version = "9.8.7"
EOF
  printf 'hello\n' > "$dir/backend/app.rs"
  printf 'doc\n' > "$dir/docs/note.md"
  (
    cd "$dir"
    git init -q
    git add backend docs
    git -c user.name=axon-test -c user.email=axon-test@example.com -c commit.gpgsign=false commit -q -m init
  )
}

build_exports_version_and_sha() {
  local spy="$REPO/tests/scripts/fixtures/spy-docker-env.sh"
  local sha
  t_sandbox
  seed_compose_files
  seed_version_and_git "$SEED"
  sha=$( ( cd "$SEED" && git rev-parse HEAD ) | cut -c1-12 )

  label="clean checkout"
  EXPECTED_VERSION=9.8.7
  EXPECTED_SHA="$sha"
  AXON_FAKE_REAL_DOCKER="$spy" twin compose build qa
  each_half check_build_env

  label="tracked backend change"
  t_sandbox
  seed_compose_files
  seed_version_and_git "$SEED"
  sha=$( ( cd "$SEED" && git rev-parse HEAD ) | cut -c1-12 )
  printf 'changed\n' >> "$SEED/backend/app.rs"
  EXPECTED_VERSION=9.8.7
  EXPECTED_SHA="${sha}-dirty"
  AXON_FAKE_REAL_DOCKER="$spy" twin compose build qa
  each_half check_build_env

  label="untracked backend file"
  t_sandbox
  seed_compose_files
  seed_version_and_git "$SEED"
  sha=$( ( cd "$SEED" && git rev-parse HEAD ) | cut -c1-12 )
  printf 'new\n' > "$SEED/backend/untracked.rs"
  EXPECTED_VERSION=9.8.7
  EXPECTED_SHA="${sha}-dirty"
  AXON_FAKE_REAL_DOCKER="$spy" twin compose build qa
  each_half check_build_env

  label="docs-only change stays clean"
  t_sandbox
  seed_compose_files
  seed_version_and_git "$SEED"
  sha=$( ( cd "$SEED" && git rev-parse HEAD ) | cut -c1-12 )
  printf 'doc edit\n' >> "$SEED/docs/note.md"
  EXPECTED_VERSION=9.8.7
  EXPECTED_SHA="$sha"
  AXON_FAKE_REAL_DOCKER="$spy" twin compose build qa
  each_half check_build_env

  label="no git directory"
  t_sandbox
  seed_compose_files
  seed_version_and_git "$SEED"
  rm -rf "$SEED/.git"
  EXPECTED_VERSION=9.8.7
  EXPECTED_SHA=unknown
  AXON_FAKE_REAL_DOCKER="$spy" twin compose build qa
  each_half check_build_env

  label="missing backend/Cargo.toml"
  t_sandbox
  seed_compose_files
  seed_version_and_git "$SEED"
  sha=$( ( cd "$SEED" && git rev-parse HEAD ) | cut -c1-12 )
  rm -f "$SEED/backend/Cargo.toml"
  EXPECTED_VERSION=unversioned
  EXPECTED_SHA="${sha}-dirty"
  AXON_FAKE_REAL_DOCKER="$spy" twin compose build qa
  each_half check_build_env
}

check_build_env() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF $label: exit"
  t_match "^AXON_VERSION=${EXPECTED_VERSION}\$" "$out" "$HALF $label: AXON_VERSION"
  t_match "^AXON_GIT_SHA=${EXPECTED_SHA}\$" "$out" "$HALF $label: AXON_GIT_SHA"
}

build_is_dirty_when_git_status_fails() {
  local spy="$REPO/tests/scripts/fixtures/spy-docker-env.sh"
  local sha
  t_sandbox
  seed_compose_files
  seed_version_and_git "$SEED"
  sha=$( ( cd "$SEED" && git rev-parse HEAD ) | cut -c1-12 )
  printf 'changed\n' >> "$SEED/backend/app.rs"
  # HEAD still resolves with a corrupt index, but status cannot say what changed.
  printf 'garbage' > "$SEED/.git/index"

  label="unreadable index"
  EXPECTED_VERSION=9.8.7
  EXPECTED_SHA="${sha}-dirty"
  AXON_FAKE_REAL_DOCKER="$spy" twin compose build qa
  each_half check_build_env
}

build_restores_the_callers_variables() {
  local spy="$REPO/tests/scripts/fixtures/spy-docker-env.sh"
  local sha
  t_sandbox
  seed_compose_files
  seed_version_and_git "$SEED"
  sha=$( ( cd "$SEED" && git rev-parse HEAD ) | cut -c1-12 )

  label="caller values restored"
  EXPECTED_BUILD_VERSION=9.8.7
  EXPECTED_BUILD_SHA="$sha"
  EXPECTED_AFTER_VERSION=caller-ver
  EXPECTED_AFTER_SHA=caller-sha
  TWIN_ENV_AXON_VERSION=caller-ver TWIN_ENV_AXON_GIT_SHA=caller-sha \
    AXON_FAKE_REAL_DOCKER="$spy" twin tests/scripts/fixtures/build-restore
  each_half check_build_restore

  label="unset caller values stay unset"
  EXPECTED_BUILD_VERSION=9.8.7
  EXPECTED_BUILD_SHA="$sha"
  EXPECTED_AFTER_VERSION=__UNSET__
  EXPECTED_AFTER_SHA=__UNSET__
  AXON_FAKE_REAL_DOCKER="$spy" twin tests/scripts/fixtures/build-restore
  each_half check_build_restore
}

check_build_restore() {
  local out
  out=$(tr -d '\r' < "$OUT")
  t_eq 0 "$RC" "$HALF $label: exit"
  t_match "^AXON_VERSION=${EXPECTED_BUILD_VERSION}\$" "$out" "$HALF $label: build AXON_VERSION"
  t_match "^AXON_GIT_SHA=${EXPECTED_BUILD_SHA}\$" "$out" "$HALF $label: build AXON_GIT_SHA"
  t_match "^AFTER_VERSION=${EXPECTED_AFTER_VERSION}\$" "$out" "$HALF $label: after AXON_VERSION"
  t_match "^AFTER_SHA=${EXPECTED_AFTER_SHA}\$" "$out" "$HALF $label: after AXON_GIT_SHA"
}

t_case help_everywhere help_everywhere
t_case usage_errors usage_errors
t_case missing_overlay_refuses missing_overlay_refuses
t_case up_default_and_app up_default_and_app
t_case dev_commands_include_app_profile dev_commands_include_app_profile
t_case qa_and_prod_omit_app_profile qa_and_prod_omit_app_profile
t_case propagates_docker_exit_code propagates_docker_exit_code
t_case ps_output_reaches_stdout ps_output_reaches_stdout
t_case sets_axon_env_over_ambient sets_axon_env_over_ambient
t_case down_volumes_dev_and_qa down_volumes_dev_and_qa
t_case down_volumes_production_rules down_volumes_production_rules
t_case down_volumes_refuses_other_env_pg down_volumes_refuses_other_env_pg
t_case state_commands_refuse_other_env_pg state_commands_refuse_other_env_pg
t_case inspect_never_reads_confirmation inspect_never_reads_confirmation
t_case build_exports_version_and_sha build_exports_version_and_sha
t_case build_is_dirty_when_git_status_fails build_is_dirty_when_git_status_fails
t_case build_restores_the_callers_variables build_restores_the_callers_variables
t_done
