#!/usr/bin/env bash
# Guard: no Bash 4+ constructs in any shell script under tests or scripts.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

no_bash4_constructs() {
  local files hits file pat matched line
  files=$(
    find "$REPO" -maxdepth 1 -type f -name '*.sh'
    if [ -d "$REPO/scripts" ]; then
      find "$REPO/scripts" -type f -name '*.sh'
    fi
    if [ -d "$REPO/docker/ci" ]; then
      find "$REPO/docker/ci" -type f -name '*.sh'
    fi
    if [ -d "$REPO/app/tool" ]; then
      find "$REPO/app/tool" -type f -name '*.sh'
    fi
    find "$REPO/tests/scripts" -type f -name '*.sh' ! -path "$REPO/tests/scripts/test_bash32.sh"
    if [ -d "$REPO/tests/scripts/fakes" ]; then
      find "$REPO/tests/scripts/fakes" -maxdepth 1 -type f ! -name '*.*'
    fi
  )
  hits=""
  while IFS= read -r file; do
    [ -n "$file" ] || continue
    for pat in 'declare -A' 'local -A' 'mapfile' 'readarray' ',,}' '^^}' 'declare -n' 'local -n' 'coproc' '|&' '&>>'; do
      matched=$(grep -nF -- "$pat" "$file" 2>/dev/null || true)
      if [ -n "$matched" ]; then
        while IFS= read -r line; do
          hits="${hits}${file}: ${line}"$'\n'
        done <<EOF_HIT
$matched
EOF_HIT
      fi
    done
  done <<EOF_FILES
$files
EOF_FILES
  t_eq "" "$hits" "Bash 4-only constructs in scripts"
}

t_case no_bash4_constructs no_bash4_constructs
t_done
