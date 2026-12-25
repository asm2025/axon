#!/usr/bin/env bash
# Guards docs/scripts.md against the scripts' help and checks every relative link.
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

SCRIPTS="compose db vault doctor cert js"

script_section() {
  local name=$1
  awk -v heading="## \`$name\`" '
    $0 == heading { on = 1; next }
    on && /^## / { exit }
    on { print }
  ' "$REPO/docs/scripts.md"
}

help_commands() {
  bash "$REPO/$1.sh" help | awk '
    /^COMMANDS$/ { in_cmds = 1; next }
    in_cmds && /^[A-Z]/ { in_cmds = 0 }
    in_cmds && /^  [^ ]/ { sub(/^  /, ""); split($0, a, /[[:space:]]+/); print a[1] }
  '
}

help_flags() {
  bash "$REPO/$1.sh" help | grep -oE -- '--[a-z][a-z-]*' | sort -u
}

has_command_row() {
  local section=$1 command=$2
  printf '%s\n' "$section" | grep -q "^| \`$command\`"
}

scripts_md_covers_every_command() {
  local name cmd section misses=""
  for name in $SCRIPTS; do
    section=$(script_section "$name")
    for cmd in $(help_commands "$name"); do
      [ "$cmd" = help ] && continue
      if ! has_command_row "$section" "$cmd"; then
        misses="${misses}${name}: command '$cmd'"$'\n'
      fi
    done
  done
  t_eq "" "$misses" "docs/scripts.md covers every command"
}

scripts_md_covers_every_flag() {
  local name flag section misses=""
  for name in $SCRIPTS; do
    section=$(script_section "$name")
    for flag in $(help_flags "$name"); do
      case "$section" in
        *"$flag"*) ;;
        *) misses="${misses}${name}: flag '$flag'"$'\n' ;;
      esac
    done
  done
  t_eq "" "$misses" "docs/scripts.md covers every flag"
}

relative_links_resolve() {
  local files rel path dir targets target misses="" path_file
  files=""
  for rel in README.md AGENTS.md CONTEXT.md; do
    files="${files}${rel}"$'\n'
  done
  for path_file in "$REPO"/docs/*.md "$REPO"/docs/contracts/*.md "$REPO"/.claude/skills/scripts/SKILL.md; do
    if [ -f "$path_file" ]; then
      rel=${path_file#"$REPO"/}
      files="${files}${rel}"$'\n'
    fi
  done
  while IFS= read -r rel; do
    [ -n "$rel" ] || continue
    path="$REPO/$rel"
    [ -f "$path" ] || continue
    dir=$(dirname "$path")
    targets=$(grep -oE '\]\([^)]*\)' "$path" | sed -e 's/^](//' -e 's/)$//')
    while IFS= read -r target; do
      [ -n "$target" ] || continue
      case "$target" in
        http://*|https://*|mailto:*|'#'*) continue ;;
      esac
      target=${target%%#*}
      target=${target//%20/ }
      [ -n "$target" ] || continue
      if [ ! -e "$dir/$target" ]; then
        misses="${misses}${rel}: ${target}"$'\n'
      fi
    done <<EOF_TARGETS
$targets
EOF_TARGETS
  done <<EOF_FILES
$files
EOF_FILES
  t_eq "" "$misses" "relative links resolve"
}

every_script_is_covered() {
  local path base twin misses=""
  for path in "$REPO"/*.sh; do
    [ -e "$path" ] || continue
    base=$(basename "$path")
    case "$base" in
      compose.sh|db.sh|vault.sh|doctor.sh|cert.sh|js.sh) ;;
      *)
        misses="${misses}unexpected root script $base"$'\n'
        continue
        ;;
    esac
    twin="${path%.sh}.ps1"
    if [ ! -f "$twin" ]; then
      misses="${misses}missing twin for $base"$'\n'
    fi
  done
  t_eq "" "$misses" "every root script is one of the six with a ps1 twin"
}

t_case scripts_md_covers_every_command scripts_md_covers_every_command
t_case scripts_md_covers_every_flag scripts_md_covers_every_flag
t_case relative_links_resolve relative_links_resolve
t_case every_script_is_covered every_script_is_covered
t_done
