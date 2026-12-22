#!/usr/bin/env bash
# Shared behavior of the fake tools: log the call, then either hand it to the
# real program (a spy) or print the configured stdout and exit code.
name=$1
shift
log=${AXON_FAKE_LOG:-/dev/null}
printf '%s' "$name" >> "$log"
for arg in "$@"; do
  printf '\t%s' "$arg" >> "$log"
done
printf '\n' >> "$log"

inv=""
if [ -n "${AXON_FAKE_STATE-}" ]; then
  mkdir -p "$AXON_FAKE_STATE" 2>/dev/null || true
  count_file="$AXON_FAKE_STATE/$name.count"
  inv=1
  if [ -f "$count_file" ]; then
    prev=$(tr -dc '0-9' < "$count_file")
    if [ -n "$prev" ]; then
      inv=$((prev + 1))
    fi
  fi
  printf '%s\n' "$inv" > "$count_file"
fi

upper=$(printf '%s' "$name" | tr '[:lower:]' '[:upper:]' | sed 's/[^A-Z0-9]/_/g')

real_var="AXON_FAKE_REAL_$upper"
real=${!real_var-}
if [ -n "$real" ]; then
  exec "$real" "$@"
fi

if [ -n "${AXON_FAKE_CAPTURE_STDIN-}" ] && [ "$name" = docker ] && [ -n "${AXON_FAKE_STATE-}" ] && [ $# -ge 1 ]; then
  case "$1" in
    exec|run)
      cat > "$AXON_FAKE_STATE/stdin"
      ;;
  esac
fi

sub=""
if [ -n "${AXON_FAKE_DIR-}" ] && [ $# -ge 1 ]; then
  case "$1" in
    -*)
      sub=$(printf '%s' "$1" | sed 's/^-*//; s/[^A-Za-z0-9_-]//g' | tr '[:upper:]' '[:lower:]')
      ;;
    */*) ;;
    *\\*) ;;
    *)
      sub=$(printf '%s' "$1" | sed 's/[^A-Za-z0-9_-]//g')
      ;;
  esac
fi

pick_file() {
  local kind=$1 candidate
  if [ -z "${AXON_FAKE_DIR-}" ]; then
    return 1
  fi
  if [ -n "$inv" ]; then
    if [ -n "$sub" ]; then
      candidate="$AXON_FAKE_DIR/$name.$sub.$inv.$kind"
      if [ -f "$candidate" ]; then
        printf '%s' "$candidate"
        return 0
      fi
    fi
    candidate="$AXON_FAKE_DIR/$name.$inv.$kind"
    if [ -f "$candidate" ]; then
      printf '%s' "$candidate"
      return 0
    fi
  fi
  if [ -n "$sub" ]; then
    candidate="$AXON_FAKE_DIR/$name.$sub.$kind"
    if [ -f "$candidate" ]; then
      printf '%s' "$candidate"
      return 0
    fi
  fi
  candidate="$AXON_FAKE_DIR/$name.$kind"
  if [ -f "$candidate" ]; then
    printf '%s' "$candidate"
    return 0
  fi
  return 1
}

stdout_file=""
if stdout_file=$(pick_file stdout); then
  cat "$stdout_file"
fi

stderr_file=""
if stderr_file=$(pick_file stderr); then
  cat "$stderr_file" >&2
fi

rc=""
if rc_file=$(pick_file exit); then
  rc=$(tr -d '[:space:]' < "$rc_file")
fi
if [ -z "$rc" ]; then
  exit_var="AXON_FAKE_EXIT_$upper"
  rc=${!exit_var-}
fi
if [ -z "$rc" ]; then
  rc=0
fi
exit "$rc"
