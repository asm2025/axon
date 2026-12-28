#!/usr/bin/env bash
# Verify app/rust/rust-toolchain.toml and backend/rust-toolchain.toml pin the same
# [toolchain].channel.
set -euo pipefail

CI_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO=$(cd "$CI_DIR/../.." && pwd)

read_channel() {
  local file=$1 out rc=0
  if [ ! -f "$file" ]; then
    printf 'error: %s not found\n' "$file" >&2
    return 1
  fi
  out=$(awk '
    function trim(s) {
      sub(/^[[:space:]]+/, "", s)
      sub(/[[:space:]]+$/, "", s)
      return s
    }
    function strip_comment(s,    i, c, q, out) {
      q = ""
      out = ""
      for (i = 1; i <= length(s); i++) {
        c = substr(s, i, 1)
        if (q != "") {
          if (c == q) q = ""
          out = out c
        } else if (c == "\"" || c == "\047") {
          q = c
          out = out c
        } else if (c == "#") {
          break
        } else {
          out = out c
        }
      }
      return out
    }
    {
      line = $0
      sub(/\r$/, "", line)
      if (line ~ /^[[:space:]]*\[/) {
        h = line
        sub(/^[[:space:]]*\[[[:space:]]*/, "", h)
        sub(/[[:space:]]*\].*$/, "", h)
        section = h
        next
      }
      if (section != "toolchain") next
      line = trim(strip_comment(line))
      if (line == "") next
      if (line ~ /^channel[[:space:]]*=/) {
        if (seen) {
          print "error: " FILENAME ": duplicate channel key"
          failed = 1
          exit 1
        }
        seen = 1
        raw = line
        sub(/^channel[[:space:]]*=[[:space:]]*/, "", raw)
        raw = trim(raw)
        quote = substr(raw, 1, 1)
        if (length(raw) < 2 || (quote != "\"" && quote != "\047") || substr(raw, length(raw), 1) != quote) {
          print "error: " FILENAME ": channel must be a quoted string"
          failed = 1
          exit 1
        }
        value = substr(raw, 2, length(raw) - 2)
        if (index(value, quote) > 0) {
          print "error: " FILENAME ": channel must be a quoted string"
          failed = 1
          exit 1
        }
        value = trim(value)
        if (value == "") {
          print "error: " FILENAME ": channel is empty"
          failed = 1
          exit 1
        }
        channel = value
      }
    }
    END {
      if (failed) exit 1
      if (!seen) {
        print "error: " FILENAME ": missing [toolchain].channel"
        exit 1
      }
      print channel
    }
  ' "$file") || rc=$?
  if [ "$rc" -ne 0 ]; then
    printf '%s\n' "$out" >&2
    return 1
  fi
  printf '%s\n' "$out"
}

cd "$REPO"

backend_file="backend/rust-toolchain.toml"
app_file="app/rust/rust-toolchain.toml"

if ! backend_channel=$(read_channel "$backend_file"); then
  exit 1
fi
if ! app_channel=$(read_channel "$app_file"); then
  exit 1
fi

if [ "$backend_channel" != "$app_channel" ]; then
  printf 'error: app/rust/rust-toolchain.toml pins %s, but backend/rust-toolchain.toml pins %s\n' \
    "$app_channel" "$backend_channel" >&2
  exit 1
fi
