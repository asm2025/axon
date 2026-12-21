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

upper=$(printf '%s' "$name" | tr '[:lower:]' '[:upper:]' | sed 's/[^A-Z0-9]/_/g')

real_var="AXON_FAKE_REAL_$upper"
real=${!real_var-}
if [ -n "$real" ]; then
  exec "$real" "$@"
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

stdout_file=""
if [ -n "$sub" ] && [ -f "$AXON_FAKE_DIR/$name.$sub.stdout" ]; then
  stdout_file="$AXON_FAKE_DIR/$name.$sub.stdout"
elif [ -n "${AXON_FAKE_DIR-}" ] && [ -f "$AXON_FAKE_DIR/$name.stdout" ]; then
  stdout_file="$AXON_FAKE_DIR/$name.stdout"
fi
if [ -n "$stdout_file" ]; then
  cat "$stdout_file"
fi

stderr_file=""
if [ -n "$sub" ] && [ -f "$AXON_FAKE_DIR/$name.$sub.stderr" ]; then
  stderr_file="$AXON_FAKE_DIR/$name.$sub.stderr"
elif [ -n "${AXON_FAKE_DIR-}" ] && [ -f "$AXON_FAKE_DIR/$name.stderr" ]; then
  stderr_file="$AXON_FAKE_DIR/$name.stderr"
fi
if [ -n "$stderr_file" ]; then
  cat "$stderr_file" >&2
fi

rc=""
if [ -n "$sub" ] && [ -f "$AXON_FAKE_DIR/$name.$sub.exit" ]; then
  rc=$(tr -d '[:space:]' < "$AXON_FAKE_DIR/$name.$sub.exit")
fi
if [ -z "$rc" ] && [ -n "${AXON_FAKE_DIR-}" ] && [ -f "$AXON_FAKE_DIR/$name.exit" ]; then
  rc=$(tr -d '[:space:]' < "$AXON_FAKE_DIR/$name.exit")
fi
if [ -z "$rc" ]; then
  exit_var="AXON_FAKE_EXIT_$upper"
  rc=${!exit_var-}
fi
if [ -z "$rc" ]; then
  rc=0
fi
exit "$rc"
