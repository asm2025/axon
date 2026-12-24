#!/usr/bin/env bash
set -euo pipefail

COMPOSE_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
. "$COMPOSE_DIR/scripts/lib/common.sh"

compose_show_help() {
  cat <<'EOF'
compose: run Docker Compose for one environment (base file plus one overlay).

USAGE
  ./compose.sh <command> [env] [options]

COMMANDS
  up [env] [--app]        Start the stack in the background and wait until healthy; qa and production use existing images only.
  down [env] [--volumes] [--force]
                          Stop and remove the stack's containers (and volumes with --volumes).
  restart [env]           Restart running containers of the stack.
  ps [env]                List containers of the stack.
  logs [env] [service]    Follow container logs (one service, or all).
  config [env]            Print the resolved compose configuration without expanding vault files.
  build [env]             Build the stack's images (qa also tags version and Git commit; production replaces AXON_SERVER_IMAGE and AXON_WEB_IMAGE, so never run it on a deployment host).
  help                    Show this help.

OPTIONS
  env                     development (default), qa or production; every qa and production command needs the settings of docker/.env.
  --app                   up (development only): also start the app profile (axon-server, axon-web, axon-nginx-app).
  --volumes               down: also remove named volumes; asks you to type the environment name.
  --force                 down --volumes: skip the confirmation in development and qa; required in production (which still asks).

EXAMPLES
  ./compose.sh up
  ./compose.sh up development --app
  ./compose.sh logs development axon-postgres
  ./compose.sh down development --volumes
  ./compose.sh config development

EXIT CODES
  0  success
  1  refused guard, unconfirmed prompt or failure
  2  usage error
  *  exit code returned by docker compose

MORE
  docs/scripts.md
EOF
}

compose_usage_error() {
  local message=$1
  axon_usage_error './compose.sh' "$message" || true
  exit 2
}

compose_run_env() {
  local env=$1
  shift
  if [ "$env" = development ]; then
    axon_compose "$env" --profile app ${@+"$@"}
  else
    axon_compose "$env" ${@+"$@"}
  fi
}

compose_guard_env() {
  local env=$1
  if ! axon_compose_files "$env" >/dev/null; then
    exit 1
  fi
  if ! axon_check_postgres_env "$env"; then
    exit 1
  fi
}

compose_parse_single_env() {
  local command=$1
  shift
  local env_arg="" have_env=0 arg
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      -*)
        compose_usage_error "unknown option '$arg' for $command"
        ;;
      *)
        if [ "$have_env" = 1 ]; then
          compose_usage_error "unexpected argument '$arg'"
        fi
        env_arg=$arg
        have_env=1
        ;;
    esac
  done
  if [ "$have_env" = 1 ]; then
    if ! COMPOSE_ENV=$(axon_parse_env "$env_arg" './compose.sh'); then
      exit 2
    fi
  else
    COMPOSE_ENV=development
  fi
}

compose_up_command() {
  local app=0 env_arg="" have_env=0 arg env
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      --app)
        app=1
        ;;
      -*)
        compose_usage_error "unknown option '$arg' for up"
        ;;
      *)
        if [ "$have_env" = 1 ]; then
          compose_usage_error "unexpected argument '$arg'"
        fi
        env_arg=$arg
        have_env=1
        ;;
    esac
  done
  if [ "$have_env" = 1 ]; then
    if ! env=$(axon_parse_env "$env_arg" './compose.sh'); then
      exit 2
    fi
  else
    env=development
  fi
  if [ "$app" = 1 ] && [ "$env" != development ]; then
    compose_usage_error "--app is only supported in development"
  fi
  compose_guard_env "$env"
  if [ "$app" = 1 ]; then
    axon_compose "$env" --profile app up -d --wait
  elif [ "$env" = development ]; then
    axon_compose "$env" up -d --wait
  else
    axon_compose "$env" up -d --wait --no-build
  fi
}

compose_down_command() {
  local volumes=0 force=0 env_arg="" have_env=0 arg env
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      --volumes)
        volumes=1
        ;;
      --force)
        force=1
        ;;
      -*)
        compose_usage_error "unknown option '$arg' for down"
        ;;
      *)
        if [ "$have_env" = 1 ]; then
          compose_usage_error "unexpected argument '$arg'"
        fi
        env_arg=$arg
        have_env=1
        ;;
    esac
  done
  if [ "$have_env" = 1 ]; then
    if ! env=$(axon_parse_env "$env_arg" './compose.sh'); then
      exit 2
    fi
  else
    env=development
  fi
  if [ "$force" = 1 ] && [ "$volumes" = 0 ]; then
    compose_usage_error "--force requires --volumes"
  fi
  if [ "$volumes" = 0 ]; then
    compose_guard_env "$env"
    compose_run_env "$env" down
    return
  fi
  if ! axon_compose_files "$env" >/dev/null; then
    exit 1
  fi
  if [ "$env" = production ] && [ "$force" = 0 ]; then
    axon_err "refusing to remove production volumes without --force"
    exit 1
  fi
  if ! axon_check_postgres_env "$env"; then
    exit 1
  fi
  if [ "$env" = production ] || [ "$force" = 0 ]; then
    if ! axon_confirm "This removes the $env volumes. Type '$env' to confirm" "$env"; then
      exit 1
    fi
  fi
  compose_run_env "$env" down --volumes
}

