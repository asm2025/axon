#!/usr/bin/env bash
# Spy for AXON_FAKE_REAL_DOCKER: `docker inspect` reads all of standard input, as a tool
# that consumed it would, then reports axon-postgres as a development container.
if [ "${1-}" = inspect ]; then
  cat > /dev/null
  printf 'development\n'
fi
exit 0
