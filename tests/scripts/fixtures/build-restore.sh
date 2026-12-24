#!/usr/bin/env bash
# Runs the sandbox's compose.sh build qa in this shell, then reports AXON_VERSION and
# AXON_GIT_SHA afterward so the test can prove build restores the caller's environment.
set -eu
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
. "$ROOT/compose.sh" build qa
if [ "${AXON_VERSION+x}" = x ]; then
  printf 'AFTER_VERSION=%s\n' "$AXON_VERSION"
else
  printf 'AFTER_VERSION=__UNSET__\n'
fi
if [ "${AXON_GIT_SHA+x}" = x ]; then
  printf 'AFTER_SHA=%s\n' "$AXON_GIT_SHA"
else
  printf 'AFTER_SHA=__UNSET__\n'
fi