compose_restart_command() {
  compose_parse_single_env restart "$@"
  compose_guard_env "$COMPOSE_ENV"
  compose_run_env "$COMPOSE_ENV" restart
}

compose_ps_command() {
  compose_parse_single_env ps "$@"
  compose_run_env "$COMPOSE_ENV" ps
}

compose_logs_command() {
  local env_arg="" have_env=0 service="" have_service=0 arg env
  while [ $# -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
      -*)
        compose_usage_error "unknown option '$arg' for logs"
        ;;
      *)
        if [ "$have_env" = 0 ]; then
          env_arg=$arg
          have_env=1
        elif [ "$have_service" = 0 ]; then
          service=$arg
          have_service=1
        else
          compose_usage_error "unexpected argument '$arg'"
        fi
        ;;
    esac
  done
  if [ "$have_env" = 1 ]; then
    if ! env=$(axon_parse_env "$env_arg" './compose.sh'); then
      exit 2
    fi
  else
    env=development
  fi
  if [ "$have_service" = 1 ]; then
    compose_run_env "$env" logs -f "$service"
  else
    compose_run_env "$env" logs -f
  fi
}

compose_config_command() {
  compose_parse_single_env config "$@"
  compose_run_env "$COMPOSE_ENV" config --no-env-resolution
}

compose_read_version() {
  local cargo="$AXON_ROOT/backend/Cargo.toml"
  local line trimmed in_pkg=0 version=""
  if [ ! -f "$cargo" ]; then
    printf 'unversioned\n'
    return 0
  fi
  while IFS= read -r line || [ -n "$line" ]; do
    line=${line%$'\r'}
    trimmed=$line
    trimmed=${trimmed#"${trimmed%%[![:space:]]*}"}
    case "$trimmed" in
      ''|'#'*) continue ;;
      '['*']'*)
        if [ "$trimmed" = '[workspace.package]' ]; then
          in_pkg=1
        else
          in_pkg=0
        fi
        continue
        ;;
    esac
    if [ "$in_pkg" = 1 ]; then
      case "$trimmed" in
        version[[:space:]]*=*|version=*)
          local value=${trimmed#*=}
          value=${value#"${value%%[![:space:]]*}"}
          value=${value%%#*}
          value=${value%"${value##*[![:space:]]}"}
          case "$value" in
            \"*\") value=${value#\"}; value=${value%\"} ;;
            \'*\') value=${value#\'}; value=${value%\'} ;;
          esac
          if [ -n "$value" ]; then
            version=$value
            break
          fi
          ;;
      esac
    fi
  done < "$cargo"
  if [ -n "$version" ]; then
    printf '%s\n' "$version"
  else
    printf 'unversioned\n'
  fi
}

compose_read_git_sha() {
  local head_sha dirty
  if [ ! -e "$AXON_ROOT/.git" ] || ! command -v git >/dev/null 2>&1; then
    printf 'unknown\n'
    return 0
  fi
  if ! head_sha=$( ( cd "$AXON_ROOT" && git rev-parse HEAD ) 2>/dev/null ) || [ -z "$head_sha" ]; then
    printf 'unknown\n'
    return 0
  fi
  head_sha=${head_sha:0:12}
  # A failed status proves nothing about the tree, so it never earns a clean tag.
  if ! dirty=$( ( cd "$AXON_ROOT" && git status --porcelain --untracked-files=normal -- \
    backend web docker/web docker/server.Dockerfile docker/web.Dockerfile .dockerignore ) 2>/dev/null ) || [ -n "$dirty" ]; then
    printf '%s-dirty\n' "$head_sha"
  else
    printf '%s\n' "$head_sha"
  fi
}

compose_build_command() {
  compose_parse_single_env build "$@"
  local version sha
  version=$(compose_read_version)
  sha=$(compose_read_git_sha)
  (
    AXON_VERSION=$version
    AXON_GIT_SHA=$sha
    export AXON_VERSION AXON_GIT_SHA
    compose_run_env "$COMPOSE_ENV" build
  )
}

compose_main() {
  local command=${1-}
  if [ $# -eq 0 ] || [ -z "$command" ]; then
    compose_show_help
    return 0
  fi
  shift
  case "$command" in
    help|-h|--help)
      compose_show_help
      ;;
    up)
      compose_up_command "$@"
      ;;
    down)
      compose_down_command "$@"
      ;;
    restart)
      compose_restart_command "$@"
      ;;
    ps)
      compose_ps_command "$@"
      ;;
    logs)
      compose_logs_command "$@"
      ;;
    config)
      compose_config_command "$@"
      ;;
    build)
      compose_build_command "$@"
      ;;
    *)
      compose_usage_error "unknown command '$command'"
      ;;
  esac
}

compose_main "$@"
