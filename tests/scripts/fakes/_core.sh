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

if [ -n "${AXON_FAKE_DIR-}" ] && [ -f "$AXON_FAKE_DIR/$name.stdout" ]; then
  cat "$AXON_FAKE_DIR/$name.stdout"
fi

exit_var="AXON_FAKE_EXIT_$upper"
rc=${!exit_var-}
if [ -z "$rc" ]; then
  rc=0
fi
exit "$rc"
