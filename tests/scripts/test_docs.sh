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

scripts_md_has_no_stale_command() {
  local name cmd section commands misses=""
  for name in $SCRIPTS; do
    section=$(script_section "$name")
    commands=$(help_commands "$name")
    for cmd in $(printf '%s\n' "$section" | sed -n 's/^| `\([^` ]*\).*/\1/p'); do
      if ! printf '%s\n' "$commands" | grep -qxF -- "$cmd"; then
        misses="${misses}${name}: row '$cmd'"$'\n'
      fi
    done
  done
  t_eq "" "$misses" "docs/scripts.md has no row for a missing command"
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
  for rel in README.md AGENTS.md CONTEXT.md web/AGENTS.md app/AGENTS.md; do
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

# Finishing a companion file renames it, which breaks the links of its sibling plans. Links with a
# folder are left out: plans quote text for files that live elsewhere.
plan_sibling_links_resolve() {
  local hit file target misses=""
  while IFS= read -r hit; do
    [ -n "$hit" ] || continue
    file=${hit%%:*}
    target=${hit#*:](}
    target=${target%)}
    target=${target%%#*}
    target=${target//%20/ }
    if [ ! -e "$REPO/docs/plans/$target" ]; then
      misses="${misses}${file}: ${target}"$'\n'
    fi
  done <<EOF_HITS
$(cd "$REPO/docs/plans" && grep -oHE '\]\([^)/#:]+\.md(#[^)]*)?\)' *.md)
EOF_HITS
  t_eq "" "$misses" "links between plans resolve"
}

agent_guides_have_claude_pointers() {
  local file content misses=""
  for file in AGENTS.md web/AGENTS.md app/AGENTS.md CLAUDE.md web/CLAUDE.md app/CLAUDE.md; do
    if [ ! -f "$REPO/$file" ]; then
      misses="${misses}missing $file"$'\n'
    fi
  done
  for file in CLAUDE.md web/CLAUDE.md app/CLAUDE.md; do
    [ -f "$REPO/$file" ] || continue
    content=$(tr -d '\r' < "$REPO/$file" | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//')
    if [ "$content" != "@AGENTS.md" ]; then
      misses="${misses}${file}: expected @AGENTS.md, got '$content'"$'\n'
    fi
  done
  t_eq "" "$misses" "agent guides have CLAUDE.md pointers"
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
t_case scripts_md_has_no_stale_command scripts_md_has_no_stale_command
t_case scripts_md_covers_every_flag scripts_md_covers_every_flag
t_case relative_links_resolve relative_links_resolve
t_case plan_sibling_links_resolve plan_sibling_links_resolve
t_case agent_guides_have_claude_pointers agent_guides_have_claude_pointers
t_case every_script_is_covered every_script_is_covered
t_done
