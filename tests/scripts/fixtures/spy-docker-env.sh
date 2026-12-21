#!/usr/bin/env bash
# Spy for AXON_FAKE_REAL_DOCKER: prints the environment and working directory docker runs with.
printf 'AXON_DOCKER=%s\n' "${AXON_DOCKER-}"
printf 'AXON_ENV=%s\n' "${AXON_ENV-}"
printf 'MSYS_NO_PATHCONV=%s\n' "${MSYS_NO_PATHCONV-}"
printf 'CWD=%s\n' "$(pwd -P)"
