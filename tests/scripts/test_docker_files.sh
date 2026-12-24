#!/usr/bin/env bash
# Static checks for the Dockerfiles, compose overlays and environment templates.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

rust_version_matches() {
  local toolchain="$REPO/backend/rust-toolchain.toml"
  local dockerfile="$REPO/docker/server.Dockerfile"
  local channel

  t_file "$toolchain"
  t_file "$dockerfile"
  if [ ! -f "$dockerfile" ]; then
    return
  fi

  channel=$(sed -n 's/^channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$toolchain" | head -1)
  t_true "channel parsed from rust-toolchain.toml" test -n "$channel"

  t_match "^FROM rust:${channel}-slim-trixie([[:space:]]|$)" "$(tr -d '\r' < "$dockerfile")" \
    "server.Dockerfile FROM rust tag matches rust-toolchain.toml"
  t_match "RUSTUP_TOOLCHAIN=${channel}([[:space:]]|$)" "$(tr -d '\r' < "$dockerfile")" \
    "server.Dockerfile RUSTUP_TOOLCHAIN matches rust-toolchain.toml"
}

t_case rust_version_matches rust_version_matches
t_done
